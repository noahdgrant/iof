/* The device of the serial end-to-end test (scripts/test-end-to-end-serial.sh): the agent
 * and the serial example's transport (iof/serial.h), with a connector on the
 * other end of the UART the chosen node iof,serial names. On native_sim that UART is a
 * pseudo terminal whose path the device prints. Its device ID is "dev-1".
 *
 * Like a firmware, it sends the pending report when the agent says one is ready, and
 * again until it is delivered, and confirms its flag once it runs with it on (a build
 * with E2E_NEVER_CONFIRMS leaves it on trial). It runs its other flag, soaked, which it
 * has no confirm call for: its file states a condition. It logs
 * "e2e: state flag=<on|off> report=<pending|none>" each time that changes, which the test
 * reads. */
#include <errno.h>
#include <stdio.h>
#include <string.h>

#include <zephyr/kernel.h>
#include <zephyr/logging/log.h>

#include "iof/core.h"
#include "iof/iof.h"
#include "iof/zephyr.h"
#include "iof/serial.h"

LOG_MODULE_REGISTER(e2e, LOG_LEVEL_INF);

#define DEVICE_ID "dev-1"

static const uint8_t key_1[] = {
#include "key-1-public.inc"
};
static const struct iof_key key = {.id = 1, .point = key_1};

static struct iof_platform platform;
static const struct iof_config config = {
	.platform = &platform,
	.device_id = DEVICE_ID,
	.firmware_version = "1.0.0",
	.hardware_revision = "r1",
	.keys = &key,
	.key_count = 1,
};

#ifdef CONFIG_ARCH_POSIX
/* native_sim gives no reset cause, and this device never crashes. */
static bool no_crash(void *ctx)
{
	ARG_UNUSED(ctx);
	return false;
}

static void crash_handled(void *ctx)
{
	ARG_UNUSED(ctx);
}
#endif

static void flag_changed(struct k_work *work)
{
	ARG_UNUSED(work);
	/* The firmware ran with the flag on, and it works. */
	if (!IS_ENABLED(E2E_NEVER_CONFIRMS) && iof_flag_is_on(IOF_FLAG_E2E_FLAG)) {
		iof_flag_confirm(IOF_FLAG_E2E_FLAG);
	}
}
static K_WORK_DEFINE(confirm_work, flag_changed);

/* Wakes the loop in main, which sends the reports. */
static K_SEM_DEFINE(report_ready, 0, 1);

void iof_app_report_ready(void)
{
	k_sem_give(&report_ready);
}

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
	ARG_UNUSED(flag);
	ARG_UNUSED(reason);
	k_work_submit(&confirm_work);
}

int main(void)
{
	int rc = iof_zephyr_platform(&platform);

	if (rc != 0 && rc != -ENOTSUP) {
		LOG_ERR("the platform layer failed to start");
		return 1;
	}
#ifdef CONFIG_ARCH_POSIX
	platform.reset_was_crash = no_crash;
	platform.reset_handled = crash_handled;
#endif
	if (iof_init(&config) != 0) {
		LOG_ERR("the agent failed to start");
		return 1;
	}

	const struct iof_serial_config serial = {
		.uart = DEVICE_DT_GET(DT_CHOSEN(iof_serial)),
		.device_id = DEVICE_ID,
		.checkin_period_s = 2,
		.ack_timeout_ms = 500,
	};

	if (iof_serial_start(&serial) != 0) {
		LOG_ERR("the serial transport failed to start");
		return 1;
	}

	bool was_on = false;
	bool was_pending = false;
	bool first = true;

	/* The firmware's report policy: send as soon as a report waits, and try again each
	 * half second until it is delivered. Only this loop sends, so the agent's pending
	 * report is never taken behind the transport's back. */
	while (true) {
		bool on = iof_flag_is_on(IOF_FLAG_E2E_FLAG);

		(void)iof_flag_is_on(IOF_FLAG_SOAKED);
		bool pending = iof_serial_report_send() != IOF_ERR_NO_REPORT;

		if (first || on != was_on || pending != was_pending) {
			printf("e2e: state flag=%s report=%s\n", on ? "on" : "off",
			       pending ? "pending" : "none");
			first = false;
			was_on = on;
			was_pending = pending;
		}
		(void)k_sem_take(&report_ready, K_MSEC(500));
	}
	return 0;
}
