/* The MQTT transport on native_sim, through Zephyr's MQTT client and a fake broker, on
 * MQTT 3.1.1 or 5 as the test case picks (IOF-62, IOF-137, IOF-138): the subscription,
 * flag sets, check-ins, their delivery and server contact, on the plain topics and, in a
 * build with CONFIG_IOF_MQTT_SHADOW, in shadow mode (design/aws-shadow.md), and with
 * CONFIG_IOF_MQTT_TWIN in twin mode (design/azure-twin.md). */
#include <errno.h>
#include <string.h>

#include <zephyr/kernel.h>
#include <zephyr/net/mqtt.h>
#include <zephyr/net/socket.h>
#include <zephyr/storage/flash_map.h>
#include <zephyr/ztest.h>

#include "iof/core.h"
#include "iof/iof.h"
#include "iof/mqtt.h"
#include "iof/zephyr.h"

#include "broker.h"

#define WAIT K_SECONDS(10)
#define WAIT_MS 10000

#define CHECK_IN_TOPIC "iof/dev-1/check-in"
#define FLAG_SET_TOPIC "iof/dev-1/flag-set"
#define MESSAGE_ID 0x1f0f

/* The shared vector protocol/vectors/signed-flag-set/ok-large: 406 bytes for device dev-1,
 * signed with key 1, that turns on thirty flags. */
static const uint8_t ok_large[] = {
#include "ok-large.inc"
};
static const uint8_t key_1[] = {
#include "key-1-public.inc"
};
static const struct iof_key key = {.id = 1, .point = key_1};

static struct iof_platform platform;
/* The store's writes fail while a test sets this, as on a worn or full flash. */
static bool fail_store;
static int (*real_store_write)(void *ctx, uint32_t id, const void *data, size_t len);

static int store_write(void *ctx, uint32_t id, const void *data, size_t len)
{
	return fail_store ? -EIO : real_store_write(ctx, id, data, len);
}
static const struct iof_config config = {
	.platform = &platform,
	.device_id = "dev-1",
	.firmware_version = "1.0.0",
	.hardware_revision = "r1",
	.keys = &key,
	.key_count = 1,
};

static uint32_t fake_uptime;

static uint32_t uptime_s(void *ctx)
{
	ARG_UNUSED(ctx);
	return fake_uptime;
}

static bool no_crash(void *ctx)
{
	ARG_UNUSED(ctx);
	return false;
}

static void crash_handled(void *ctx)
{
	ARG_UNUSED(ctx);
}

/* Counts past one, so a test can see that a second report did not follow. */
static K_SEM_DEFINE(report_ready, 0, 2);
static K_SEM_DEFINE(release_check, 0, 1);
static bool hold_check;

void iof_app_report_ready(void)
{
	k_sem_give(&report_ready);
}

/* The core calls this while it applies a set, on the work queue the transport checks
 * sets on; a test may hold it there. */
void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
	ARG_UNUSED(flag);
	ARG_UNUSED(reason);
	if (hold_check) {
		hold_check = false;
		zassert_ok(k_sem_take(&release_check, WAIT));
	}
}

/* The application's client. */
static struct mqtt_client client;
static struct sockaddr_in broker_addr;
static uint8_t rx_buf[256];
static uint8_t tx_buf[256];
static struct iof_mqtt_config mqtt_config;

/* The events the client gave since the last reset, by type, and whether the transport
 * took each. A message the transport leaves to the application lands in app_payload. */
static uint32_t seen;
static uint32_t taken;
static uint8_t app_payload[64];
static size_t app_payload_len;

static void event(struct mqtt_client *c, const struct mqtt_evt *evt)
{
	bool transport = iof_mqtt_event(c, evt);

	seen |= BIT(evt->type);
	if (transport) {
		taken |= BIT(evt->type);
	} else if (evt->type == MQTT_EVT_PUBLISH) {
		const struct mqtt_publish_param *p = &evt->param.publish;
		struct mqtt_puback_param ack = {.message_id = p->message_id};

		app_payload_len = p->message.payload.len;
		zassert_true(app_payload_len <= sizeof(app_payload));
		zassert_ok(mqtt_readall_publish_payload(c, app_payload, app_payload_len));
		zassert_ok(mqtt_publish_qos1_ack(c, &ack));
	}
}

/* Hands the client what the broker sent until it gives an event of this type. */
static void pump_until(enum mqtt_evt_type type)
{
	while ((seen & BIT(type)) == 0) {
		struct zsock_pollfd fd = {.fd = client.transport.tcp.sock, .events = ZSOCK_POLLIN};

		zassert_equal(zsock_poll(&fd, 1, WAIT_MS), 1, "the broker sent nothing");
		zassert_ok(mqtt_input(&client));
	}
}

static void reset_events(void)
{
	seen = 0;
	taken = 0;
}

/* The client and the broker take messages in order, so once the ping is answered each
 * has handled every packet the other sent before. */
static void sync(void)
{
	reset_events();
	zassert_ok(mqtt_ping(&client));
	broker_pong();
	pump_until(MQTT_EVT_PINGRESP);
}

/* Connects the application's client; the broker kept the session or not. */
static void connect(bool session_present)
{
	mqtt_client_init(&client);
	client.broker = &broker_addr;
	client.evt_cb = event;
	client.client_id.utf8 = (const uint8_t *)"dev-1";
	client.client_id.size = strlen("dev-1");
#if defined(CONFIG_MQTT_VERSION_5_0)
	client.protocol_version = MQTT_VERSION_5_0;
#else
	client.protocol_version = MQTT_VERSION_3_1_1;
#endif
	client.clean_session = session_present ? 0 : 1;
	client.rx_buf = rx_buf;
	client.rx_buf_size = sizeof(rx_buf);
	client.tx_buf = tx_buf;
	client.tx_buf_size = sizeof(tx_buf);
	client.transport.type = MQTT_TRANSPORT_NON_SECURE;
	reset_events();
	zassert_ok(mqtt_connect(&client));
	broker_accept(session_present);
	pump_until(MQTT_EVT_CONNACK);
	zassert_false(taken & BIT(MQTT_EVT_CONNACK), "CONNACK is the application's too");
}

/* Takes the transport's subscription and grants it. */
static void grant_subscription(const char *flag_set_topic)
{
	struct broker_subscribe subscribe;

	broker_receive_subscribe(&subscribe);
	zassert_str_equal(subscribe.topic, flag_set_topic);
	zassert_equal(subscribe.qos, 1);
	zassert_equal(subscribe.message_id, MESSAGE_ID);
	reset_events();
	broker_suback(subscribe.message_id, 1);
	pump_until(MQTT_EVT_SUBACK);
	zassert_true(taken & BIT(MQTT_EVT_SUBACK));
}

/* Connects on a clean session and acknowledges the transport's subscription. */
static void connect_and_subscribe(const char *flag_set_topic)
{
	connect(false);
	grant_subscription(flag_set_topic);
}

/* Drops the client's connection, as a lost link does. */
static void disconnect(void)
{
	(void)mqtt_abort(&client);
	broker_close();
}

/* The suites share one broker: a listening socket each would run out of sockets in a
 * build with every mode. */
static void *setup(void)
{
	if (broker_addr.sin_port != 0) {
		return NULL;
	}
	broker_addr.sin_family = AF_INET;
	broker_addr.sin_port = htons(broker_start());
	zsock_inet_pton(AF_INET, "127.0.0.1", &broker_addr.sin_addr);
	return NULL;
}

/* Starts the agent on an empty store, with a full report pending, as on a device's first
 * start. */
static void start_agent(void)
{
	const struct flash_area *area;

	zassert_ok(flash_area_open(DT_FIXED_PARTITION_ID(DT_CHOSEN(iof_partition)), &area));
	zassert_ok(flash_area_erase(area, 0, area->fa_size));
	flash_area_close(area);

	zassert_equal(iof_zephyr_platform(&platform), -ENOTSUP);
	platform.reset_was_crash = no_crash;
	platform.reset_handled = crash_handled;
	platform.uptime_s = uptime_s;
	real_store_write = platform.store_write;
	platform.store_write = store_write;
	fail_store = false;
	fake_uptime = 0;
	hold_check = false;
	zassert_ok(iof_init(&config));
	k_sem_reset(&report_ready);
}

/* Each test starts the agent and connects on a clean session. */
static void before(void *fixture)
{
	ARG_UNUSED(fixture);
	start_agent();
	mqtt_config = (struct iof_mqtt_config){
		.client = &client,
		.check_in_topic = CHECK_IN_TOPIC,
		.flag_set_topic = FLAG_SET_TOPIC,
		.message_id = MESSAGE_ID,
	};
	zassert_ok(iof_mqtt_init(&mqtt_config));
	connect_and_subscribe(FLAG_SET_TOPIC);
}

static void after(void *fixture)
{
	ARG_UNUSED(fixture);
	(void)mqtt_abort(&client);
	broker_close();
}

ZTEST_SUITE(iof_mqtt, NULL, setup, before, after, NULL);

/* Takes the check-in the broker got, which must be a QoS 1 publish to the topic. */
static void receive_check_in(const char *topic, struct broker_packet *packet,
			     struct broker_publish *publish)
{
	broker_receive_publish(packet, publish);
	zassert_str_equal(publish->topic, topic);
	zassert_equal(publish->qos, 1);
	zassert_equal(publish->message_id, MESSAGE_ID);
}

