#include "iof/zephyr.h"

#include "iof/core.h"
#include "iof/iof.h"

#include <errno.h>
#include <string.h>

#include <psa/crypto.h>
#include <zephyr/devicetree.h>
#include <zephyr/drivers/flash.h>
#include <zephyr/drivers/hwinfo.h>
#include <zephyr/fs/nvs.h>
#include <zephyr/init.h>
#include <zephyr/kernel.h>
#include <zephyr/storage/flash_map.h>
#include <zephyr/sys/util.h>

#if !DT_HAS_CHOSEN(iof_partition)
#error "Set the devicetree chosen node iof,partition to the flash partition IoF may use"
#endif
#define IOF_PARTITION DT_CHOSEN(iof_partition)


#define P256_KEY_LEN 65
#define P256_SIGNATURE_LEN 64
/* Size of an NVS allocation table entry, part of NVS's on-flash format. */
#define NVS_ATE_LEN 8

/* A pattern that memory left uninitialised after power on is unlikely to hold. */
#define FATAL_MARK 0x1f0fa7a1u

static uint8_t retained[CONFIG_IOF_RETAINED_SIZE] __noinit __aligned(4);
BUILD_ASSERT(CONFIG_IOF_RETAINED_SIZE >= IOF_RETAINED_BYTES(IOF_FLAG_COUNT),
	     "CONFIG_IOF_RETAINED_SIZE is too small for the declared flags: see IOF_RETAINED_BYTES");
static uint32_t fatal_mark __noinit;

static struct zephyr_port {
	struct nvs_fs nvs;
	size_t record_max;
	struct k_mutex mutex;
} port;

static int store_read(void *ctx, uint32_t id, void *buf, size_t cap, size_t *len)
{
	struct zephyr_port *p = ctx;

	if (id > UINT16_MAX) {
		return -EINVAL;
	}
	/* NVS refuses a read longer than a sector, though no record is that long. */
	ssize_t n = nvs_read(&p->nvs, (uint16_t)id, buf, MIN(cap, p->record_max));

	if (n == -ENOENT) {
		return IOF_ERR_NOT_FOUND;
	}
	if (n < 0) {
		return (int)n;
	}
	if ((size_t)n > cap) {
		return -ENOSPC;
	}
	*len = (size_t)n;
	return 0;
}

static int store_write(void *ctx, uint32_t id, const void *data, size_t len)
{
	struct zephyr_port *p = ctx;

	/* NVS treats a write of no bytes as a delete. */
	if (id > UINT16_MAX || len == 0) {
		return -EINVAL;
	}
	ssize_t n = nvs_write(&p->nvs, (uint16_t)id, data, len);

	return n < 0 ? (int)n : 0;
}

static int store_delete(void *ctx, uint32_t id)
{
	struct zephyr_port *p = ctx;

	if (id > UINT16_MAX) {
		return -EINVAL;
	}
	return nvs_delete(&p->nvs, (uint16_t)id);
}

static int verify_p256(void *ctx, const uint8_t *key, const struct iof_part *parts,
		       size_t count, const uint8_t *signature)
{
	ARG_UNUSED(ctx);
	psa_hash_operation_t hash = PSA_HASH_OPERATION_INIT;
	uint8_t digest[PSA_HASH_LENGTH(PSA_ALG_SHA_256)];
	size_t digest_len;
	psa_status_t status = psa_hash_setup(&hash, PSA_ALG_SHA_256);

	for (size_t i = 0; i < count && status == PSA_SUCCESS; i++) {
		status = psa_hash_update(&hash, parts[i].data, parts[i].len);
	}
	if (status == PSA_SUCCESS) {
		status = psa_hash_finish(&hash, digest, sizeof(digest), &digest_len);
	}
	if (status != PSA_SUCCESS) {
		psa_hash_abort(&hash);
		return -EINVAL;
	}

	psa_key_attributes_t attributes = PSA_KEY_ATTRIBUTES_INIT;
	psa_key_id_t key_id;

	psa_set_key_type(&attributes, PSA_KEY_TYPE_ECC_PUBLIC_KEY(PSA_ECC_FAMILY_SECP_R1));
	psa_set_key_bits(&attributes, 256);
	psa_set_key_usage_flags(&attributes, PSA_KEY_USAGE_VERIFY_HASH);
	psa_set_key_algorithm(&attributes, PSA_ALG_ECDSA(PSA_ALG_SHA_256));
	if (psa_import_key(&attributes, key, P256_KEY_LEN, &key_id) != PSA_SUCCESS) {
		return -EINVAL;
	}
	status = psa_verify_hash(key_id, PSA_ALG_ECDSA(PSA_ALG_SHA_256), digest, digest_len,
				 signature, P256_SIGNATURE_LEN);
	psa_destroy_key(key_id);
	return status == PSA_SUCCESS ? 0 : -EBADMSG;
}

/* The reset causes the default crash test relies on. */
#define CRASH_CAUSES (RESET_WATCHDOG | RESET_CPU_LOCKUP)

static bool reset_was_crash(void *ctx)
{
	ARG_UNUSED(ctx);
	uint32_t cause = 0;

	/* Off is the safe state: a cause that can't be read counts as a crash. */
	if (hwinfo_get_reset_cause(&cause) != 0) {
		return true;
	}
	return fatal_mark == FATAL_MARK || (cause & CRASH_CAUSES) != 0;
}

