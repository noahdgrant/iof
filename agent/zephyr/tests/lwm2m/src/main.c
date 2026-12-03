/* The LwM2M transport on native_sim, through Zephyr's LwM2M client and a fake server
 * (IOF-84, IOF-123): flag sets written in blocks, reports by Send on LwM2M 1.1 and by
 * Notify on 1.0, and server contact. */
#include <errno.h>
#include <stdio.h>
#include <string.h>

#include <zephyr/kernel.h>
#include <zephyr/net/lwm2m.h>
#include <zephyr/storage/flash_map.h>
#include <zephyr/ztest.h>

#include "iof/core.h"
#include "iof/iof.h"
#include "iof/lwm2m.h"
#include "iof/zephyr.h"

#include "server.h"

#define WAIT K_SECONDS(10)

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

/* The clock the core counts powered-on time with. */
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

static K_SEM_DEFINE(report_ready, 0, 1);
static K_SEM_DEFINE(registered, 0, 1);
static K_SEM_DEFINE(updated, 0, 1);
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

/* The application's client callbacks pass every event to the transport. */
static void rd_event(struct lwm2m_ctx *ctx, enum lwm2m_rd_client_event event)
{
	ARG_UNUSED(ctx);
	iof_lwm2m_rd_event(event);
	if (event == LWM2M_RD_CLIENT_EVENT_REGISTRATION_COMPLETE) {
		k_sem_give(&registered);
	} else if (event == LWM2M_RD_CLIENT_EVENT_REG_UPDATE_COMPLETE) {
		k_sem_give(&updated);
	}
}

static void observe_event(enum lwm2m_observe_event event, struct lwm2m_obj_path *path,
			  void *user_data)
{
	iof_lwm2m_observe_event(event, path, user_data);
}

static struct lwm2m_ctx client;

/* Registers the client with the fake server, once for every test. */
static void *setup(void)
{
	char uri[32];

	snprintf(uri, sizeof(uri), "coap://127.0.0.1:%u", server_start());
	zassert_ok(lwm2m_set_string(&LWM2M_OBJ(0, 0, 0), uri));
	zassert_ok(lwm2m_set_u8(&LWM2M_OBJ(0, 0, 2), 3)); /* NoSec */
	zassert_ok(lwm2m_set_u16(&LWM2M_OBJ(0, 0, 10), CONFIG_LWM2M_SERVER_DEFAULT_SSID));
	zassert_ok(lwm2m_set_u16(&LWM2M_OBJ(1, 0, 0), CONFIG_LWM2M_SERVER_DEFAULT_SSID));
	client.sock_fd = -1;
	zassert_ok(lwm2m_rd_client_start(&client, "dev-1", 0, rd_event, observe_event));
	server_register();
	zassert_ok(k_sem_take(&registered, WAIT));
	return NULL;
}

/* Each test starts the agent on an empty store, with a full report pending, as on a
 * device's first start; on LwM2M 1.0 the server observes the report, as the connector
 * does after each registration. */
static void before(void *fixture)
{
	const struct flash_area *area;

	ARG_UNUSED(fixture);
	zassert_ok(flash_area_open(DT_FIXED_PARTITION_ID(DT_CHOSEN(iof_partition)), &area));
	zassert_ok(flash_area_erase(area, 0, area->fa_size));
	flash_area_close(area);

	/* native_sim has no reset cause here, so the test gives the crash test. */
	zassert_equal(iof_zephyr_platform(&platform), -ENOTSUP);
	platform.reset_was_crash = no_crash;
	platform.reset_handled = crash_handled;
	platform.uptime_s = uptime_s;
	fake_uptime = 0;
	hold_check = false;
	zassert_ok(iof_init(&config));
	k_sem_reset(&report_ready);
#if !defined(CONFIG_LWM2M_VERSION_1_1)
	server_observe();
#endif
}

ZTEST_SUITE(iof_lwm2m, NULL, setup, before, NULL, NULL);

static bool contains(const uint8_t *data, size_t len, const uint8_t *part, size_t part_len)
{
	for (size_t i = 0; i + part_len <= len; i++) {
		if (memcmp(data + i, part, part_len) == 0) {
			return true;
		}
	}
	return false;
}

/* Sends the pending report, checks that the server got it, and acknowledges it. */
static void send_and_deliver(void)
{
	uint8_t pending[CONFIG_IOF_LWM2M_REPORT_SIZE];
	size_t len;
	uint32_t sequence;
	struct server_message report;
	uint16_t payload_len;

	zassert_ok(iof_core_report_take(pending, sizeof(pending), &len, &sequence));
	zassert_ok(iof_lwm2m_report_send());
	server_receive_report(&report);
	const uint8_t *payload = coap_packet_get_payload(&report.packet, &payload_len);

	zassert_true(contains(payload, payload_len, pending, len));
	server_answer_report(&report, COAP_RESPONSE_CODE_CHANGED);
	server_sync();
	zassert_equal(iof_core_report_take(pending, sizeof(pending), &len, &sequence),
		      IOF_ERR_NO_REPORT);
}

