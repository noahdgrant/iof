/* The device of the MQTT end-to-end test (scripts/test-end-to-end-mqtt.sh): the agent and
 * its MQTT transport, connected to a broker. On native_sim the broker's address and port
 * are the test arguments (-testargs <address> <port>); on a board, such as the hardware
 * tests' (scripts/test-board-mqtt.sh), they are CONFIG_E2E_BROKER_ADDRESS and
 * CONFIG_E2E_BROKER_PORT, reached over Ethernet on the board's USB. Its client ID is its
 * device ID, and its topics are those of the MQTT connector under the root iof, or with
 * overlay-shadow.conf those of its thing's named shadow "iof", under the key "iof"
 * (scripts/test-end-to-end-aws-shadow.sh), or with overlay-twin.conf IoT Hub's twin topics,
 * under the key "iof" (scripts/test-end-to-end-azure-twin.sh).
 *
 * Like a firmware, it checks in when the agent says a report is ready and every two
 * seconds, so that a report not delivered goes again and a flag change reaches it, and it
 * confirms its flag once it runs with it on. It logs
 * "e2e: state flag=<on|off> report=<pending|none>" each time that changes, which the test
 * reads. */
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include <zephyr/kernel.h>
#include <zephyr/logging/log.h>
#include <zephyr/net/mqtt.h>
#include <zephyr/net/socket.h>

#ifdef CONFIG_ARCH_POSIX
#include <cmdline.h>
#endif
#ifdef CONFIG_USB_DEVICE_STACK_NEXT
#include <sample_usbd.h>
#include <zephyr/net/net_config.h>
#endif

#include "iof/core.h"
#include "iof/iof.h"
#include "iof/mqtt.h"
#include "iof/zephyr.h"

LOG_MODULE_REGISTER(e2e, LOG_LEVEL_INF);

#define DEVICE_ID "dev-1"
#define CHECK_IN_PERIOD_MS 2000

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
	if (iof_flag_is_on(IOF_FLAG_E2E_FLAG)) {
		iof_flag_confirm(IOF_FLAG_E2E_FLAG);
	}
}
static K_WORK_DEFINE(confirm_work, flag_changed);

static atomic_t report_ready;

void iof_app_report_ready(void)
{
	atomic_set(&report_ready, 1);
}

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
	ARG_UNUSED(flag);
	ARG_UNUSED(reason);
	k_work_submit(&confirm_work);
}

static struct mqtt_client client;
static struct sockaddr_in broker;
static uint8_t rx_buf[256];
static uint8_t tx_buf[256];
static bool connected;

/* The application's client callback passes every event to the transport first. */
static void event(struct mqtt_client *c, const struct mqtt_evt *evt)
{
	if (iof_mqtt_event(c, evt)) {
		return;
	}
	if (evt->type == MQTT_EVT_CONNACK) {
		connected = evt->result == 0;
		LOG_INF("connected: %d", evt->result);
	} else if (evt->type == MQTT_EVT_DISCONNECT) {
		connected = false;
		LOG_INF("disconnected: %d", evt->result);
	}
}

static int connect(void)
{
	mqtt_client_init(&client);
	client.broker = &broker;
	client.evt_cb = event;
	client.client_id.utf8 = (const uint8_t *)DEVICE_ID;
	client.client_id.size = strlen(DEVICE_ID);
#ifdef CONFIG_IOF_MQTT_TWIN
	/* IoT Hub's user name for a device. The stand-in's broker takes any; a real hub also
	 * needs the device's signature as the password, and TLS. */
	static struct mqtt_utf8 user_name =
		MQTT_UTF8_LITERAL("fleet.azure-devices.net/" DEVICE_ID "/?api-version=2021-04-12");

	client.user_name = &user_name;
#endif
#if defined(CONFIG_MQTT_VERSION_5_0)
	client.protocol_version = MQTT_VERSION_5_0;
#else
	client.protocol_version = MQTT_VERSION_3_1_1;
#endif
	client.rx_buf = rx_buf;
	client.rx_buf_size = sizeof(rx_buf);
	client.tx_buf = tx_buf;
	client.tx_buf_size = sizeof(tx_buf);
	client.transport.type = MQTT_TRANSPORT_NON_SECURE;
	return mqtt_connect(&client);
}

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

/* Sets the broker's address from the test arguments on native_sim, and from the
 * configuration on a board. */