static void reset_handled(void *ctx)
{
	ARG_UNUSED(ctx);
	(void)hwinfo_clear_reset_cause();
	fatal_mark = 0;
}

void iof_record_fatal(void)
{
#ifdef CONFIG_IOF_READ_MARKS_IN_FLASH
	/* The chip may clear memory on any restart, so a mark would not last: the watchdog
	 * resets the device instead, and its reset cause is the crash. */
	(void)arch_irq_lock();
	for (;;) {
	}
#else
	fatal_mark = FATAL_MARK;
#endif
}

static uint32_t uptime_s(void *ctx)
{
	ARG_UNUSED(ctx);
	return (uint32_t)(k_uptime_get() / MSEC_PER_SEC);
}

static void lock(void *ctx)
{
	struct zephyr_port *p = ctx;

	(void)k_mutex_lock(&p->mutex, K_FOREVER);
}

static void unlock(void *ctx)
{
	struct zephyr_port *p = ctx;

	(void)k_mutex_unlock(&p->mutex);
}

static bool in_interrupt(void *ctx)
{
	ARG_UNUSED(ctx);
	return k_is_in_isr();
}

#if defined(IOF_CONTACT_LIMIT_S) || defined(IOF_CONFIRM_SAVE_S)
#if !defined(IOF_CONFIRM_SAVE_S)
#define TICK_SAVE_S IOF_CONTACT_SAVE_S
#elif !defined(IOF_CONTACT_LIMIT_S)
#define TICK_SAVE_S IOF_CONFIRM_SAVE_S
#else
#define TICK_SAVE_S MIN(IOF_CONTACT_SAVE_S, IOF_CONFIRM_SAVE_S)
#endif
/* Half the shorter save interval, so that each count is saved about that often. It runs from boot
 * on the system work queue, as the transports' flag set checks do, and does nothing
 * until iof_init succeeds, so no transport or firmware has to call it (IOF-32, IOF-93). */
#define TICK_PERIOD K_MSEC((int64_t)(TICK_SAVE_S) * MSEC_PER_SEC / 2)

static void tick(struct k_work *work)
{
	iof_core_tick();
	(void)k_work_schedule(k_work_delayable_from_work(work), TICK_PERIOD);
}
static K_WORK_DELAYABLE_DEFINE(tick_work, tick);

static int start_tick(void)
{
	(void)k_work_schedule(&tick_work, TICK_PERIOD);
	return 0;
}
SYS_INIT(start_tick, APPLICATION, CONFIG_APPLICATION_INIT_PRIORITY);
#endif

/* Mounts NVS on the partition, one erase page per sector. Sets the largest record. */
static int mount_store(struct nvs_fs *nvs, size_t *record_max)
{
	const struct device *flash = FIXED_PARTITION_NODE_DEVICE(IOF_PARTITION);
	struct flash_pages_info page;

	if (!device_is_ready(flash)) {
		return -ENODEV;
	}
	int rc = flash_get_page_info_by_offs(flash, FIXED_PARTITION_NODE_OFFSET(IOF_PARTITION),
					     &page);
	if (rc != 0) {
		return rc;
	}
	if (page.size > UINT16_MAX) {
		return -ENOTSUP;
	}
	nvs->flash_device = flash;
	nvs->offset = FIXED_PARTITION_NODE_OFFSET(IOF_PARTITION);
	nvs->sector_size = (uint16_t)page.size;
	nvs->sector_count = FIXED_PARTITION_NODE_SIZE(IOF_PARTITION) / page.size;
	rc = nvs_mount(nvs);
	if (rc != 0) {
		return rc;
	}

	/* NVS takes an item up to a sector less four table entries and its data CRC. */
	size_t write_block = flash_get_parameters(flash)->write_block_size;
	size_t ate = ROUND_UP(NVS_ATE_LEN, write_block);

	*record_max = page.size - 4 * ate - (IS_ENABLED(CONFIG_NVS_DATA_CRC) ? 4 : 0);
	return 0;
}

int iof_zephyr_platform(struct iof_platform *platform)
{
	int rc;

	memset(platform, 0, sizeof(*platform));
	k_mutex_init(&port.mutex);
	rc = mount_store(&port.nvs, &port.record_max);
	if (rc != 0) {
		return rc;
	}
	if (psa_crypto_init() != PSA_SUCCESS) {
		return -EIO;
	}

	*platform = (struct iof_platform){
		.ctx = &port,
		.store_read = store_read,
		.store_write = store_write,
		.store_delete = store_delete,
		.store_record_max = port.record_max,
		.verify_p256 = verify_p256,
		.retained = retained,
		.retained_len = sizeof(retained),
		.uptime_s = uptime_s,
		.lock = lock,
		.unlock = unlock,
		.in_interrupt = in_interrupt,
	};

	uint32_t supported = 0;

	/* A chip that can't report a watchdog or lockup reset gives the test nothing. */
	if (hwinfo_get_supported_reset_cause(&supported) != 0 || (supported & CRASH_CAUSES) == 0) {
		return -ENOTSUP;
	}
	platform->reset_was_crash = reset_was_crash;
	platform->reset_handled = reset_handled;
	return 0;
}
