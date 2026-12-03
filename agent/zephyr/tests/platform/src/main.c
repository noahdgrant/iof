/* The Zephyr platform layer on native_sim, through every member of the platform. */
#include <errno.h>
#include <string.h>

#include <zephyr/drivers/hwinfo.h>
#include <zephyr/irq_offload.h>
#include <zephyr/kernel.h>
#include <zephyr/storage/flash_map.h>
#include <zephyr/ztest.h>

#include "iof/platform.h"
#include "iof/zephyr.h"

#include "fake_hwinfo.h"

static struct iof_platform p;

static void *setup(void)
{
	return NULL;
}

/* Each test starts on a chip that reports power-on, with the store's partition erased. */
static void before(void *fixture)
{
	ARG_UNUSED(fixture);
	const struct flash_area *fa;

	zassert_equal(flash_area_open(FIXED_PARTITION_ID(storage_partition), &fa), 0);
	zassert_equal(flash_area_erase(fa, 0, fa->fa_size), 0);
	flash_area_close(fa);
	fake_hwinfo = (struct fake_hwinfo){
		.supported = RESET_POR | RESET_SOFTWARE | RESET_WATCHDOG | RESET_CPU_LOCKUP,
		.cause = RESET_POR,
	};
	zassert_equal(iof_zephyr_platform(&p), 0);
	p.reset_handled(p.ctx);
	fake_hwinfo.cause = RESET_POR;
}

ZTEST_SUITE(iof_zephyr, NULL, setup, before, NULL, NULL);

/* Startup */

ZTEST(iof_zephyr, test_chip_with_reset_cause_gives_complete_platform)
{
	zassert_true(iof_platform_valid(&p));
}

ZTEST(iof_zephyr, test_chip_without_reset_cause_and_no_test_is_incomplete)
{
	fake_hwinfo.no_reset_cause = true;
	zassert_equal(iof_zephyr_platform(&p), -ENOTSUP);
	zassert_false(iof_platform_valid(&p));
}

ZTEST(iof_zephyr, test_chip_reporting_no_supported_cause_is_incomplete)
{
	fake_hwinfo.supported = 0;
	zassert_equal(iof_zephyr_platform(&p), -ENOTSUP);
	zassert_false(iof_platform_valid(&p));
}

/* The default test relies on a watchdog or lockup cause, so a chip that reports
 * neither gives it nothing to use (IOF-25). */
ZTEST(iof_zephyr, test_chip_without_watchdog_cause_is_incomplete)
{
	fake_hwinfo.supported = RESET_POR | RESET_SOFTWARE;
	zassert_equal(iof_zephyr_platform(&p), -ENOTSUP);
	zassert_false(iof_platform_valid(&p));
}

ZTEST(iof_zephyr, test_chip_with_lockup_cause_only_gives_complete_platform)
{
	fake_hwinfo.supported = RESET_POR | RESET_CPU_LOCKUP;
	zassert_equal(iof_zephyr_platform(&p), 0);
	zassert_true(iof_platform_valid(&p));
}

static bool developer_crash;
static bool developer_test(void *ctx)
{
	ARG_UNUSED(ctx);
	return developer_crash;
}
static void developer_handled(void *ctx)
{
	ARG_UNUSED(ctx);
	developer_crash = false;
}

ZTEST(iof_zephyr, test_chip_without_reset_cause_runs_with_developer_test)
{
	fake_hwinfo.no_reset_cause = true;
	zassert_equal(iof_zephyr_platform(&p), -ENOTSUP);
	p.reset_was_crash = developer_test;
	p.reset_handled = developer_handled;
	zassert_true(iof_platform_valid(&p));

	developer_crash = true;
	zassert_true(p.reset_was_crash(p.ctx));
	p.reset_handled(p.ctx);
	zassert_false(p.reset_was_crash(p.ctx));
}

/* Store */

ZTEST(iof_zephyr, test_store_reads_back_what_it_wrote)
{
	uint8_t buf[16];
	size_t len = 0;

	zassert_equal(p.store_write(p.ctx, 3, "flag", 4), 0);
	zassert_equal(p.store_read(p.ctx, 3, buf, sizeof(buf), &len), 0);
	zassert_equal(len, 4);
	zassert_mem_equal(buf, "flag", 4);
}

