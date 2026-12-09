/* The device of the end-to-end test (scripts/test-end-to-end.sh): the agent and its
 * LwM2M transport, registered in Queue Mode with a Leshan server. On native_sim the
 * server's URI is the first test argument (-testargs <uri>); on a board, such as the
 * hardware tests' (scripts/test-board.sh), it is CONFIG_E2E_SERVER_URI, reached over
 * Ethernet on the board's USB. Its endpoint name is its device ID.
 *
 * Like a firmware, it sends the pending report when the agent says one is ready, and
 * again until it is delivered, and confirms its flag once it runs with it on. It logs
 * "e2e: state flag=<on|off> report=<pending|none>" each time that changes, and "e2e: asleep"
 * each time its Queue Mode listen window closes, which the test reads. */
#include <errno.h>
#include <stdio.h>
#include <string.h>

#include <zephyr/kernel.h>
#include <zephyr/logging/log.h>
#include <zephyr/net/lwm2m.h>

#ifdef CONFIG_ARCH_POSIX
#include <cmdline.h>
#endif
#ifdef CONFIG_USB_DEVICE_STACK_NEXT
#include <sample_usbd.h>
#include <zephyr/net/net_config.h>
#endif

#include "iof/core.h"
#include "iof/iof.h"
#include "iof/lwm2m.h"
#include "iof/zephyr.h"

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

/* The server's URI, from the first test argument. */
static const char *server_uri(void)
{
	int argc;
	char **argv;

	native_get_test_cmd_line_args(&argc, &argv);
	return argc < 1 ? NULL : argv[0];
}
#else
BUILD_ASSERT(sizeof(CONFIG_E2E_SERVER_URI) > 1,
	     "Set CONFIG_E2E_SERVER_URI to the Leshan server's URI");

static const char *server_uri(void)
{
	return CONFIG_E2E_SERVER_URI;
}
#endif

#ifdef CONFIG_USB_DEVICE_STACK_NEXT
/* Starts Ethernet on the board's USB, as Zephyr's USB network samples do, then sets the
 * board's IPv4 address from its CONFIG_NET_CONFIG_ settings. */
static int start_network(void)
{
	struct usbd_context *usbd = sample_usbd_init_device(NULL);

	if (usbd == NULL) {
		return -ENODEV;
	}
	int rc = usbd_enable(usbd);

	if (rc != 0) {
		return rc;
	}
	return net_config_init_app(NULL, "e2e: network");
}
#else
static int start_network(void)
{
	return 0;
}
#endif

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

static void rd_event(struct lwm2m_ctx *ctx, enum lwm2m_rd_client_event event)
{
	ARG_UNUSED(ctx);
	if (event == LWM2M_RD_CLIENT_EVENT_QUEUE_MODE_RX_OFF) {
		printf("e2e: asleep\n");
	}
	iof_lwm2m_rd_event(event);
}

static void observe_event(enum lwm2m_observe_event event, struct lwm2m_obj_path *path,
			  void *user_data)
{
	iof_lwm2m_observe_event(event, path, user_data);
}

static struct lwm2m_ctx client;

int main(void)
{
	const char *uri = server_uri();

	if (uri == NULL) {
		LOG_ERR("give the server URI: -testargs coap://<host>:<port>");
		return 1;
	}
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

	if (start_network() != 0) {
		LOG_ERR("the network failed to start");
		return 1;
	}
	lwm2m_set_string(&LWM2M_OBJ(0, 0, 0), uri);
	lwm2m_set_u8(&LWM2M_OBJ(0, 0, 2), 3); /* NoSec */
	lwm2m_set_u16(&LWM2M_OBJ(0, 0, 10), CONFIG_LWM2M_SERVER_DEFAULT_SSID);
	lwm2m_set_u16(&LWM2M_OBJ(1, 0, 0), CONFIG_LWM2M_SERVER_DEFAULT_SSID);
	client.sock_fd = -1;
	if (lwm2m_rd_client_start(&client, DEVICE_ID, 0, rd_event, observe_event) != 0) {
		LOG_ERR("the LwM2M client failed to start");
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
		bool pending = iof_lwm2m_report_send() != IOF_ERR_NO_REPORT;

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