/* Acknowledges a check-in and waits until the client has handled it. */
static void acknowledge(void)
{
	reset_events();
	broker_puback(MESSAGE_ID, 0);
	pump_until(MQTT_EVT_PUBACK);
	zassert_true(taken & BIT(MQTT_EVT_PUBACK));
}

/* Checks in with the pending report, checks that the broker got it, and acknowledges
 * it. */
static void check_in_and_deliver(void)
{
	uint8_t pending[CONFIG_IOF_MQTT_REPORT_SIZE];
	size_t len;
	uint32_t sequence;
	struct broker_packet packet;
	struct broker_publish publish;

	zassert_ok(iof_core_report_take(pending, sizeof(pending), &len, &sequence));
	zassert_ok(iof_mqtt_check_in());
	receive_check_in(CHECK_IN_TOPIC, &packet, &publish);
	zassert_equal(publish.payload_len, len);
	zassert_mem_equal(publish.payload, pending, len);
	acknowledge();
	zassert_equal(iof_core_report_take(pending, sizeof(pending), &len, &sequence),
		      IOF_ERR_NO_REPORT);
}

static void assert_pending(void)
{
	uint8_t buf[CONFIG_IOF_MQTT_REPORT_SIZE];
	size_t len;
	uint32_t sequence;

	zassert_ok(iof_core_report_take(buf, sizeof(buf), &len, &sequence));
}

/* Configuration */

ZTEST(iof_mqtt, test_init_refuses_missing_settings)
{
	struct iof_mqtt_config bad = mqtt_config;

	zassert_equal(iof_mqtt_init(NULL), -EINVAL);
	bad.client = NULL;
	zassert_equal(iof_mqtt_init(&bad), -EINVAL);
	bad = mqtt_config;
	bad.check_in_topic = NULL;
	zassert_equal(iof_mqtt_init(&bad), -EINVAL);
	bad.check_in_topic = "";
	zassert_equal(iof_mqtt_init(&bad), -EINVAL);
	bad = mqtt_config;
	bad.flag_set_topic = NULL;
	zassert_equal(iof_mqtt_init(&bad), -EINVAL);
	bad.flag_set_topic = "";
	zassert_equal(iof_mqtt_init(&bad), -EINVAL);
	bad = mqtt_config;
	bad.message_id = 0;
	zassert_equal(iof_mqtt_init(&bad), -EINVAL);
}

/* The firmware developer's own topic names (IOF-138). */
ZTEST(iof_mqtt, test_topics_are_the_firmware_developers)
{
	static const struct iof_mqtt_config other = {
		.client = &client,
		.check_in_topic = "fleet/7/up",
		.flag_set_topic = "fleet/7/down",
		.message_id = MESSAGE_ID,
	};
	struct broker_packet packet;
	struct broker_publish publish;

	(void)mqtt_abort(&client);
	broker_close();
	zassert_ok(iof_mqtt_init(&other));
	connect_and_subscribe("fleet/7/down");
	zassert_ok(iof_mqtt_check_in());
	receive_check_in("fleet/7/up", &packet, &publish);
	acknowledge();
}

/* Subscription */

ZTEST(iof_mqtt, test_check_in_before_subscription_is_acknowledged_is_refused)
{
	struct broker_subscribe subscribe;

	(void)mqtt_abort(&client);
	broker_close();
	connect(false);
	broker_receive_subscribe(&subscribe);
	zassert_equal(iof_mqtt_check_in(), IOF_ERR_SEND);
	assert_pending();
}

ZTEST(iof_mqtt, test_refused_subscription_refuses_check_ins)
{
	struct broker_subscribe subscribe;

	(void)mqtt_abort(&client);
	broker_close();
	connect(false);
	broker_receive_subscribe(&subscribe);
	reset_events();
	broker_suback(subscribe.message_id, 0x80);
	pump_until(MQTT_EVT_SUBACK);
	zassert_equal(iof_mqtt_check_in(), IOF_ERR_SEND);
}

/* IOF-19: a session the broker kept keeps its subscription, so the transport sends
 * nothing; the sync would see a subscription sent before the ping. */
ZTEST(iof_mqtt, test_kept_session_needs_no_subscription)
{
	struct broker_packet packet;
	struct broker_publish publish;

	(void)mqtt_abort(&client);
	broker_close();
	connect(true);
	sync();
	zassert_ok(iof_mqtt_check_in());
	receive_check_in(CHECK_IN_TOPIC, &packet, &publish);
	acknowledge();
}

/* Connects on a kept session, on which the transport must subscribe again. */
static void kept_session_subscribes_again(void)
{
	disconnect();
	connect(true);
	grant_subscription(FLAG_SET_TOPIC);
	check_in_and_deliver();
}

/* A kept session may never have held the flag set topic, as when it is older than this
 * start of the firmware. */
ZTEST(iof_mqtt, test_kept_session_after_init_subscribes)
{
	zassert_ok(iof_mqtt_init(&mqtt_config));
	kept_session_subscribes_again();
}

ZTEST(iof_mqtt, test_kept_session_after_unacknowledged_subscription_subscribes)
{
	struct broker_subscribe subscribe;

	disconnect();
	connect(false);
	broker_receive_subscribe(&subscribe);
	kept_session_subscribes_again();
}

ZTEST(iof_mqtt, test_kept_session_after_refused_subscription_subscribes)
{
	struct broker_subscribe subscribe;

	disconnect();
	connect(false);
	broker_receive_subscribe(&subscribe);
	reset_events();
	broker_suback(subscribe.message_id, 0x80);
	pump_until(MQTT_EVT_SUBACK);
	kept_session_subscribes_again();
}

ZTEST(iof_mqtt, test_refused_connection_subscribes_nothing)
{
	struct mqtt_evt connack = {.type = MQTT_EVT_CONNACK};

	connack.param.connack.return_code = MQTT_NOT_AUTHORIZED;
	zassert_false(iof_mqtt_event(&client, &connack));
	sync();
	zassert_equal(iof_mqtt_check_in(), IOF_ERR_SEND);
}

/* The SUBACK of the application's own subscription is the application's. */
ZTEST(iof_mqtt, test_other_suback_is_left_to_application)
{
	struct broker_subscribe subscribe;

	disconnect();
	connect(false);
	broker_receive_subscribe(&subscribe);
	reset_events();
	broker_suback(MESSAGE_ID + 1, 1);
	pump_until(MQTT_EVT_SUBACK);
	zassert_false(taken & BIT(MQTT_EVT_SUBACK));
	zassert_equal(iof_mqtt_check_in(), IOF_ERR_SEND);
}

ZTEST(iof_mqtt, test_other_client_is_left_to_application)
{
	static struct mqtt_client other;
	const struct mqtt_evt gone = {.type = MQTT_EVT_DISCONNECT};
	struct mqtt_evt puback = {.type = MQTT_EVT_PUBACK};
	struct broker_packet packet;
	struct broker_publish publish;

	zassert_ok(iof_mqtt_check_in());
	receive_check_in(CHECK_IN_TOPIC, &packet, &publish);
	puback.param.puback.message_id = MESSAGE_ID;
	zassert_false(iof_mqtt_event(&other, &puback));
	zassert_false(iof_mqtt_event(&other, &gone));
	zassert_equal(iof_mqtt_check_in(), IOF_ERR_BUSY);
	acknowledge();
}

ZTEST(iof_mqtt, test_init_again_forgets_subscription_and_waiting_check_in)
{
	struct broker_packet packet;
	struct broker_publish publish;

	zassert_ok(iof_mqtt_check_in());
	receive_check_in(CHECK_IN_TOPIC, &packet, &publish);
	zassert_ok(iof_mqtt_init(&mqtt_config));
	zassert_equal(iof_mqtt_check_in(), IOF_ERR_SEND);
	/* The forgotten check-in's PUBACK delivers nothing. */
	acknowledge();
	assert_pending();
	disconnect();
	connect_and_subscribe(FLAG_SET_TOPIC);
	check_in_and_deliver();
}

/* Check-ins */

/* A full report carries the hardware revision, so this one passes the 256 bytes of
 * CONFIG_IOF_MQTT_REPORT_SIZE. The check-in sends nothing and does not wait for a
 * PUBACK, so the next is not busy; the sync would see a publish. */
ZTEST(iof_mqtt, test_report_larger_than_its_buffer_sends_nothing)
{
	static char revision[300];
	static struct iof_config long_revision;

	memset(revision, 'r', sizeof(revision) - 1);
	long_revision = config;
	long_revision.hardware_revision = revision;
	zassert_ok(iof_init(&long_revision));
	zassert_equal(iof_mqtt_check_in(), IOF_ERR_TOO_SMALL);
	zassert_equal(iof_mqtt_check_in(), IOF_ERR_TOO_SMALL);
	sync();
}

/* The client's 256-byte buffer can't hold this topic, so it refuses the publish. */
ZTEST(iof_mqtt, test_publish_the_client_refuses_keeps_report)
{
	static char long_topic[300];
	static struct iof_mqtt_config long_config;

	memset(long_topic, 'a', sizeof(long_topic) - 1);
	long_config = mqtt_config;
	long_config.check_in_topic = long_topic;
	disconnect();
	zassert_ok(iof_mqtt_init(&long_config));
	connect_and_subscribe(FLAG_SET_TOPIC);
	zassert_equal(iof_mqtt_check_in(), IOF_ERR_SEND);
	zassert_equal(iof_mqtt_check_in(), IOF_ERR_SEND);
	assert_pending();
	sync();
}