ZTEST(iof_zephyr, test_store_overwrite_keeps_the_latest)
{
	uint8_t buf[16];
	size_t len = 0;

	zassert_equal(p.store_write(p.ctx, 3, "old", 3), 0);
	zassert_equal(p.store_write(p.ctx, 3, "newer", 5), 0);
	zassert_equal(p.store_write(p.ctx, 3, "newer", 5), 0);
	zassert_equal(p.store_read(p.ctx, 3, buf, sizeof(buf), &len), 0);
	zassert_equal(len, 5);
	zassert_mem_equal(buf, "newer", 5);
}

ZTEST(iof_zephyr, test_store_keeps_records_across_a_remount)
{
	uint8_t buf[16];
	size_t len = 0;

	zassert_equal(p.store_write(p.ctx, 5, "kept", 4), 0);
	zassert_equal(iof_zephyr_platform(&p), 0);
	zassert_equal(p.store_read(p.ctx, 5, buf, sizeof(buf), &len), 0);
	zassert_equal(len, 4);
	zassert_mem_equal(buf, "kept", 4);
}

ZTEST(iof_zephyr, test_store_read_of_missing_record_fails)
{
	uint8_t buf[16];
	size_t len = 0;

	zassert_equal(p.store_read(p.ctx, 7, buf, sizeof(buf), &len), IOF_ERR_NOT_FOUND);
}

ZTEST(iof_zephyr, test_store_read_into_too_small_buffer_fails)
{
	uint8_t buf[4];
	size_t len = 0;

	zassert_equal(p.store_write(p.ctx, 3, "too long", 8), 0);
	int rc = p.store_read(p.ctx, 3, buf, sizeof(buf), &len);

	zassert_true(rc < 0 && rc != IOF_ERR_NOT_FOUND);
}

ZTEST(iof_zephyr, test_store_delete_removes_the_record)
{
	uint8_t buf[16];
	size_t len = 0;

	zassert_equal(p.store_write(p.ctx, 3, "gone", 4), 0);
	zassert_equal(p.store_delete(p.ctx, 3), 0);
	zassert_equal(p.store_read(p.ctx, 3, buf, sizeof(buf), &len), IOF_ERR_NOT_FOUND);
}

ZTEST(iof_zephyr, test_store_refuses_ids_past_16_bits)
{
	uint8_t buf[16];
	size_t len = 0;

	zassert_equal(p.store_write(p.ctx, 0x10000, "x", 1), -EINVAL);
	zassert_equal(p.store_read(p.ctx, 0x10000, buf, sizeof(buf), &len), -EINVAL);
	zassert_equal(p.store_delete(p.ctx, 0x10000), -EINVAL);
	zassert_equal(p.store_write(p.ctx, 0xFFFF, "x", 1), 0);
	zassert_equal(p.store_delete(p.ctx, 0xFFFF), 0);
}

ZTEST(iof_zephyr, test_store_refuses_an_empty_record)
{
	zassert_equal(p.store_write(p.ctx, 3, "", 0), -EINVAL);
}

/* native_sim's flash has 4096-byte erase pages and 1-byte writes: NVS takes a page
 * less four 8-byte table entries. */
ZTEST(iof_zephyr, test_store_takes_records_up_to_record_max)
{
	static uint8_t big[4096];
	static uint8_t back[4096];
	size_t len = 0;

	memset(big, 0xA5, sizeof(big));
	zassert_equal(p.store_record_max, 4064);
	zassert_equal(p.store_write(p.ctx, 4, big, 4064), 0);
	zassert_equal(p.store_read(p.ctx, 4, back, sizeof(back), &len), 0);
	zassert_equal(len, 4064);
	zassert_mem_equal(back, big, 4064);
	zassert_true(p.store_write(p.ctx, 4, big, 4065) < 0);
}

/* Signature: a P-256 key, and its signature over "iof-flag-set signed message"
 * made with openssl dgst -sha256 -sign. */

