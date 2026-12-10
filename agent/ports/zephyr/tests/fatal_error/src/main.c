/* A fatal error with read marks in flash (agent design v1.4, Crash detection and read
 * marks), raised through Zephyr's fatal error handler on a chip that clears memory on a
 * watchdog reset.
 *
 * At power on the firmware takes a flag set that turns flag-a and flag-b on trial, reads
 * flag-a, which reads on, and raises a fatal error. Its handler calls iof_record_fatal,
 * then restarts, as a firmware's would; iof_record_fatal never returns, so the watchdog
 * resets the device. After the watchdog reset the firmware clears retained memory, as
 * such a chip does, and starts the agent, which must revert flag-a, read in the boot
 * that ended, and keep flag-b, never read, on trial.
 *
 * On mps2/an385 the CMSDK watchdog resets the device; its first expiry, an NMI, plays
 * the chip's reset cause register. On native_sim, scripts/check-zephyr.sh plays the
 * watchdog: it stops the device once the handler is reached, and starts it again on the
 * same flash with the test argument "watchdog". */
#include <errno.h>
#include <string.h>

#include <zephyr/drivers/hwinfo.h>
#include <zephyr/drivers/watchdog.h>
#include <zephyr/fatal.h>
#include <zephyr/kernel.h>
#include <zephyr/sys/printk.h>
#include <zephyr/sys/reboot.h>

#ifdef CONFIG_ARCH_POSIX
#include <cmdline.h>
#endif

#include "iof/core.h"
#include "iof/iof.h"
#include "iof/zephyr.h"

/* The chip's reset cause register, which a reset does not clear. These replace Zephyr's
 * weak hwinfo functions, which report that the chip has none. */
#define CAUSE_SET 0x5e7ca05eu
static uint32_t reset_cause __noinit;
static uint32_t reset_cause_set __noinit;

int z_impl_hwinfo_get_supported_reset_cause(uint32_t *supported)
{
	*supported = RESET_POR | RESET_SOFTWARE | RESET_WATCHDOG;
	return 0;
}

int z_impl_hwinfo_get_reset_cause(uint32_t *cause)
{
	*cause = reset_cause_set == CAUSE_SET ? reset_cause : RESET_POR;
	return 0;
}

int z_impl_hwinfo_clear_reset_cause(void)
{
	reset_cause_set = 0;
	return 0;
}

static void set_reset_cause(uint32_t cause)
{
	reset_cause = cause;
	reset_cause_set = CAUSE_SET;
}

void k_sys_fatal_error_handler(unsigned int reason, const struct arch_esf *esf)
{
	ARG_UNUSED(reason);
	ARG_UNUSED(esf);
	printk("fatal-error: in the fatal error handler\n");
	iof_record_fatal();
	printk("fatal-error: restarting\n");
	sys_reboot(SYS_REBOOT_COLD);
}

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
	ARG_UNUSED(flag);
	ARG_UNUSED(reason);
}

void iof_app_report_ready(void)
{
}

/* The test's flag set is not signed: it checks crashes, not signatures. */
static int accept_signature(void *ctx, const uint8_t *key, const struct iof_part *parts,
			    size_t count, const uint8_t *signature)
{
	ARG_UNUSED(ctx);
	ARG_UNUSED(key);
	ARG_UNUSED(parts);
	ARG_UNUSED(count);
	ARG_UNUSED(signature);
	return 0;
}

/* COSE_Sign1 (ESP256, key ID 1) holding the flag set {0: [1, 0], 1: "d", 2: 1,
 * 3: [{0: "flag-a"}, {0: "flag-b"}], 4: []}, with a signature of zeros. */
static const uint8_t flag_set[] = {
	0xd2, 0x84, 0x46, 0xa2, 0x01, 0x28, 0x04, 0x41, 0x01, 0xa0, 0x58, 0x20,
	0xa5, 0x00, 0x82, 0x01, 0x00, 0x01, 0x61, 0x64, 0x02, 0x01, 0x03, 0x82,
	0xa1, 0x00, 0x66, 'f', 'l', 'a', 'g', '-', 'a',
	0xa1, 0x00, 0x66, 'f', 'l', 'a', 'g', '-', 'b',
	0x04, 0x80,
	0x58, 0x40,
	0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
	0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
	0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
	0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
};

static struct iof_platform platform;
static const uint8_t point[65] = {0x04};
static const struct iof_key key = {.id = 1, .point = point};
static const struct iof_config config = {
	.platform = &platform,
	.device_id = "d",
	.firmware_version = "1.0.0",
	.hardware_revision = "r1",
	.keys = &key,
	.key_count = 1,
};

#if DT_HAS_ALIAS(watchdog0)
/* The watchdog's first expiry: the chip records the reset cause the second makes. */
static void watchdog_expired(const struct device *dev, int channel)
{
	ARG_UNUSED(dev);
	ARG_UNUSED(channel);
	set_reset_cause(RESET_WATCHDOG);
}

static int start_watchdog(void)
{
	const struct device *wdt = DEVICE_DT_GET(DT_ALIAS(watchdog0));
	const struct wdt_timeout_cfg timeout = {
		.window.max = 100,
		.callback = watchdog_expired,
		.flags = WDT_FLAG_RESET_SOC,
	};

	if (!device_is_ready(wdt) || wdt_install_timeout(wdt, &timeout) < 0) {
		return -ENODEV;
	}
	return wdt_setup(wdt, 0);
}
#else
static int start_watchdog(void)
{
	return 0;
}
#endif

int main(void)
{
#ifdef CONFIG_ARCH_POSIX
	int argc;
	char **argv;

	native_get_test_cmd_line_args(&argc, &argv);
	set_reset_cause(argc > 0 && strcmp(argv[0], "watchdog") == 0 ? RESET_WATCHDOG
								   : RESET_POR);
#endif
	uint32_t cause = 0;

	(void)hwinfo_get_reset_cause(&cause);
	if (iof_zephyr_platform(&platform) != 0) {
		printk("fatal-error: the platform layer failed to start\n");
		return 0;
	}
	platform.verify_p256 = accept_signature;

	if (cause == RESET_WATCHDOG) {
		printk("fatal-error: watchdog reset\n");
		/* The chip clears memory on a watchdog reset. */
		memset(platform.retained, 0, platform.retained_len);
		if (iof_init(&config) != 0) {
			printk("fatal-error: the agent failed to start\n");
			return 0;
		}
		printk("fatal-error: flag-a=%s flag-b=%s\n",
		       iof_flag_is_on(IOF_FLAG_FLAG_A) ? "on" : "off",
		       iof_flag_is_on(IOF_FLAG_FLAG_B) ? "on" : "off");
		return 0;
	}

	printk("fatal-error: power on\n");
	if (iof_init(&config) != 0 || iof_core_receive(flag_set, sizeof(flag_set)) != 0) {
		printk("fatal-error: the agent did not take the flag set\n");
		return 0;
	}
	printk("fatal-error: flag-a=%s\n", iof_flag_is_on(IOF_FLAG_FLAG_A) ? "on" : "off");
	if (start_watchdog() != 0) {
		printk("fatal-error: the watchdog did not start\n");
		return 0;
	}
	k_oops();
	return 0;
}