ZTEST(iof_mqtt, test_check_in_carries_report_and_puback_delivers_it)
{
	check_in_and_deliver();
}

ZTEST(iof_mqtt, test_check_in_with_nothing_pending_is_empty)
{
	struct broker_packet packet;
	struct broker_publish publish;

	check_in_and_deliver();
	zassert_ok(iof_mqtt_check_in());
	receive_check_in(CHECK_IN_TOPIC, &packet, &publish);
	zassert_equal(publish.payload_len, 0);
	acknowledge();
}

ZTEST(iof_mqtt, test_check_in_waiting_for_puback_is_busy)
{
	struct broker_packet packet;
	struct broker_publish publish;

	zassert_ok(iof_mqtt_check_in());
	receive_check_in(CHECK_IN_TOPIC, &packet, &publish);
	zassert_equal(iof_mqtt_check_in(), IOF_ERR_BUSY);
	acknowledge();
	zassert_ok(iof_mqtt_check_in());
	receive_check_in(CHECK_IN_TOPIC, &packet, &publish);
	acknowledge();
}

/* The PUBACK of the application's own publish is the application's. */
ZTEST(iof_mqtt, test_other_puback_is_left_to_application)
{
	struct broker_packet packet;
	struct broker_publish publish;

	zassert_ok(iof_mqtt_check_in());
	receive_check_in(CHECK_IN_TOPIC, &packet, &publish);
	reset_events();
	broker_puback(MESSAGE_ID + 1, 0);
	pump_until(MQTT_EVT_PUBACK);
	zassert_false(taken & BIT(MQTT_EVT_PUBACK));
	zassert_equal(iof_mqtt_check_in(), IOF_ERR_BUSY);
	acknowledge();
}

#if defined(CONFIG_MQTT_VERSION_5_0)
/* A reason code of 0x80 or more refuses the check-in, so the report stays pending. */
ZTEST(iof_mqtt, test_refused_puback_leaves_report_pending)
{
	struct broker_packet packet;
	struct broker_publish publish;

	zassert_ok(iof_mqtt_check_in());
	receive_check_in(CHECK_IN_TOPIC, &packet, &publish);
	reset_events();
	broker_puback(MESSAGE_ID, 0x87); /* Not authorized */
	pump_until(MQTT_EVT_PUBACK);
	zassert_true(taken & BIT(MQTT_EVT_PUBACK));
	assert_pending();
	check_in_and_deliver();
}
#endif

/* The library resends nothing after a reconnection, so a lost connection ends the wait
 * for the PUBACK: the report stays pending and goes again. */
ZTEST(iof_mqtt, test_lost_connection_ends_wait_for_puback)
{
	struct broker_packet packet;
	struct broker_publish publish;

	zassert_ok(iof_mqtt_check_in());
	receive_check_in(CHECK_IN_TOPIC, &packet, &publish);
	reset_events();
	(void)mqtt_abort(&client);
	zassert_true(seen & BIT(MQTT_EVT_DISCONNECT));
	zassert_equal(iof_mqtt_check_in(), IOF_ERR_SEND);
	broker_close();
	connect(true);
	check_in_and_deliver();
}

/* A CONNACK alone, with no DISCONNECT before it, ends the wait too. */
ZTEST(iof_mqtt, test_connack_ends_wait_for_puback)
{
	struct broker_packet packet;
	struct broker_publish publish;
	struct mqtt_evt connack = {.type = MQTT_EVT_CONNACK};

	zassert_ok(iof_mqtt_check_in());
	receive_check_in(CHECK_IN_TOPIC, &packet, &publish);
	connack.param.connack.session_present_flag = 1;
	zassert_false(iof_mqtt_event(&client, &connack));
	broker_puback(MESSAGE_ID, 0);
	sync();
	assert_pending();
	check_in_and_deliver();
}

/* Server contact */

/* Puts every flag on trial and reads one, so that lost contact reverts it. */
static void read_flag_on_trial(void)
{
	zassert_ok(iof_core_receive(ok_large, sizeof(ok_large)));
	zassert_true(iof_flag_is_on(IOF_FLAG_F00));
	fake_uptime = CONFIG_IOF_CONTACT_LIMIT_S - 1;
	iof_core_tick();
}

ZTEST(iof_mqtt, test_puback_of_check_in_is_contact)
{
	struct broker_packet packet;
	struct broker_publish publish;

	read_flag_on_trial();
	zassert_ok(iof_mqtt_check_in());
	receive_check_in(CHECK_IN_TOPIC, &packet, &publish);
	acknowledge();
	fake_uptime = CONFIG_IOF_CONTACT_LIMIT_S + 1;
	iof_core_tick();
	zassert_true(iof_flag_is_on(IOF_FLAG_F00));
}

/* A check-in sent is not one acknowledged, and a connection is not a check-in. */
ZTEST(iof_mqtt, test_check_in_unacknowledged_is_not_contact)
{
	struct broker_packet packet;
	struct broker_publish publish;

	read_flag_on_trial();
	zassert_ok(iof_mqtt_check_in());
	receive_check_in(CHECK_IN_TOPIC, &packet, &publish);
	fake_uptime = CONFIG_IOF_CONTACT_LIMIT_S + 1;
	iof_core_tick();
	zassert_false(iof_flag_is_on(IOF_FLAG_F00));
}

/* Flag sets */

ZTEST(iof_mqtt, test_flag_set_is_acknowledged_and_held)
{
	reset_events();
	broker_publish(FLAG_SET_TOPIC, 7, ok_large, sizeof(ok_large));
	pump_until(MQTT_EVT_PUBLISH);
	zassert_true(taken & BIT(MQTT_EVT_PUBLISH));
	zassert_equal(broker_receive_puback(), 7);
	zassert_ok(k_sem_take(&report_ready, WAIT));
	zassert_true(iof_flag_is_on(IOF_FLAG_F00));
	zassert_true(iof_flag_is_on(IOF_FLAG_F29));
}

/* The receive buffer is 512 bytes. The set is read whole and acknowledged, so the
 * client reads the next packet from where it starts. */
static const uint8_t too_large[513];

ZTEST(iof_mqtt, test_flag_set_larger_than_receive_buffer_is_dropped)
{
	reset_events();
	broker_publish(FLAG_SET_TOPIC, 7, too_large, sizeof(too_large));
	pump_until(MQTT_EVT_PUBLISH);
	zassert_equal(broker_receive_puback(), 7);
	sync();
	zassert_false(iof_flag_is_on(IOF_FLAG_F00));
}

static void marker(struct k_work *work)
{
	ARG_UNUSED(work);
}

/* Returns once the system work queue has run everything submitted to it before. */
static void drain_work_queue(void)
{
	static K_WORK_DEFINE(work, marker);
	struct k_work_sync done;

	zassert_true(k_work_submit(&work) >= 0);
	(void)k_work_flush(&work, &done);
}

/* The second set fits the buffer, which the core is still reading: it must not be
 * written there, nor checked. A check of it would refuse it and ready a second report. */
ZTEST(iof_mqtt, test_flag_set_while_core_checks_last_is_dropped)
{
	static const uint8_t junk[100];

	hold_check = true;
	reset_events();
	broker_publish(FLAG_SET_TOPIC, 7, ok_large, sizeof(ok_large));
	pump_until(MQTT_EVT_PUBLISH);
	zassert_equal(broker_receive_puback(), 7);
	reset_events();
	broker_publish(FLAG_SET_TOPIC, 8, junk, sizeof(junk));
	pump_until(MQTT_EVT_PUBLISH);
	zassert_true(taken & BIT(MQTT_EVT_PUBLISH));
	zassert_equal(broker_receive_puback(), 8);
	k_sem_give(&release_check);
	drain_work_queue();
	zassert_equal(k_sem_count_get(&report_ready), 1);
	zassert_true(iof_flag_is_on(IOF_FLAG_F00));
}

/* A connection lost partway through a set frees the buffer for the next one. */
ZTEST(iof_mqtt, test_flag_set_cut_short_leaves_next_to_be_taken)
{
	struct zsock_pollfd fd = {.events = ZSOCK_POLLIN};

	reset_events();
	broker_publish_cut(FLAG_SET_TOPIC, 7, ok_large, sizeof(ok_large), 10);
	fd.fd = client.transport.tcp.sock;
	zassert_equal(zsock_poll(&fd, 1, WAIT_MS), 1, "the broker sent nothing");
	(void)mqtt_input(&client);
	zassert_true(seen & BIT(MQTT_EVT_PUBLISH));
	(void)mqtt_abort(&client);
	connect(true);
	reset_events();
	broker_publish(FLAG_SET_TOPIC, 8, ok_large, sizeof(ok_large));
	pump_until(MQTT_EVT_PUBLISH);
	zassert_equal(broker_receive_puback(), 8);
	zassert_ok(k_sem_take(&report_ready, WAIT));
	zassert_true(iof_flag_is_on(IOF_FLAG_F00));
}

