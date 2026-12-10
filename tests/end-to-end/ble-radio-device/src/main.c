/* The device of the BLE radio test (scripts/test-ble-radio.sh): the agent with its BLE
 * transport (agent/ports/zephyr/src/ble.c) on Zephyr's BLE simulation, `nrf52_bsim`, over a
 * simulated radio. The Zephyr gateway (connectors/ble-gateway-example/zephyr-radio)
 * connects to it there.
 *
 * Like a firmware, the device reaches IoF every few seconds (the policy `ADVERTISE_EVERY`),
 * sends its report on the open connection once the agent says one is ready, and confirms
 * its flag once it runs with it on. It logs "e2e: state flag=<on|off> report=<pending|none>"
 * each time that changes, which the test reads. */
#include <stdio.h>

#include <zephyr/bluetooth/bluetooth.h>
#include <zephyr/kernel.h>
#include <zephyr/logging/log.h>

#include "iof/ble.h"
#include "iof/core.h"
#include "iof/iof.h"
#include "iof/zephyr.h"

LOG_MODULE_REGISTER(e2e, LOG_LEVEL_INF);

#define DEVICE_ID "dev-1"
/* How often the device reaches IoF, the firmware's own policy (IOF-101). */
#define ADVERTISE_EVERY K_SECONDS(2)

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

/* The simulation gives no reset cause, and this device never crashes. */
static bool no_crash(void *ctx)
{
	ARG_UNUSED(ctx);
	return false;
}

static void crash_handled(void *ctx)
{
	ARG_UNUSED(ctx);
}

static void flag_changed(struct k_work *work)
{
	ARG_UNUSED(work);
	/* The firmware ran with the flag on, and it works. */
	if (iof_flag_is_on(IOF_FLAG_E2E_FLAG)) {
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
	platform.reset_was_crash = no_crash;
	platform.reset_handled = crash_handled;
	if (iof_init(&config) != 0 || bt_enable(NULL) != 0 || iof_ble_init(DEVICE_ID) != 0) {
		LOG_ERR("the agent or the radio failed to start");
		return 1;
	}
	printf("e2e: listening\n");

	bool was_on = false;
	bool was_pending = false;
	bool first = true;
	int64_t last_contact = -ADVERTISE_EVERY.ticks;

	while (true) {
		uint8_t peek[512];
		size_t len;
		uint32_t sequence;
		bool on = iof_flag_is_on(IOF_FLAG_E2E_FLAG);
		bool pending = iof_core_report_take(peek, sizeof(peek), &len, &sequence) !=
			       IOF_ERR_NO_REPORT;

		if (first || on != was_on || pending != was_pending) {
			printf("e2e: state flag=%s report=%s\n", on ? "on" : "off",
			       pending ? "pending" : "none");
			first = false;
			was_on = on;
			was_pending = pending;
		}
		if (k_uptime_get() - last_contact >= 2000) {
			/* The firmware's policy: be reachable every two seconds, until a
			 * gateway connects. */
			last_contact = k_uptime_get();
			(void)iof_ble_advertise(BT_LE_ADV_CONN_FAST_1);
		}
		if (pending) {
			/* The report waits for an open connection, once the agent says it is
			 * ready; with none it is not sent and stays pending. */
			(void)iof_ble_report_send();
		}
		(void)k_sem_take(&report_ready, K_MSEC(200));
	}
	return 0;
}