/* Flag sets */

ZTEST(iof_lwm2m, test_flag_set_written_in_blocks_is_held)
{
	zassert_equal(server_write(ok_large, sizeof(ok_large), 64),
		      COAP_RESPONSE_CODE_CHANGED);
	zassert_ok(k_sem_take(&report_ready, WAIT));
	zassert_true(iof_flag_is_on(IOF_FLAG_F00));
	zassert_true(iof_flag_is_on(IOF_FLAG_F29));
}

/* The receive buffer is 512 bytes. */
static const uint8_t too_large[513];

ZTEST(iof_lwm2m, test_flag_set_larger_than_receive_buffer_is_refused)
{
	zassert_equal(server_write(too_large, sizeof(too_large), 64),
		      COAP_RESPONSE_CODE_REQUEST_TOO_LARGE);
	zassert_false(iof_flag_is_on(IOF_FLAG_F00));
}

ZTEST(iof_lwm2m, test_write_while_core_checks_last_set_is_refused)
{
	hold_check = true;
	zassert_equal(server_write(ok_large, sizeof(ok_large), 64),
		      COAP_RESPONSE_CODE_CHANGED);
	zassert_equal(server_write(ok_large, sizeof(ok_large), 64),
		      COAP_RESPONSE_CODE_INTERNAL_ERROR);
	k_sem_give(&release_check);
	zassert_ok(k_sem_take(&report_ready, WAIT));
	zassert_true(iof_flag_is_on(IOF_FLAG_F00));
}

/* Reports */

ZTEST(iof_lwm2m, test_report_is_delivered_by_reply_or_acknowledgement)
{
	send_and_deliver();
}

ZTEST(iof_lwm2m, test_report_after_flag_set_is_delivered)
{
	zassert_equal(server_write(ok_large, sizeof(ok_large), 64),
		      COAP_RESPONSE_CODE_CHANGED);
	zassert_ok(k_sem_take(&report_ready, WAIT));
	send_and_deliver();
}

ZTEST(iof_lwm2m, test_report_waiting_for_answer_is_not_sent_again)
{
	struct server_message report;

	zassert_ok(iof_lwm2m_report_send());
	server_receive_report(&report);
	zassert_equal(iof_lwm2m_report_send(), IOF_ERR_BUSY);
	server_answer_report(&report, COAP_RESPONSE_CODE_CHANGED);
	server_sync();
}

/* On 1.1 the reply is 4.00; on 1.0 the server resets the notification, which ends its
 * observation, and observes again before the next report. */
ZTEST(iof_lwm2m, test_refused_report_stays_pending_and_goes_again)
{
	uint8_t buf[CONFIG_IOF_LWM2M_REPORT_SIZE];
	size_t len;
	uint32_t sequence;
	struct server_message report;

	zassert_ok(iof_lwm2m_report_send());
	server_receive_report(&report);
	server_answer_report(&report, COAP_RESPONSE_CODE_BAD_REQUEST);
	server_sync();
	zassert_ok(iof_core_report_take(buf, sizeof(buf), &len, &sequence));
	zassert_equal(sequence, 0);
#if !defined(CONFIG_LWM2M_VERSION_1_1)
	server_observe();
#endif
	send_and_deliver();
}

/* IOF-19: once the report is delivered, the link carries nothing. The sync would see
 * anything the client sent before its answer. */
ZTEST(iof_lwm2m, test_nothing_pending_sends_nothing)
{
	send_and_deliver();
	zassert_equal(iof_lwm2m_report_send(), IOF_ERR_NO_REPORT);
	server_sync();
}

#if defined(CONFIG_LWM2M_VERSION_1_1)
ZTEST(iof_lwm2m, test_report_is_refused_while_server_mutes_send)
{
	const struct lwm2m_obj_path mute_send = LWM2M_OBJ(1, 0, 23);

	zassert_ok(lwm2m_set_bool(&mute_send, true));
	zassert_equal(iof_lwm2m_report_send(), IOF_ERR_SEND);
	zassert_ok(lwm2m_set_bool(&mute_send, false));
	send_and_deliver();
}
#else
/* With no observation, a notification would go nowhere and nothing would answer it, so
 * the report is refused and stays pending until the server observes it. */
ZTEST(iof_lwm2m, test_report_sent_before_observation_goes_once_observed)
{
	uint8_t buf[CONFIG_IOF_LWM2M_REPORT_SIZE];
	size_t len;
	uint32_t sequence;

	server_cancel_observe();
	zassert_equal(iof_lwm2m_report_send(), IOF_ERR_SEND);
	zassert_ok(iof_core_report_take(buf, sizeof(buf), &len, &sequence));
	zassert_equal(sequence, 0);
	server_observe();
	send_and_deliver();
}