/* QoS 0 takes no acknowledgement; the sync would see one sent before the ping. */
ZTEST(iof_mqtt, test_flag_set_at_qos_0_is_taken_with_no_puback)
{
	reset_events();
	broker_publish_qos0(FLAG_SET_TOPIC, ok_large, sizeof(ok_large));
	pump_until(MQTT_EVT_PUBLISH);
	sync();
	zassert_ok(k_sem_take(&report_ready, WAIT));
	zassert_true(iof_flag_is_on(IOF_FLAG_F00));
}

/* A message on another topic is the application's, payload and all. */
ZTEST(iof_mqtt, test_other_topic_is_left_to_application)
{
	static const uint8_t message[] = "hello";

	reset_events();
	app_payload_len = 0;
	broker_publish("iof/dev-1/flag-setx", 9, message, sizeof(message));
	pump_until(MQTT_EVT_PUBLISH);
	zassert_false(taken & BIT(MQTT_EVT_PUBLISH));
	zassert_equal(app_payload_len, sizeof(message));
	zassert_mem_equal(app_payload, message, sizeof(message));
	zassert_equal(broker_receive_puback(), 9);
}

#if !defined(CONFIG_IOF_MQTT_SHADOW)
/* A build without shadow mode refuses a shadow rather than use the plain topics. */
ZTEST(iof_mqtt, test_init_refuses_a_shadow_without_shadow_mode)
{
	static const struct iof_mqtt_shadow shadow = {
		.key = "iof",
		.accepted_topic = "a",
		.rejected_topic = "r",
	};
	struct iof_mqtt_config with_shadow = mqtt_config;

	with_shadow.shadow = &shadow;
	zassert_equal(iof_mqtt_init(&with_shadow), -ENOTSUP);
}
#endif

#if !defined(CONFIG_IOF_MQTT_TWIN)
/* A build without twin mode refuses a twin rather than use the plain topics. */
ZTEST(iof_mqtt, test_init_refuses_a_twin_without_twin_mode)
{
	static const struct iof_mqtt_twin twin = {.key = "iof"};
	struct iof_mqtt_config with_twin = mqtt_config;

	with_twin.check_in_topic = NULL;
	with_twin.flag_set_topic = NULL;
	with_twin.twin = &twin;
	zassert_equal(iof_mqtt_init(&with_twin), -ENOTSUP);
}
#endif

/* The two modes carry the messages differently, so a configuration has one. */
ZTEST(iof_mqtt, test_init_refuses_both_a_shadow_and_a_twin)
{
	static const struct iof_mqtt_shadow shadow = {
		.key = "iof",
		.accepted_topic = "a",
		.rejected_topic = "r",
	};
	static const struct iof_mqtt_twin twin = {.key = "iof"};
	struct iof_mqtt_config both = mqtt_config;

	both.shadow = &shadow;
	both.twin = &twin;
	zassert_equal(iof_mqtt_init(&both), -EINVAL);
}

#if defined(CONFIG_IOF_MQTT_SHADOW) || defined(CONFIG_IOF_MQTT_TWIN)
#include <stdio.h>

#include <zephyr/sys/base64.h>

/* What the shadow and twin suites share. */

/* The pending report, as a copy. */
static size_t take_pending(uint8_t *buf, uint32_t *sequence)
{
	size_t len;

	zassert_ok(iof_core_report_take(buf, CONFIG_IOF_MQTT_REPORT_SIZE, &len, sequence));
	return len;
}

static bool report_is_pending(void)
{
	uint8_t buf[CONFIG_IOF_MQTT_REPORT_SIZE];
	size_t len;
	uint32_t sequence;

	return iof_core_report_take(buf, sizeof(buf), &len, &sequence) != IOF_ERR_NO_REPORT;
}

/* Publishes a document to the device and waits until the transport has taken it and
 * acknowledged it. */
static void send_document(const char *topic, uint16_t message_id, const char *document)
{
	reset_events();
	broker_publish(topic, message_id, (const uint8_t *)document, strlen(document));
	pump_until(MQTT_EVT_PUBLISH);
	zassert_true(taken & BIT(MQTT_EVT_PUBLISH));
	zassert_equal(broker_receive_puback(), message_id);
}

#endif

#if defined(CONFIG_IOF_MQTT_SHADOW)
/* Shadow mode, on a named shadow (design/aws-shadow.md). */

#define SHADOW IOF_MQTT_AWS_NAMED_SHADOW("dev-1", "iof")
#define UPDATE_TOPIC SHADOW "update"
#define DELTA_TOPIC SHADOW "update/delta"
#define ACCEPTED_TOPIC SHADOW "update/accepted"
#define REJECTED_TOPIC SHADOW "update/rejected"

static const struct iof_mqtt_shadow shadow = {
	.key = "iof",
	.accepted_topic = ACCEPTED_TOPIC,
	.rejected_topic = REJECTED_TOPIC,
};

/* Takes the transport's SUBSCRIBE of the shadow's three topics and answers it, the last
 * with `last_code`. */
static void answer_shadow_subscription(uint8_t last_code)
{
	struct broker_subscription subscription;
	const uint8_t codes[] = {1, 1, last_code};

	broker_receive_subscription(&subscription);
	zassert_equal(subscription.message_id, MESSAGE_ID);
	zassert_equal(subscription.count, 3);
	zassert_str_equal(subscription.topics[0], DELTA_TOPIC);
	zassert_str_equal(subscription.topics[1], ACCEPTED_TOPIC);
	zassert_str_equal(subscription.topics[2], REJECTED_TOPIC);
	for (size_t i = 0; i < 3; i++) {
		zassert_equal(subscription.qos[i], 1);
	}
	reset_events();
	broker_suback_codes(subscription.message_id, codes, sizeof(codes));
	pump_until(MQTT_EVT_SUBACK);
	zassert_true(taken & BIT(MQTT_EVT_SUBACK));
}

static void shadow_before(void *fixture)
{
	ARG_UNUSED(fixture);
	start_agent();
	mqtt_config = (struct iof_mqtt_config){
		.client = &client,
		.check_in_topic = UPDATE_TOPIC,
		.flag_set_topic = DELTA_TOPIC,
		.message_id = MESSAGE_ID,
		.shadow = &shadow,
	};
	zassert_ok(iof_mqtt_init(&mqtt_config));
	connect(false);
	answer_shadow_subscription(1);
}

ZTEST_SUITE(iof_mqtt_shadow, NULL, setup, shadow_before, after, NULL);

/* Takes the check-in the broker got, checks that it is exactly the reported document of
 * `report` with a token, and gives the token. */
static void receive_shadow_check_in(const uint8_t *report, size_t len, char *token, size_t cap)
{
	struct broker_packet packet;
	struct broker_publish publish;
	static char document[1100];
	static char expected[1100];
	static char encoded[700];
	size_t encoded_len;
	static const char marker[] = "\"clientToken\":\"";

	receive_check_in(UPDATE_TOPIC, &packet, &publish);
	zassert_true(publish.payload_len < sizeof(document));
	memcpy(document, publish.payload, publish.payload_len);
	document[publish.payload_len] = '\0';
	const char *start = strstr(document, marker);

	zassert_not_null(start, "no token in %s", document);
	start += strlen(marker);
	const char *end = strchr(start, '"');

	zassert_not_null(end);
	zassert_true((size_t)(end - start) < cap);
	memcpy(token, start, end - start);
	token[end - start] = '\0';
	/* Zephyr's base64_encode writes nothing for no bytes. */
	encoded[0] = '\0';
	zassert_ok(base64_encode(encoded, sizeof(encoded), &encoded_len, report, len));
	snprintf(expected, sizeof(expected),
		 "{\"state\":{\"reported\":{\"iof\":\"%s\"}},\"clientToken\":\"%s\"}", encoded,
		 token);
	zassert_str_equal(document, expected);
}

/* The shadow's answer to an update with `token`, with the service's additions around it. */
static void answer(const char *topic, const char *token)
{
	static char document[256];

	if (strcmp(topic, ACCEPTED_TOPIC) == 0) {
		snprintf(document, sizeof(document),
			 "{\"state\": {\"reported\": {\"iof\": \"\"}}, \"metadata\": {\"reported\": "
			 "{\"iof\": {\"timestamp\": 1766000000}}}, \"version\": 7, \"timestamp\": "
			 "1766000000, \"clientToken\": \"%s\"}",
			 token);
	} else {
		snprintf(document, sizeof(document),
			 "{\"code\":409,\"message\":\"Version conflict\",\"clientToken\":\"%s\"}",
			 token);
	}
	send_document(topic, 40, document);
}

/* Checks in, takes the check-in at the broker and acknowledges it, giving its token. */
static void shadow_check_in(char *token)
{
	uint8_t pending[CONFIG_IOF_MQTT_REPORT_SIZE];
	uint32_t sequence;
	size_t len = report_is_pending() ? take_pending(pending, &sequence) : 0;

	zassert_ok(iof_mqtt_check_in());
	receive_shadow_check_in(pending, len, token, 16);
	acknowledge();
}