static const uint8_t key[65] = {
	0x04, 0xee, 0x1f, 0xb5, 0xc3, 0x55, 0x47, 0x4d, 0xe0, 0xc2, 0x4f, 0x5b, 0x9f,
	0x20, 0xc4, 0xd9, 0x4d, 0x08, 0x6d, 0xe5, 0x88, 0x5c, 0xf2, 0x4e, 0x3d, 0x46,
	0xaf, 0xf8, 0x33, 0x88, 0x49, 0xcf, 0xeb, 0x8f, 0xdf, 0x45, 0xfb, 0x35, 0x49,
	0xc0, 0x57, 0x21, 0x02, 0x57, 0xd1, 0x2f, 0x65, 0xd0, 0xb3, 0x98, 0xfd, 0x1f,
	0xe5, 0x4c, 0xcc, 0xd6, 0x57, 0xd0, 0xae, 0x1b, 0xa9, 0x2b, 0xed, 0x19, 0x0b,
};

static const uint8_t signature[64] = {
	0x11, 0x6d, 0xee, 0x03, 0x65, 0x70, 0xae, 0x66, 0x39, 0xee, 0xa1, 0x92,
	0xca, 0xcf, 0x26, 0xb3, 0x3e, 0xb2, 0xbe, 0x26, 0xce, 0xf3, 0x4e, 0x46,
	0xc6, 0x7c, 0xbf, 0x8b, 0x38, 0xd3, 0x99, 0x0e, 0x24, 0x30, 0x98, 0x16,
	0x6b, 0x80, 0xc1, 0xd2, 0x14, 0x99, 0x7e, 0x56, 0x69, 0x34, 0xce, 0x1a,
	0xb6, 0x88, 0x78, 0x81, 0x60, 0xb2, 0x00, 0x05, 0x42, 0x4e, 0x4d, 0xca,
	0xf9, 0x53, 0x02, 0xb5,
};

#define PART(s) {(const uint8_t *)(s), sizeof(s) - 1}

ZTEST(iof_zephyr, test_verify_accepts_a_valid_signature_in_one_part)
{
	const struct iof_part parts[] = {PART("iof-flag-set signed message")};

	zassert_equal(p.verify_p256(p.ctx, key, parts, 1, signature), 0);
}

ZTEST(iof_zephyr, test_verify_accepts_the_message_split_into_parts)
{
	const struct iof_part parts[] = {PART("iof-flag-set"), PART(" signed "),
					 PART("message")};

	zassert_equal(p.verify_p256(p.ctx, key, parts, 3, signature), 0);
}

ZTEST(iof_zephyr, test_verify_refuses_a_changed_message)
{
	const struct iof_part parts[] = {PART("iof-flag-set signed messagE")};

	zassert_not_equal(p.verify_p256(p.ctx, key, parts, 1, signature), 0);
}

ZTEST(iof_zephyr, test_verify_refuses_a_changed_signature)
{
	const struct iof_part parts[] = {PART("iof-flag-set signed message")};
	uint8_t bad[64];

	memcpy(bad, signature, sizeof(bad));
	bad[63] ^= 1;
	zassert_not_equal(p.verify_p256(p.ctx, key, parts, 1, bad), 0);
}

ZTEST(iof_zephyr, test_verify_refuses_a_key_that_is_not_a_point)
{
	const struct iof_part parts[] = {PART("iof-flag-set signed message")};
	uint8_t bad[65];

	memcpy(bad, key, sizeof(bad));
	bad[64] ^= 1;
	zassert_not_equal(p.verify_p256(p.ctx, bad, parts, 1, signature), 0);
}

/* Retained memory */

ZTEST(iof_zephyr, test_retained_memory_is_the_configured_size_and_writable)
{
	zassert_not_null(p.retained);
	zassert_equal(p.retained_len, 64);
	memset(p.retained, 0x5A, p.retained_len);
	zassert_equal(((uint8_t *)p.retained)[63], 0x5A);
}

/* Crash test */

ZTEST(iof_zephyr, test_power_on_and_software_reset_are_not_crashes)
{
	zassert_false(p.reset_was_crash(p.ctx));
	fake_hwinfo.cause = RESET_SOFTWARE;
	zassert_false(p.reset_was_crash(p.ctx));
}

ZTEST(iof_zephyr, test_watchdog_reset_is_a_crash_until_handled)
{
	fake_hwinfo.cause = RESET_WATCHDOG | RESET_POR;
	zassert_true(p.reset_was_crash(p.ctx));
	p.reset_handled(p.ctx);
	zassert_equal(fake_hwinfo.cause, 0);
	zassert_false(p.reset_was_crash(p.ctx));
}