/* The application passes every observe event, including those of other objects. */
ZTEST(iof_lwm2m, test_acknowledgement_of_other_object_delivers_nothing)
{
	struct lwm2m_obj_path device = LWM2M_OBJ(3, 0, 0);
	struct server_message report;

	zassert_ok(iof_lwm2m_report_send());
	server_receive_report(&report);
	iof_lwm2m_observe_event(LWM2M_OBSERVE_EVENT_NOTIFY_ACK, &device, NULL);
	iof_lwm2m_observe_event(LWM2M_OBSERVE_EVENT_NOTIFY_ACK, NULL, NULL);
	zassert_equal(iof_lwm2m_report_send(), IOF_ERR_BUSY);
	server_answer_report(&report, COAP_RESPONSE_CODE_CHANGED);
	server_sync();
	zassert_equal(iof_lwm2m_report_send(), IOF_ERR_NO_REPORT);
}

/* A late acknowledgement, after the client gave up on the notification, delivers
 * nothing: the report stays pending and goes again. */
ZTEST(iof_lwm2m, test_timed_out_notification_stays_pending)
{
	struct lwm2m_obj_path resource = LWM2M_OBJ(CONFIG_IOF_LWM2M_OBJECT_ID, 0, 1);
	uint8_t buf[CONFIG_IOF_LWM2M_REPORT_SIZE];
	size_t len;
	uint32_t sequence;
	struct server_message report;

	zassert_ok(iof_lwm2m_report_send());
	server_receive_report(&report);
	iof_lwm2m_observe_event(LWM2M_OBSERVE_EVENT_NOTIFY_TIMEOUT, &resource, NULL);
	server_answer_report(&report, COAP_RESPONSE_CODE_CHANGED);
	server_sync();
	zassert_ok(iof_core_report_take(buf, sizeof(buf), &len, &sequence));
	zassert_equal(sequence, 0);
	send_and_deliver();
}

/* A new registration drops the observation the notification went to, so the transport
 * stops waiting for its acknowledgement: a late one delivers nothing, and the report
 * stays pending and goes again. */
ZTEST(iof_lwm2m, test_registration_ends_wait_for_acknowledgement)
{
	uint8_t buf[CONFIG_IOF_LWM2M_REPORT_SIZE];
	size_t len;
	uint32_t sequence;
	struct server_message report;

	zassert_ok(iof_lwm2m_report_send());
	server_receive_report(&report);
	iof_lwm2m_rd_event(LWM2M_RD_CLIENT_EVENT_REGISTRATION_COMPLETE);
	server_answer_report(&report, COAP_RESPONSE_CODE_CHANGED);
	server_sync();
	zassert_ok(iof_core_report_take(buf, sizeof(buf), &len, &sequence));
	zassert_equal(sequence, 0);
	send_and_deliver();
}
#endif

/* Server contact */

/* Puts every flag on trial and reads one, so that lost contact reverts it. */
static void read_flag_on_trial(void)
{
	zassert_ok(iof_core_receive(ok_large, sizeof(ok_large)));
	zassert_true(iof_flag_is_on(IOF_FLAG_F00));
}

ZTEST(iof_lwm2m, test_flag_reverts_without_contact)
{
	read_flag_on_trial();
	fake_uptime = CONFIG_IOF_CONTACT_LIMIT_S + 1;
	iof_core_tick();
	zassert_false(iof_flag_is_on(IOF_FLAG_F00));
}

ZTEST(iof_lwm2m, test_registration_update_is_contact)
{
	read_flag_on_trial();
	fake_uptime = CONFIG_IOF_CONTACT_LIMIT_S - 1;
	iof_core_tick();
	lwm2m_rd_client_update();
	server_update();
	zassert_ok(k_sem_take(&updated, WAIT));
	fake_uptime = CONFIG_IOF_CONTACT_LIMIT_S + 1;
	iof_core_tick();
	zassert_true(iof_flag_is_on(IOF_FLAG_F00));
}

ZTEST(iof_lwm2m, test_registration_is_contact)
{
	read_flag_on_trial();
	fake_uptime = CONFIG_IOF_CONTACT_LIMIT_S - 1;
	iof_core_tick();
	iof_lwm2m_rd_event(LWM2M_RD_CLIENT_EVENT_REGISTRATION_COMPLETE);
	fake_uptime = CONFIG_IOF_CONTACT_LIMIT_S + 1;
	iof_core_tick();
	zassert_true(iof_flag_is_on(IOF_FLAG_F00));
}

/* An update sent is not one answered. */
ZTEST(iof_lwm2m, test_registration_update_sent_is_not_contact)
{
	read_flag_on_trial();
	fake_uptime = CONFIG_IOF_CONTACT_LIMIT_S - 1;
	iof_core_tick();
	iof_lwm2m_rd_event(LWM2M_RD_CLIENT_EVENT_REG_UPDATE);
	fake_uptime = CONFIG_IOF_CONTACT_LIMIT_S + 1;
	iof_core_tick();
	zassert_false(iof_flag_is_on(IOF_FLAG_F00));
}
