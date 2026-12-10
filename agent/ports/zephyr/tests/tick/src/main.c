/* The Zephyr package ticks the agent core itself (IOF-32, IOF-93): no transport and no
 * server contact here, and the test never calls iof_core_tick. Time is native_sim's own,
 * through the platform layer's uptime. */
#include <errno.h>

#include <zephyr/kernel.h>
#include <zephyr/storage/flash_map.h>
#include <zephyr/ztest.h>

#include "iof/core.h"
#include "iof/iof.h"
#include "iof/zephyr.h"

/* The shared vector protocol/vectors/signed-flag-set/ok-large: for device dev-1, signed
 * with key 1, that turns on thirty flags. */
static const uint8_t ok_large[] = {
#include "ok-large.inc"
};
static const uint8_t key_1[] = {
#include "key-1-public.inc"
};
static const struct iof_key key = {.id = 1, .point = key_1};

static struct iof_platform platform;
static const struct iof_config config = {
	.platform = &platform,
	.device_id = "dev-1",
	.firmware_version = "1.0.0",
	.hardware_revision = "r1",
	.keys = &key,
	.key_count = 1,
};

static bool no_crash(void *ctx)
{
	ARG_UNUSED(ctx);
	return false;
}

static void crash_handled(void *ctx)
{
	ARG_UNUSED(ctx);
}

static int reverts;

void iof_app_report_ready(void)
{
}

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
	if (flag == IOF_FLAG_F00 && reason == IOF_REASON_REVERT) {
		reverts++;
	}
}

static void start_agent(void)
{
	zassert_equal(iof_zephyr_platform(&platform), -ENOTSUP);
	platform.reset_was_crash = no_crash;
	platform.reset_handled = crash_handled;
	zassert_ok(iof_init(&config));
}

/* Each test starts on an empty store, with both flags on trial and only flag-00 read. */
static void before(void *fixture)
{
	const struct flash_area *area;

	ARG_UNUSED(fixture);
	zassert_ok(flash_area_open(DT_FIXED_PARTITION_ID(DT_CHOSEN(iof_partition)), &area));
	zassert_ok(flash_area_erase(area, 0, area->fa_size));
	flash_area_close(area);

	start_agent();
	zassert_ok(iof_core_receive(ok_large, sizeof(ok_large)));
	zassert_true(iof_flag_is_on(IOF_FLAG_F00));
	reverts = 0;
}

ZTEST_SUITE(iof_tick, NULL, NULL, before, NULL, NULL);

#ifdef IOF_CONFIRM_AFTER_S
/* With a condition and no contact limit, the package still ticks the core, which confirms
 * the read flag: a failure is then ignored. The unread one stays on trial. */
ZTEST(iof_tick, test_read_flag_is_confirmed_by_its_condition)
{
	k_sleep(K_SECONDS(10));
	iof_flag_fail(IOF_FLAG_F00);
	zassert_true(iof_flag_is_on(IOF_FLAG_F00));
	iof_flag_fail(IOF_FLAG_F29);
	zassert_false(iof_flag_is_on(IOF_FLAG_F29));
}
#else
ZTEST(iof_tick, test_read_flag_on_trial_reverts_without_contact)
{
	k_sleep(K_SECONDS(9));
	zassert_equal(reverts, 0, "reverted inside the 10 s limit");

	/* Past the limit by more than the save interval, which bounds the tick's. */
	k_sleep(K_SECONDS(6));
	zassert_equal(reverts, 1);
	zassert_false(iof_flag_is_on(IOF_FLAG_F00));
	/* Lost contact reverts only a flag that was read. */
	zassert_true(iof_flag_is_on(IOF_FLAG_F29));
}

/* The tick saves the time, so it adds up across restarts: neither run reaches the limit
 * on its own. */
ZTEST(iof_tick, test_time_without_contact_adds_up_across_a_restart)
{
	k_sleep(K_SECONDS(9));
	start_agent();
	reverts = 0;
	k_sleep(K_SECONDS(9));
	zassert_equal(reverts, 1);
}
#endif
