/* An application that takes flag sets from IoF over its own LwM2M client (docs/zephyr.md).
 *
 * It starts the agent before its LwM2M client, registers with the server in
 * CONFIG_APP_LWM2M_SERVER under its hardware ID, which is also its device ID, and passes
 * the client's events to the agent's transport. It sends each report when the agent says
 * one is ready, and again until it is delivered. It runs its new greeting while that flag
 * is on, and confirms it once it has worked. */
#include <errno.h>
#include <stdio.h>

#include <zephyr/drivers/hwinfo.h>
#include <zephyr/fatal.h>
#include <zephyr/kernel.h>
#include <zephyr/logging/log.h>
#include <zephyr/net/lwm2m.h>
#include <zephyr/sys/reboot.h>

#include "iof/iof.h"
#include "iof/lwm2m.h"
#include "iof/zephyr.h"

LOG_MODULE_REGISTER(app, LOG_LEVEL_INF);

static const uint8_t operator_key[] = {
#include "operator_key.inc"
};
/* The key ID the operator gave this key in IoF's [signer]. */
static const struct iof_key key = {.id = 1, .point = operator_key};

/* The device ID: the hardware ID in hex, which is also the LwM2M endpoint name. */
static char device_id[2 * 16 + 1];

static struct iof_platform platform;
static const struct iof_config config = {
	.platform = &platform,
	.device_id = device_id,
	.firmware_version = "1.0.0",
	.hardware_revision = "r1",
	.keys = &key,
	.key_count = 1,
};

/* A crash restarts the device. iof_record_fatal leaves a mark that only the default crash
 * test of iof_zephyr_platform reads: there, the next start finds the crash and reverts the
 * flags read on trial. On native_sim this sample's own test replaces it and ignores the
 * mark, so a crash there reverts nothing. */
void k_sys_fatal_error_handler(unsigned int reason, const struct arch_esf *esf)
{
	ARG_UNUSED(reason);
	ARG_UNUSED(esf);
	iof_record_fatal();
	sys_reboot(SYS_REBOOT_COLD);
}

#ifdef CONFIG_ARCH_POSIX
/* For the simulator only, which reports neither a watchdog nor a CPU lockup reset cause.
 * This test never finds a crash, so a crash reverts nothing: never build it for a real
 * board. A firmware on such a chip supplies a test that can tell, such as from a mark of
 * its own in memory a restart keeps. */
static bool app_reset_was_crash(void *ctx)
{
	ARG_UNUSED(ctx);
	return false;
}

static void app_reset_handled(void *ctx)
{
	ARG_UNUSED(ctx);
}
#endif

/* Wakes the loop in main, which sends the reports. */
static K_SEM_DEFINE(report_ready, 0, 1);

void iof_app_report_ready(void)
{
	k_sem_give(&report_ready);
}

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
	ARG_UNUSED(reason);
	LOG_INF("%s is now %s", iof_flag_table[flag].name, iof_flag_is_on(flag) ? "on" : "off");
}

/* A restart flag's change waits for the next start. The agent never restarts the device:
 * the application chooses when, such as at its next idle moment. */
void iof_app_restart_pending(enum iof_flag flag, enum iof_reason reason)
{
	static const char *const why[] = {"a change", "a disabled flag", "a revert"};

	LOG_INF("%s waits for a restart, after %s", iof_flag_table[flag].name, why[reason]);
}

static void rd_event(struct lwm2m_ctx *ctx, enum lwm2m_rd_client_event event)
{
	ARG_UNUSED(ctx);
	iof_lwm2m_rd_event(event);
}

static void observe_event(enum lwm2m_observe_event event, struct lwm2m_obj_path *path,
			  void *user_data)
{
	iof_lwm2m_observe_event(event, path, user_data);
}

static int read_device_id(void)
{
	uint8_t id[(sizeof(device_id) - 1) / 2];
	ssize_t len = hwinfo_get_device_id(id, sizeof(id));

	if (len <= 0) {
		return len < 0 ? (int)len : -ENODATA;
	}
	for (ssize_t i = 0; i < len; i++) {
		snprintf(&device_id[2 * i], 3, "%02x", id[i]);
	}
	return 0;
}

static struct lwm2m_ctx client;

int main(void)
{
	if (read_device_id() != 0) {
		LOG_ERR("the device has no hardware ID");
		return 1;
	}
	int rc = iof_zephyr_platform(&platform);

	if (rc == -ENOTSUP) {
#ifdef CONFIG_ARCH_POSIX
		platform.reset_was_crash = app_reset_was_crash;
		platform.reset_handled = app_reset_handled;
#else
		/* The agent does not start and every flag stays off. */
		LOG_ERR("this chip reports no crash reset cause: supply a crash test of your own");
#endif
	} else if (rc != 0) {
		LOG_ERR("the platform layer failed to start: %d", rc);
		return 1;
	}
	/* Until it starts, and if it fails to, every flag reads off. */
	if (iof_init(&config) != 0) {
		LOG_ERR("the agent failed to start");
	}

	lwm2m_set_string(&LWM2M_OBJ(0, 0, 0), CONFIG_APP_LWM2M_SERVER);
	lwm2m_set_u8(&LWM2M_OBJ(0, 0, 2), 3); /* NoSec */
	lwm2m_set_u16(&LWM2M_OBJ(0, 0, 10), CONFIG_LWM2M_SERVER_DEFAULT_SSID);
	lwm2m_set_u16(&LWM2M_OBJ(1, 0, 0), CONFIG_LWM2M_SERVER_DEFAULT_SSID);
	client.sock_fd = -1;
	if (lwm2m_rd_client_start(&client, device_id, 0, rd_event, observe_event) != 0) {
		LOG_ERR("the LwM2M client failed to start");
		return 1;
	}

	/* The report policy: send as soon as a report waits, and try again every few seconds
	 * until it is delivered. A report not delivered stays pending for the next call. */
	while (true) {
		(void)k_sem_take(&report_ready, K_SECONDS(5));
		(void)iof_lwm2m_report_send();

		if (iof_flag_is_on(IOF_FLAG_NEW_GREETING)) {
			LOG_INF("hello from the new greeting");
			/* It ran and worked, so it ends its trial. */
			iof_flag_confirm(IOF_FLAG_NEW_GREETING);
		}
	}
	return 0;
}