static int set_broker(void)
{
	const char *address;
	int port;

	broker.sin_family = AF_INET;
#ifdef CONFIG_ARCH_POSIX
	int argc;
	char **argv;

	native_get_test_cmd_line_args(&argc, &argv);
	if (argc < 2) {
		LOG_ERR("give the broker: -testargs <address> <port>");
		return -EINVAL;
	}
	address = argv[0];
	port = atoi(argv[1]);
#else
	BUILD_ASSERT(sizeof(CONFIG_E2E_BROKER_ADDRESS) > 1,
		     "Set CONFIG_E2E_BROKER_ADDRESS to the broker's IPv4 address");
	address = CONFIG_E2E_BROKER_ADDRESS;
	port = CONFIG_E2E_BROKER_PORT;
#endif
	broker.sin_port = htons((uint16_t)port);
	if (zsock_inet_pton(AF_INET, address, &broker.sin_addr) != 1) {
		LOG_ERR("not an IPv4 address: %s", address);
		return -EINVAL;
	}
	return 0;
}

static bool report_pending(void)
{
	static uint8_t scratch[CONFIG_IOF_MQTT_REPORT_SIZE];
	size_t len;
	uint32_t sequence;

	return iof_core_report_take(scratch, sizeof(scratch), &len, &sequence) !=
	       IOF_ERR_NO_REPORT;
}

int main(void)
{
	if (set_broker() != 0) {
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
#ifdef CONFIG_IOF_MQTT_SHADOW
#define SHADOW IOF_MQTT_AWS_NAMED_SHADOW(DEVICE_ID, "iof")
	static const struct iof_mqtt_shadow shadow = {
		.key = "iof",
		.accepted_topic = SHADOW "update/accepted",
		.rejected_topic = SHADOW "update/rejected",
	};
	static const struct iof_mqtt_config mqtt_config = {
		.client = &client,
		.check_in_topic = SHADOW "update",
		.flag_set_topic = SHADOW "update/delta",
		.message_id = 1,
		.shadow = &shadow,
	};
#elif defined(CONFIG_IOF_MQTT_TWIN)
	/* IoT Hub's twin topics name no device: the connection is the device's. */
	static const struct iof_mqtt_twin twin = {.key = "iof"};
	static const struct iof_mqtt_config mqtt_config = {
		.client = &client,
		.message_id = 1,
		.twin = &twin,
	};
#else
	static const struct iof_mqtt_config mqtt_config = {
		.client = &client,
		.check_in_topic = "iof/" DEVICE_ID "/check-in",
		.flag_set_topic = "iof/" DEVICE_ID "/flag-set",
		.message_id = 1,
	};
#endif
	if (start_network() != 0) {
		LOG_ERR("the network failed to start");
		return 1;
	}
	if (iof_mqtt_init(&mqtt_config) != 0) {
		LOG_ERR("the MQTT transport failed to start");
		return 1;
	}
	/* A board's link comes up after it starts: the Pi addresses its end of the USB
	 * Ethernet only once it sees the board. */
	while ((rc = connect()) != 0) {
		LOG_WRN("no connection to the broker yet: %d", rc);
		k_sleep(K_SECONDS(1));
	}

	bool was_on = false;
	bool was_pending = false;
	bool first = true;
	int64_t next_check_in = 0;

	/* The application's loop: it reads the broker, keeps the connection alive and runs
	 * the firmware's check-in policy. Only it checks in. */
	while (true) {
		struct zsock_pollfd fd = {.fd = client.transport.tcp.sock, .events = ZSOCK_POLLIN};

		if (zsock_poll(&fd, 1, 100) > 0) {
			if (mqtt_input(&client) != 0 && !connected) {
				LOG_ERR("the connection to the broker was lost");
				return 1;
			}
		}
		(void)mqtt_live(&client);
		if (atomic_cas(&report_ready, 1, 0) || k_uptime_get() >= next_check_in) {
			if (iof_mqtt_check_in() == 0) {
				next_check_in = k_uptime_get() + CHECK_IN_PERIOD_MS;
			}
		}

		bool on = iof_flag_is_on(IOF_FLAG_E2E_FLAG);
		bool pending = report_pending();

		if (first || on != was_on || pending != was_pending) {
			printf("e2e: state flag=%s report=%s\n", on ? "on" : "off",
			       pending ? "pending" : "none");
			first = false;
			was_on = on;
			was_pending = pending;
		}
	}
	return 0;
}