/* The delta of a set, as the service sends it: the base64 set under state.<key>. */
static void send_delta(uint16_t message_id, const uint8_t *set, size_t len)
{
	static char encoded[700];
	static char document[900];
	size_t encoded_len;

	zassert_ok(base64_encode(encoded, sizeof(encoded), &encoded_len, set, len));
	snprintf(document, sizeof(document),
		 "{\"version\":3,\"timestamp\":1766000000,\"state\":{\"led\":\"on\",\"iof\":\"%s\"},"
		 "\"metadata\":{\"iof\":{\"timestamp\":1766000000}}}",
		 encoded);
	send_document(DELTA_TOPIC, message_id, document);
}

/* Configuration */

ZTEST(iof_mqtt_shadow, test_init_refuses_missing_shadow_settings)
{
	struct iof_mqtt_shadow bad;
	struct iof_mqtt_config with_bad = mqtt_config;

	with_bad.shadow = &bad;
	const char *const keys[] = {NULL, "", "a\"b", "a\\b", "a\nb"};

	for (size_t i = 0; i < ARRAY_SIZE(keys); i++) {
		bad = shadow;
		bad.key = keys[i];
		zassert_equal(iof_mqtt_init(&with_bad), -EINVAL, "key %zu", i);
	}
	bad = shadow;
	bad.accepted_topic = NULL;
	zassert_equal(iof_mqtt_init(&with_bad), -EINVAL);
	bad.accepted_topic = "";
	zassert_equal(iof_mqtt_init(&with_bad), -EINVAL);
	bad = shadow;
	bad.rejected_topic = NULL;
	zassert_equal(iof_mqtt_init(&with_bad), -EINVAL);
	bad.rejected_topic = "";
	zassert_equal(iof_mqtt_init(&with_bad), -EINVAL);
}

/* Subscription */

ZTEST(iof_mqtt_shadow, test_check_in_waits_for_every_topic_to_be_granted)
{
	(void)mqtt_abort(&client);
	broker_close();
	connect(false);
	answer_shadow_subscription(0x80);
	zassert_equal(iof_mqtt_check_in(), IOF_ERR_SEND);
	disconnect();
	connect(false);
	answer_shadow_subscription(1);
	zassert_ok(iof_mqtt_check_in());
}

/* Check-ins and their delivery */

ZTEST(iof_mqtt_shadow, test_check_in_is_the_reported_document)
{
	char token[16];

	shadow_check_in(token);
	zassert_equal(strncmp(token, "iof-", 4), 0, "token %s", token);
}

/* The broker took the update; the shadow service may still reject it. */
ZTEST(iof_mqtt_shadow, test_puback_alone_delivers_nothing)
{
	char token[16];

	read_flag_on_trial();
	shadow_check_in(token);
	zassert_true(report_is_pending());
	fake_uptime = CONFIG_IOF_CONTACT_LIMIT_S + 1;
	iof_core_tick();
	zassert_false(iof_flag_is_on(IOF_FLAG_F00));
}

ZTEST(iof_mqtt_shadow, test_accepted_document_with_the_token_delivers_and_is_contact)
{
	char token[16];

	read_flag_on_trial();
	shadow_check_in(token);
	answer(ACCEPTED_TOPIC, token);
	zassert_false(report_is_pending());
	fake_uptime = CONFIG_IOF_CONTACT_LIMIT_S + 1;
	iof_core_tick();
	zassert_true(iof_flag_is_on(IOF_FLAG_F00));
}

/* Another device's, or an earlier check-in's, as when the firmware checked in again. */
ZTEST(iof_mqtt_shadow, test_accepted_document_with_another_token_delivers_nothing)
{
	char first[16];
	char second[16];

	shadow_check_in(first);
	answer(ACCEPTED_TOPIC, "iof-connector");
	zassert_true(report_is_pending());
	shadow_check_in(second);
	zassert_true(strcmp(first, second) != 0);
	answer(ACCEPTED_TOPIC, first);
	zassert_true(report_is_pending());
	answer(ACCEPTED_TOPIC, second);
	zassert_false(report_is_pending());
}

ZTEST(iof_mqtt_shadow, test_rejected_document_leaves_the_report_pending)
{
	char token[16];

	shadow_check_in(token);
	answer(REJECTED_TOPIC, token);
	zassert_true(report_is_pending());
	/* The wait is over, so the accepted document of that token no longer delivers. */
	answer(ACCEPTED_TOPIC, token);
	zassert_true(report_is_pending());
	shadow_check_in(token);
	answer(ACCEPTED_TOPIC, token);
	zassert_false(report_is_pending());
}

/* The service may answer an update sent before a reconnection. */
ZTEST(iof_mqtt_shadow, test_reconnection_keeps_the_wait_for_the_answer)
{
	char token[16];

	shadow_check_in(token);
	disconnect();
	/* The session kept the subscription the transport saw granted, so it sends none. */
	connect(true);
	answer(ACCEPTED_TOPIC, token);
	zassert_false(report_is_pending());
}

ZTEST(iof_mqtt_shadow, test_check_in_with_nothing_pending_is_an_empty_string)
{
	char token[16];

	shadow_check_in(token);
	answer(ACCEPTED_TOPIC, token);
	shadow_check_in(token);
	answer(ACCEPTED_TOPIC, token);
}

/* A key of 760 characters makes the document larger than the 768 bytes of
 * CONFIG_IOF_MQTT_SHADOW_DOCUMENT_SIZE. Nothing is sent, so the next is not busy. */
ZTEST(iof_mqtt_shadow, test_report_whose_document_does_not_fit_sends_nothing)
{
	static char long_key[761];
	static struct iof_mqtt_shadow long_shadow;
	static struct iof_mqtt_config long_config;

	memset(long_key, 'k', sizeof(long_key) - 1);
	long_shadow = shadow;
	long_shadow.key = long_key;
	long_config = mqtt_config;
	long_config.shadow = &long_shadow;
	disconnect();
	zassert_ok(iof_mqtt_init(&long_config));
	connect(false);
	answer_shadow_subscription(1);
	zassert_equal(iof_mqtt_check_in(), IOF_ERR_TOO_SMALL);
	zassert_equal(iof_mqtt_check_in(), IOF_ERR_TOO_SMALL);
	assert_pending();
	sync();
}

#if defined(CONFIG_MQTT_VERSION_5_0)
ZTEST(iof_mqtt_shadow, test_refused_puback_ends_the_wait)
{
	uint8_t pending[CONFIG_IOF_MQTT_REPORT_SIZE];
	uint32_t sequence;
	size_t len = take_pending(pending, &sequence);
	char token[16];

	zassert_ok(iof_mqtt_check_in());
	receive_shadow_check_in(pending, len, token, sizeof(token));
	reset_events();
	broker_puback(MESSAGE_ID, 0x87); /* Not authorized */
	pump_until(MQTT_EVT_PUBACK);
	/* The update never reached the service, so its token is no longer awaited. */
	answer(ACCEPTED_TOPIC, token);
	zassert_true(report_is_pending());
	shadow_check_in(token);
	answer(ACCEPTED_TOPIC, token);
	zassert_false(report_is_pending());
}
#endif

/* Flag sets */

ZTEST(iof_mqtt_shadow, test_delta_carries_the_flag_set)
{
	send_delta(7, ok_large, sizeof(ok_large));
	zassert_ok(k_sem_take(&report_ready, WAIT));
	zassert_true(iof_flag_is_on(IOF_FLAG_F00));
	zassert_true(iof_flag_is_on(IOF_FLAG_F29));
}

/* A JSON encoder may write "/" as "\/". Six bytes of 0xff are "////////" in base64: the
 * core refuses them, which readies a report, and the same bytes unescaped are then the set
 * it last took, which is dropped. */
ZTEST(iof_mqtt_shadow, test_delta_with_escaped_slashes_is_read)
{
	static const uint8_t ones[6] = {0xff, 0xff, 0xff, 0xff, 0xff, 0xff};

	send_document(DELTA_TOPIC, 7, "{\"state\":{\"iof\":\"\\/\\/\\/\\/\\/\\/\\/\\/\"}}");
	zassert_ok(k_sem_take(&report_ready, WAIT));
	drain_work_queue();
	send_delta(8, ones, sizeof(ones));
	drain_work_queue();
	zassert_equal(k_sem_count_get(&report_ready), 0);
}

/* The service may publish the same delta after each report: the core takes it once, so
 * the device does not report it again and again. */
ZTEST(iof_mqtt_shadow, test_delta_with_the_set_last_taken_is_dropped)
{
	send_delta(7, ok_large, sizeof(ok_large));
	zassert_ok(k_sem_take(&report_ready, WAIT));
	drain_work_queue();
	send_delta(8, ok_large, sizeof(ok_large));
	drain_work_queue();
	zassert_equal(k_sem_count_get(&report_ready), 0);
}

/* A delta of the shadow's other state, a refusal, one that is not JSON and one whose value
 * is not base64 are each acknowledged, and none reaches the core: a check of any would ready
 * a report. */
ZTEST(iof_mqtt_shadow, test_delta_without_a_set_is_dropped)
{
	const char *const documents[] = {
		"{\"state\":{\"led\":\"on\"},\"version\":2}",
		"{\"state\":{\"iof\":\"\"}}",
		"{\"state\":{\"iof\":\"AQ\"}}",
		"{\"state\":{\"iof\":7}}",
		"{\"state\":{\"iof\":\"AQID",
		"[1,2]",
		"not json",
	};

	for (size_t i = 0; i < ARRAY_SIZE(documents); i++) {
		send_document(DELTA_TOPIC, 10 + i, documents[i]);
	}
	drain_work_queue();
	zassert_equal(k_sem_count_get(&report_ready), 0);
	zassert_false(iof_flag_is_on(IOF_FLAG_F00));
}

