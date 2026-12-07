/* The MQTT transport on native_sim, through Zephyr's MQTT client and a fake broker, on
 * MQTT 3.1.1 or 5 as the test case picks (IOF-62, IOF-137, IOF-138): the subscription,
 * flag sets, check-ins, their delivery and server contact. */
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

static void *setup(void)
{
	broker_addr.sin_family = AF_INET;
	broker_addr.sin_port = htons(broker_start());
	zsock_inet_pton(AF_INET, "127.0.0.1", &broker_addr.sin_addr);
	return NULL;
}

/* Each test starts the agent on an empty store, with a full report pending, as on a
 * device's first start, and connects on a clean session. */
static void before(void *fixture)
{
	const struct flash_area *area;

	ARG_UNUSED(fixture);
	zassert_ok(flash_area_open(DT_FIXED_PARTITION_ID(DT_CHOSEN(iof_partition)), &area));
	zassert_ok(flash_area_erase(area, 0, area->fa_size));
	flash_area_close(area);

	zassert_equal(iof_zephyr_platform(&platform), -ENOTSUP);
	platform.reset_was_crash = no_crash;
	platform.reset_handled = crash_handled;
	platform.uptime_s = uptime_s;
	fake_uptime = 0;
	hold_check = false;
	zassert_ok(iof_init(&config));
	k_sem_reset(&report_ready);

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