ZTEST(iof_zephyr, test_lockup_reset_is_a_crash)
{
	fake_hwinfo.cause = RESET_CPU_LOCKUP;
	zassert_true(p.reset_was_crash(p.ctx));
}

/* With read marks in flash iof_record_fatal leaves no mark: it waits for the watchdog,
 * which tests/fatal_error shows. */
#ifndef CONFIG_IOF_READ_MARKS_IN_FLASH
ZTEST(iof_zephyr, test_fatal_mark_is_a_crash_until_handled)
{
	fake_hwinfo.cause = RESET_SOFTWARE;
	iof_record_fatal();
	zassert_true(p.reset_was_crash(p.ctx));
	p.reset_handled(p.ctx);
	zassert_false(p.reset_was_crash(p.ctx));
}

ZTEST(iof_zephyr, test_fatal_mark_counts_when_the_cause_cannot_be_read)
{
	iof_record_fatal();
	fake_hwinfo.no_reset_cause = true;
	zassert_true(p.reset_was_crash(p.ctx));
}
#endif

/* Off is the safe state: a cause that can't be read counts as a crash. */
ZTEST(iof_zephyr, test_unreadable_reset_cause_is_a_crash)
{
	fake_hwinfo.cause_unreadable = true;
	zassert_true(p.reset_was_crash(p.ctx));
}

/* Time */

ZTEST(iof_zephyr, test_uptime_counts_whole_seconds)
{
	uint32_t start = p.uptime_s(p.ctx);

	k_sleep(K_SECONDS(3));
	zassert_equal(p.uptime_s(p.ctx) - start, 3);
}

/* Lock: a higher-priority thread that wants the lock waits until it is released. */

static K_THREAD_STACK_DEFINE(other_stack, 1024);
static struct k_thread other;
static volatile bool other_got_lock;

static void take_lock(void *a, void *b, void *c)
{
	ARG_UNUSED(a);
	ARG_UNUSED(b);
	ARG_UNUSED(c);
	p.lock(p.ctx);
	other_got_lock = true;
	p.unlock(p.ctx);
}

ZTEST(iof_zephyr, test_lock_holds_off_another_thread)
{
	other_got_lock = false;
	p.lock(p.ctx);
	k_thread_create(&other, other_stack, K_THREAD_STACK_SIZEOF(other_stack), take_lock,
			NULL, NULL, NULL, k_thread_priority_get(k_current_get()) - 1, 0,
			K_NO_WAIT);
	k_yield();
	zassert_false(other_got_lock);
	p.unlock(p.ctx);
	k_thread_join(&other, K_FOREVER);
	zassert_true(other_got_lock);
}

/* Build settings: Kconfig becomes the core's macros. */

ZTEST(iof_zephyr, test_kconfig_receive_buffer_becomes_core_macro)
{
	zassert_equal(IOF_RECEIVE_BUFFER_SIZE, 1024);
}

#ifdef CONFIG_IOF_CONTACT_LIMIT_NEVER
ZTEST(iof_zephyr, test_kconfig_never_becomes_core_macros)
{
	zassert_true(IS_ENABLED(IOF_CONTACT_LIMIT_NEVER));
#ifdef IOF_CONTACT_LIMIT_S
	ztest_test_fail();
#endif
}
#else
ZTEST(iof_zephyr, test_kconfig_limits_become_core_macros)
{
	zassert_equal(IOF_CONTACT_LIMIT_S, 3600);
	zassert_equal(IOF_CONTACT_SAVE_S, 600);
#ifdef IOF_CONTACT_LIMIT_NEVER
	ztest_test_fail();
#endif
}
#endif

ZTEST(iof_zephyr, test_kconfig_read_marks_in_flash_becomes_core_macro)
{
#if defined(CONFIG_IOF_READ_MARKS_IN_FLASH) != defined(IOF_READ_MARKS_IN_FLASH)
	ztest_test_fail();
#endif
}

/* Interrupts */

static volatile bool offloaded_in_interrupt;

static void ask_in_interrupt(const void *arg)
{
	ARG_UNUSED(arg);
	offloaded_in_interrupt = p.in_interrupt(p.ctx);
}

ZTEST(iof_zephyr, test_in_interrupt_tells_an_interrupt_from_a_thread)
{
	zassert_false(p.in_interrupt(p.ctx));
	irq_offload(ask_in_interrupt, NULL);
	zassert_true(offloaded_in_interrupt);
}