/* The document buffer is 768 bytes. The delta is read whole and acknowledged, so the client
 * reads the next packet from where it starts. */
ZTEST(iof_mqtt_shadow, test_document_larger_than_its_buffer_is_dropped)
{
	static char document[800];

	memset(document, ' ', sizeof(document) - 1);
	memcpy(document, "{\"state\":{\"iof\":\"AQID\"}}", 24);
	reset_events();
	broker_publish(DELTA_TOPIC, 7, (const uint8_t *)document, strlen(document));
	pump_until(MQTT_EVT_PUBLISH);
	zassert_equal(broker_receive_puback(), 7);
	sync();
	drain_work_queue();
	zassert_equal(k_sem_count_get(&report_ready), 0);
	send_delta(8, ok_large, sizeof(ok_large));
	zassert_ok(k_sem_take(&report_ready, WAIT));
}

/* 513 bytes are 684 in base64: the delta fits the 768 bytes of the document buffer, and
 * the set does not fit the 512 of the receive buffer. */
ZTEST(iof_mqtt_shadow, test_delta_whose_set_is_larger_than_receive_buffer_is_dropped)
{
	static char encoded[700];
	static char document[768];
	size_t encoded_len;

	zassert_ok(base64_encode(encoded, sizeof(encoded), &encoded_len, too_large,
				 sizeof(too_large)));
	zassert_equal(encoded_len, 684);
	snprintf(document, sizeof(document), "{\"state\":{\"iof\":\"%s\"}}", encoded);
	zassert_equal(strlen(document), 704);
	send_document(DELTA_TOPIC, 7, document);
	drain_work_queue();
	zassert_equal(k_sem_count_get(&report_ready), 0);
	send_delta(8, ok_large, sizeof(ok_large));
	zassert_ok(k_sem_take(&report_ready, WAIT));
	zassert_true(iof_flag_is_on(IOF_FLAG_F00));
}

/* The second delta must not reach the set buffer the core still reads, nor be checked: a
 * check of it would refuse it and ready a second report. */
ZTEST(iof_mqtt_shadow, test_delta_while_core_checks_last_is_dropped)
{
	static const uint8_t junk[100];

	hold_check = true;
	send_delta(7, ok_large, sizeof(ok_large));
	send_delta(8, junk, sizeof(junk));
	k_sem_give(&release_check);
	drain_work_queue();
	zassert_equal(k_sem_count_get(&report_ready), 1);
	zassert_true(iof_flag_is_on(IOF_FLAG_F00));
}

/* The scan follows 16 levels: the document's object, and 15 arrays in a member before the
 * set. One more and the document is dropped. */
ZTEST(iof_mqtt_shadow, test_delta_nested_deeper_than_the_scan_follows_is_dropped)
{
	static char encoded[700];
	static char document[768];
	size_t encoded_len;

	zassert_ok(base64_encode(encoded, sizeof(encoded), &encoded_len, ok_large,
				 sizeof(ok_large)));
	snprintf(document, sizeof(document),
		 "{\"x\":[[[[[[[[[[[[[[[[1]]]]]]]]]]]]]]]],\"state\":{\"iof\":\"%s\"}}", encoded);
	send_document(DELTA_TOPIC, 7, document);
	drain_work_queue();
	zassert_equal(k_sem_count_get(&report_ready), 0);
	snprintf(document, sizeof(document),
		 "{\"x\":[[[[[[[[[[[[[[[1]]]]]]]]]]]]]]],\"state\":{\"iof\":\"%s\"}}", encoded);
	send_document(DELTA_TOPIC, 8, document);
	zassert_ok(k_sem_take(&report_ready, WAIT));
	zassert_true(iof_flag_is_on(IOF_FLAG_F00));
}

/* A set the core could not store is not the set it took: the same delta again is checked
 * again, and taken once the store works. */
ZTEST(iof_mqtt_shadow, test_delta_the_core_could_not_store_is_taken_again)
{
	fail_store = true;
	send_delta(7, ok_large, sizeof(ok_large));
	drain_work_queue();
	zassert_false(iof_flag_is_on(IOF_FLAG_F00));
	fail_store = false;
	send_delta(8, ok_large, sizeof(ok_large));
	drain_work_queue();
	zassert_true(iof_flag_is_on(IOF_FLAG_F00));
}

/* A message on a topic of none of the shadow's is the application's. */
ZTEST(iof_mqtt_shadow, test_other_topic_is_left_to_application)
{
	static const uint8_t message[] = "{}";

	reset_events();
	app_payload_len = 0;
	broker_publish(SHADOW "get/accepted", 9, message, sizeof(message));
	pump_until(MQTT_EVT_PUBLISH);
	zassert_false(taken & BIT(MQTT_EVT_PUBLISH));
	zassert_equal(app_payload_len, sizeof(message));
	zassert_equal(broker_receive_puback(), 9);
}
#endif

#if defined(CONFIG_IOF_MQTT_TWIN)
/* Twin mode, on IoT Hub's own topics (design/azure-twin.md). */

#define DESIRED_TOPIC "$iothub/twin/PATCH/properties/desired/?$version=7"
#define REPORTED_PREFIX "$iothub/twin/PATCH/properties/reported/?$rid="
#define GET_PREFIX "$iothub/twin/GET/?$rid="
#define TWIN_SIZE CONFIG_IOF_MQTT_TWIN_DOCUMENT_SIZE

static const struct iof_mqtt_twin twin = {.key = "iof"};
/* The $rid of the GET of the twin at the last connection. */
static char get_rid[16];

/* `len` bytes in base64, in a buffer of the test's. */
static const char *encode(const uint8_t *bytes, size_t len)
{
	static char encoded[700];
	size_t encoded_len;

	/* Zephyr's base64_encode writes nothing for no bytes. */
	encoded[0] = '\0';
	zassert_ok(base64_encode(encoded, sizeof(encoded), &encoded_len, bytes, len));
	return encoded;
}

/* Takes the transport's GET of the full twin, an empty QoS 0 publish, and keeps its $rid. */
static void receive_get(void)
{
	struct broker_packet packet;
	struct broker_publish publish;

	broker_receive_publish(&packet, &publish);
	zassert_equal(strncmp(publish.topic, GET_PREFIX, strlen(GET_PREFIX)), 0, "topic %s",
		      publish.topic);
	zassert_equal(publish.qos, 0);
	zassert_equal(publish.payload_len, 0);
	zassert_true(strlen(publish.topic + strlen(GET_PREFIX)) < sizeof(get_rid));
	strcpy(get_rid, publish.topic + strlen(GET_PREFIX));
}

/* Takes the transport's SUBSCRIBE of IoT Hub's two twin filters and answers it, the last
 * with `last_code`. */
static void answer_twin_subscription(uint8_t last_code)
{
	struct broker_subscription subscription;
	const uint8_t codes[] = {1, last_code};

	broker_receive_subscription(&subscription);
	zassert_equal(subscription.message_id, MESSAGE_ID);
	zassert_equal(subscription.count, 2);
	zassert_str_equal(subscription.topics[0], "$iothub/twin/PATCH/properties/desired/#");
	zassert_str_equal(subscription.topics[1], "$iothub/twin/res/#");
	for (size_t i = 0; i < 2; i++) {
		zassert_equal(subscription.qos[i], 1);
	}
	reset_events();
	broker_suback_codes(subscription.message_id, codes, sizeof(codes));
	pump_until(MQTT_EVT_SUBACK);
	zassert_true(taken & BIT(MQTT_EVT_SUBACK));
}

static void twin_before(void *fixture)
{
	ARG_UNUSED(fixture);
	start_agent();
	mqtt_config = (struct iof_mqtt_config){
		.client = &client,
		.message_id = MESSAGE_ID,
		.twin = &twin,
	};
	zassert_ok(iof_mqtt_init(&mqtt_config));
	connect(false);
	answer_twin_subscription(1);
	receive_get();
}

ZTEST_SUITE(iof_mqtt_twin, NULL, setup, twin_before, after, NULL);

/* Takes the check-in the broker got, checks that it is exactly the reported patch of
 * `report`, {"iof":{"report":"<base64>","token":"<rid>"}}, and gives its $rid. */
static void receive_twin_check_in(const uint8_t *report, size_t len, char *rid, size_t cap)
{
	struct broker_packet packet;
	struct broker_publish publish;
	static char expected[800];

	broker_receive_publish(&packet, &publish);
	zassert_equal(strncmp(publish.topic, REPORTED_PREFIX, strlen(REPORTED_PREFIX)), 0,
		      "topic %s", publish.topic);
	zassert_equal(publish.qos, 1);
	zassert_equal(publish.message_id, MESSAGE_ID);
	zassert_true(strlen(publish.topic + strlen(REPORTED_PREFIX)) < cap);
	strcpy(rid, publish.topic + strlen(REPORTED_PREFIX));
	snprintf(expected, sizeof(expected), "{\"iof\":{\"report\":\"%s\",\"token\":\"%s\"}}",
		 encode(report, len), rid);
	zassert_equal(publish.payload_len, strlen(expected));
	zassert_mem_equal(publish.payload, expected, publish.payload_len);
}

/* Checks in, takes the check-in at the broker and acknowledges it, giving its $rid. */
static void twin_check_in(char *rid)
{
	uint8_t pending[CONFIG_IOF_MQTT_REPORT_SIZE];
	uint32_t sequence;
	size_t len = report_is_pending() ? take_pending(pending, &sequence) : 0;

	zassert_ok(iof_mqtt_check_in());
	receive_twin_check_in(pending, len, rid, 16);
	acknowledge();
}

/* IoT Hub's answer of `status` to the request `rid`, with `body`. */
static void twin_answer(int status, const char *rid, const char *body)
{
	static char topic[64];

	snprintf(topic, sizeof(topic), "$iothub/twin/res/%d/?$rid=%s&$version=4", status, rid);
	send_document(topic, 40, body);
}

/* A desired patch of a set, as IoT Hub sends it: the base64 set under the key, with the
 * application's own property and the version. */
static void send_patch(uint16_t message_id, const uint8_t *set, size_t len)
{
	static char document[900];

	snprintf(document, sizeof(document), "{\"led\":\"on\",\"iof\":\"%s\",\"$version\":7}",
		 encode(set, len));
	send_document(DESIRED_TOPIC, message_id, document);
}

/* The full twin with a set at desired.<key>, as IoT Hub answers a GET. */
static void send_twin(const char *rid, int status, const uint8_t *set, size_t len)
{
	static char document[900];

	snprintf(document, sizeof(document),
		 "{\"desired\":{\"iof\":\"%s\",\"$version\":7},\"reported\":{\"iof\":\"\","
		 "\"$version\":3}}",
		 encode(set, len));
	twin_answer(status, rid, document);
}

/* Configuration */

ZTEST(iof_mqtt_twin, test_init_refuses_missing_or_unusable_twin_settings)
{
	struct iof_mqtt_twin bad;
	struct iof_mqtt_config with_bad = mqtt_config;

	with_bad.twin = &bad;
	const char *const keys[] = {NULL, "", "a\"b", "a\\b", "a\nb", "a.b", "a$b", "a b"};

	for (size_t i = 0; i < ARRAY_SIZE(keys); i++) {
		bad.key = keys[i];
		zassert_equal(iof_mqtt_init(&with_bad), -EINVAL, "key %zu", i);
	}
	/* IoT Hub names the topics, so one given would go unused. */
	bad = twin;
	with_bad.check_in_topic = "a";
	zassert_equal(iof_mqtt_init(&with_bad), -EINVAL);
	with_bad.check_in_topic = NULL;
	with_bad.flag_set_topic = "b";
	zassert_equal(iof_mqtt_init(&with_bad), -EINVAL);
}

/* Subscription and the full twin */

ZTEST(iof_mqtt_twin, test_check_in_and_the_twin_wait_for_both_filters_to_be_granted)
{
	disconnect();
	connect(false);
	answer_twin_subscription(0x80);
	zassert_equal(iof_mqtt_check_in(), IOF_ERR_SEND);
	/* No GET: the sync would see one sent before the ping. */
	sync();
}

/* A kept session needs no subscription, and the twin is asked for again. */
ZTEST(iof_mqtt_twin, test_kept_session_asks_for_the_twin_again)
{
	char first[16];

	strcpy(first, get_rid);
	disconnect();
	connect(true);
	receive_get();
	zassert_true(strcmp(first, get_rid) != 0);
	send_twin(get_rid, 200, ok_large, sizeof(ok_large));
	zassert_ok(k_sem_take(&report_ready, WAIT));
	zassert_true(iof_flag_is_on(IOF_FLAG_F00));
}

ZTEST(iof_mqtt_twin, test_full_twin_carries_the_flag_set)
{
	send_twin(get_rid, 200, ok_large, sizeof(ok_large));
	zassert_ok(k_sem_take(&report_ready, WAIT));
	zassert_true(iof_flag_is_on(IOF_FLAG_F00));
	zassert_true(iof_flag_is_on(IOF_FLAG_F29));
}

/* A twin for another request, one IoT Hub did not give, one with no set and one given again
 * once the wait is over are taken and hand the core nothing: a check of any would ready a
 * report. */
ZTEST(iof_mqtt_twin, test_twin_answer_that_is_not_the_set_is_dropped)
{
	send_twin("iof-other", 200, ok_large, sizeof(ok_large));
	twin_answer(200, get_rid, "{\"desired\":{\"led\":\"on\",\"$version\":7},\"reported\":{}}");
	send_twin(get_rid, 200, ok_large, sizeof(ok_large));
	disconnect();
	connect(true);
	receive_get();
	send_twin(get_rid, 429, ok_large, sizeof(ok_large));
	send_twin(get_rid, 200, ok_large, sizeof(ok_large));
	drain_work_queue();
	zassert_equal(k_sem_count_get(&report_ready), 0);
	zassert_false(iof_flag_is_on(IOF_FLAG_F00));
}

/* The twin can hold the application's properties too, past the buffer. Its set is not taken,
 * and the next set is. */
ZTEST(iof_mqtt_twin, test_twin_larger_than_its_buffer_is_dropped)
{
	static char document[TWIN_SIZE + 2];

	memset(document, ' ', sizeof(document) - 1);
	memcpy(document, "{\"desired\":{\"iof\":\"AQID\"}}", 26);
	twin_answer(200, get_rid, document);
	drain_work_queue();
	zassert_equal(k_sem_count_get(&report_ready), 0);
	send_patch(8, ok_large, sizeof(ok_large));
	zassert_ok(k_sem_take(&report_ready, WAIT));
}

/* Check-ins and their delivery */

ZTEST(iof_mqtt_twin, test_check_in_is_the_reported_patch)
{
	char rid[16];

	twin_check_in(rid);
	zassert_equal(strncmp(rid, "iof-", 4), 0, "rid %s", rid);
}

/* The broker took the patch; IoT Hub may still refuse it. */
ZTEST(iof_mqtt_twin, test_puback_alone_delivers_nothing)
{
	char rid[16];

	read_flag_on_trial();
	twin_check_in(rid);
	zassert_true(report_is_pending());
	fake_uptime = CONFIG_IOF_CONTACT_LIMIT_S + 1;
	iof_core_tick();
	zassert_false(iof_flag_is_on(IOF_FLAG_F00));
}

ZTEST(iof_mqtt_twin, test_204_with_the_rid_delivers_and_is_contact)
{
	char rid[16];

	read_flag_on_trial();
	twin_check_in(rid);
	twin_answer(204, rid, "");
	zassert_false(report_is_pending());
	fake_uptime = CONFIG_IOF_CONTACT_LIMIT_S + 1;
	iof_core_tick();
	zassert_true(iof_flag_is_on(IOF_FLAG_F00));
}

/* Another request's, the GET's, or an earlier check-in's, as when the firmware checked in
 * again. */
ZTEST(iof_mqtt_twin, test_answer_with_another_rid_delivers_nothing)
{
	char first[16];
	char second[16];

	twin_check_in(first);
	twin_answer(204, "iof-other", "");
	twin_answer(204, get_rid, "");
	zassert_true(report_is_pending());
	twin_check_in(second);
	zassert_true(strcmp(first, second) != 0);
	twin_answer(204, first, "");
	zassert_true(report_is_pending());
	twin_answer(204, second, "");
	zassert_false(report_is_pending());
}

/* IoT Hub's errors: a malformed patch, throttling and its own failure. Each ends the wait. */
ZTEST(iof_mqtt_twin, test_error_answers_leave_the_report_pending)
{
	static const int statuses[] = {400, 429, 500, 503};
	char rid[16];

	for (size_t i = 0; i < ARRAY_SIZE(statuses); i++) {
		twin_check_in(rid);
		twin_answer(statuses[i], rid, "{\"errorCode\":1}");
		zassert_true(report_is_pending(), "status %d", statuses[i]);
		twin_answer(204, rid, "");
		zassert_true(report_is_pending(), "status %d", statuses[i]);
	}
	twin_check_in(rid);
	twin_answer(204, rid, "");
	zassert_false(report_is_pending());
}

/* Topics of IoT Hub's answers that are not of its shape are taken and deliver nothing; a
 * $rid after another property still counts. */
ZTEST(iof_mqtt_twin, test_answer_topic_without_status_or_rid_delivers_nothing)
{
	static char topics[7][64];
	char rid[16];

	twin_check_in(rid);
	snprintf(topics[0], sizeof(topics[0]), "$iothub/twin/res/20/?$rid=%s", rid);
	snprintf(topics[1], sizeof(topics[1]), "$iothub/twin/res/2040/?$rid=%s", rid);
	snprintf(topics[2], sizeof(topics[2]), "$iothub/twin/res/abc/?$rid=%s", rid);
	snprintf(topics[3], sizeof(topics[3]), "$iothub/twin/res/204/$rid=%s", rid);
	snprintf(topics[4], sizeof(topics[4]), "$iothub/twin/res/204");
	snprintf(topics[5], sizeof(topics[5]), "$iothub/twin/res/204/?$version=3&rid=%s", rid);
	snprintf(topics[6], sizeof(topics[6]), "$iothub/twin/res/204/?$version=3&$rid=%s", rid);
	for (size_t i = 0; i < 6; i++) {
		send_document(topics[i], 50 + i, "");
		zassert_true(report_is_pending(), "topic %s", topics[i]);
	}
	send_document(topics[6], 60, "");
	zassert_false(report_is_pending());
}

/* The answer is in the topic, so a body larger than the buffer does not hide it. */
ZTEST(iof_mqtt_twin, test_answer_whose_body_is_larger_than_its_buffer_still_counts)
{
	static char body[TWIN_SIZE + 2];
	char rid[16];

	memset(body, ' ', sizeof(body) - 1);
	twin_check_in(rid);
	twin_answer(204, rid, body);
	zassert_false(report_is_pending());
}

/* IoT Hub may answer a patch sent before a reconnection. */
ZTEST(iof_mqtt_twin, test_reconnection_keeps_the_wait_for_the_answer)
{
	char rid[16];

	twin_check_in(rid);
	disconnect();
	connect(true);
	receive_get();
	twin_answer(204, rid, "");
	zassert_false(report_is_pending());
}

ZTEST(iof_mqtt_twin, test_check_in_with_nothing_pending_is_an_empty_string)
{
	char rid[16];

	twin_check_in(rid);
	twin_answer(204, rid, "");
	twin_check_in(rid);
	twin_answer(204, rid, "");
}

/* IoT Hub raises a change event only for a patch that changes the twin, so two check-ins
 * with nothing to report, and a report sent again, are patches that differ: each carries its
 * own $rid as its token. */
ZTEST(iof_mqtt_twin, test_every_check_in_changes_the_twin)
{
	char first[16];
	char second[16];
	char expected[64];
	struct broker_packet packet;
	struct broker_publish publish;

	twin_check_in(first);
	twin_answer(204, first, "");
	zassert_ok(iof_mqtt_check_in());
	broker_receive_publish(&packet, &publish);
	strcpy(second, publish.topic + strlen(REPORTED_PREFIX));
	zassert_true(strcmp(first, second) != 0);
	snprintf(expected, sizeof(expected), "{\"iof\":{\"report\":\"\",\"token\":\"%s\"}}",
		 second);
	zassert_equal(publish.payload_len, strlen(expected));
	zassert_mem_equal(publish.payload, expected, publish.payload_len);
	acknowledge();
	twin_answer(204, second, "");
}

/* A pending report sent again carries a new token, so it is a new change too. */
ZTEST(iof_mqtt_twin, test_a_report_sent_again_changes_the_twin)
{
	char first[16];
	char second[16];

	read_flag_on_trial();
	twin_check_in(first);
	twin_answer(500, first, "");
	zassert_true(report_is_pending());
	twin_check_in(second);
	zassert_true(strcmp(first, second) != 0);
	twin_answer(204, second, "");
	zassert_false(report_is_pending());
}

/* A key of the document's size makes the patch larger than CONFIG_IOF_MQTT_TWIN_DOCUMENT_SIZE.
 * Nothing is sent, so the next is not busy. */
ZTEST(iof_mqtt_twin, test_report_whose_document_does_not_fit_sends_nothing)
{
	static char long_key[TWIN_SIZE + 1];
	static struct iof_mqtt_twin long_twin;
	static struct iof_mqtt_config long_config;

	memset(long_key, 'k', sizeof(long_key) - 1);
	long_twin.key = long_key;
	long_config = mqtt_config;
	long_config.twin = &long_twin;
	disconnect();
	zassert_ok(iof_mqtt_init(&long_config));
	connect(false);
	answer_twin_subscription(1);
	receive_get();
	zassert_equal(iof_mqtt_check_in(), IOF_ERR_TOO_SMALL);
	zassert_equal(iof_mqtt_check_in(), IOF_ERR_TOO_SMALL);
	assert_pending();
	sync();
}

#if defined(CONFIG_MQTT_VERSION_5_0)
ZTEST(iof_mqtt_twin, test_refused_puback_ends_the_wait)
{
	uint8_t pending[CONFIG_IOF_MQTT_REPORT_SIZE];
	uint32_t sequence;
	size_t len = take_pending(pending, &sequence);
	char rid[16];

	zassert_ok(iof_mqtt_check_in());
	receive_twin_check_in(pending, len, rid, sizeof(rid));
	reset_events();
	broker_puback(MESSAGE_ID, 0x87); /* Not authorized */
	pump_until(MQTT_EVT_PUBACK);
	/* The patch never reached IoT Hub, so its $rid is no longer awaited. */
	twin_answer(204, rid, "");
	zassert_true(report_is_pending());
	twin_check_in(rid);
	twin_answer(204, rid, "");
	zassert_false(report_is_pending());
}
#endif

/* Flag sets */

ZTEST(iof_mqtt_twin, test_desired_patch_carries_the_flag_set)
{
	send_patch(7, ok_large, sizeof(ok_large));
	zassert_ok(k_sem_take(&report_ready, WAIT));
	zassert_true(iof_flag_is_on(IOF_FLAG_F00));
	zassert_true(iof_flag_is_on(IOF_FLAG_F29));
}

/* The set the twin gave and the patch that wrote it may both arrive: the core takes it once. */
ZTEST(iof_mqtt_twin, test_patch_with_the_set_last_taken_is_dropped)
{
	send_twin(get_rid, 200, ok_large, sizeof(ok_large));
	zassert_ok(k_sem_take(&report_ready, WAIT));
	drain_work_queue();
	send_patch(8, ok_large, sizeof(ok_large));
	drain_work_queue();
	zassert_equal(k_sem_count_get(&report_ready), 0);
}

/* A patch of the application's own properties, a refusal, one that is not JSON and one whose
 * value is not base64 are each acknowledged, and none reaches the core. */
ZTEST(iof_mqtt_twin, test_desired_patch_without_a_set_is_dropped)
{
	const char *const documents[] = {
		"{\"led\":\"on\",\"$version\":2}",
		"{\"iof\":\"\",\"$version\":3}",
		"{\"iof\":\"AQ\"}",
		"{\"iof\":7}",
		"{\"iof\":null}",
		"{\"iof\":\"AQID",
		"[1,2]",
		"not json",
	};

	for (size_t i = 0; i < ARRAY_SIZE(documents); i++) {
		send_document(DESIRED_TOPIC, 10 + i, documents[i]);
	}
	drain_work_queue();
	zassert_equal(k_sem_count_get(&report_ready), 0);
	zassert_false(iof_flag_is_on(IOF_FLAG_F00));
}

/* The patch is read whole and acknowledged, so the client reads the next packet from where it
 * starts. */
ZTEST(iof_mqtt_twin, test_patch_larger_than_its_buffer_is_dropped)
{
	static char document[TWIN_SIZE + 2];

	memset(document, ' ', sizeof(document) - 1);
	memcpy(document, "{\"iof\":\"AQID\"}", 14);
	send_document(DESIRED_TOPIC, 7, document);
	sync();
	drain_work_queue();
	zassert_equal(k_sem_count_get(&report_ready), 0);
	send_patch(8, ok_large, sizeof(ok_large));
	zassert_ok(k_sem_take(&report_ready, WAIT));
}

/* 513 bytes are 684 in base64: the patch fits the document buffer, and the set does not fit
 * the 512 of the receive buffer. */
ZTEST(iof_mqtt_twin, test_patch_whose_set_is_larger_than_receive_buffer_is_dropped)
{
	send_patch(7, too_large, sizeof(too_large));
	drain_work_queue();
	zassert_equal(k_sem_count_get(&report_ready), 0);
	send_patch(8, ok_large, sizeof(ok_large));
	zassert_ok(k_sem_take(&report_ready, WAIT));
	zassert_true(iof_flag_is_on(IOF_FLAG_F00));
}

ZTEST(iof_mqtt_twin, test_patch_while_core_checks_last_is_dropped)
{
	static const uint8_t junk[100];

	hold_check = true;
	send_patch(7, ok_large, sizeof(ok_large));
	send_patch(8, junk, sizeof(junk));
	k_sem_give(&release_check);
	drain_work_queue();
	zassert_equal(k_sem_count_get(&report_ready), 1);
	zassert_true(iof_flag_is_on(IOF_FLAG_F00));
}

ZTEST(iof_mqtt_twin, test_patch_the_core_could_not_store_is_taken_again)
{
	fail_store = true;
	send_patch(7, ok_large, sizeof(ok_large));
	drain_work_queue();
	zassert_false(iof_flag_is_on(IOF_FLAG_F00));
	fail_store = false;
	send_patch(8, ok_large, sizeof(ok_large));
	drain_work_queue();
	zassert_true(iof_flag_is_on(IOF_FLAG_F00));
}

/* IoT Hub's other topics, such as a direct method's, are the application's. */
ZTEST(iof_mqtt_twin, test_other_topic_is_left_to_application)
{
	static const uint8_t message[] = "{}";

	reset_events();
	app_payload_len = 0;
	broker_publish("$iothub/methods/POST/reboot/?$rid=1", 9, message, sizeof(message));
	pump_until(MQTT_EVT_PUBLISH);
	zassert_false(taken & BIT(MQTT_EVT_PUBLISH));
	zassert_equal(app_payload_len, sizeof(message));
	zassert_equal(broker_receive_puback(), 9);
}
#endif
