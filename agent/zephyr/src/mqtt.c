/* The MQTT transport (design: MQTT v1). */
#include "iof/mqtt.h"

#include "iof/core.h"

#include <errno.h>
#include <string.h>

#include <zephyr/kernel.h>
#include <zephyr/logging/log.h>
#include <zephyr/sys/atomic.h>

LOG_MODULE_REGISTER(iof_mqtt, CONFIG_MQTT_LOG_LEVEL);

/* An MQTT 3.1.1 SUBACK return code, and an MQTT 5 reason code, of this or more is a
 * failure. */
#define FAILURE 0x80

static const struct iof_mqtt_config *cfg;

/* The flag set as it arrives, then while the core checks it. */
static uint8_t flag_set[CONFIG_IOF_RECEIVE_BUFFER_SIZE];
static size_t flag_set_len;
/* Set from a set's arrival until the core has checked it. */
static atomic_t checking;

/* The report a check-in carries. Only the check-in that holds in_flight writes it. */
static uint8_t report[CONFIG_IOF_MQTT_REPORT_SIZE];

/* The state the client's events and the firmware's check-ins share. The lock is never
 * held across a call into the client. */
static struct k_spinlock lock;
static bool subscribed;
/* The broker granted the subscription this transport last sent for its configuration. A
 * kept session holds the flag set topic only then: it may be older than the transport or
 * its topic, or have lost or refused the subscription. */
static bool granted;
/* A check-in sent and not yet acknowledged; whether it carried a report, and that
 * report's sequence number. */
static bool in_flight;
static bool carries_report;
static uint32_t in_flight_sequence;

static void check_flag_set(struct k_work *work)
{
	ARG_UNUSED(work);
	/* The report carries the result. */
	(void)iof_core_receive(flag_set, flag_set_len);
	atomic_clear(&checking);
}
static K_WORK_DEFINE(check_work, check_flag_set);

int iof_mqtt_init(const struct iof_mqtt_config *config)
{
	if (config == NULL || config->client == NULL || config->check_in_topic == NULL ||
	    config->check_in_topic[0] == '\0' || config->flag_set_topic == NULL ||
	    config->flag_set_topic[0] == '\0' || config->message_id == 0) {
		return -EINVAL;
	}
	k_spinlock_key_t key = k_spin_lock(&lock);

	cfg = config;
	subscribed = false;
	granted = false;
	in_flight = false;
	k_spin_unlock(&lock, key);
	return 0;
}

/* The check-in in flight got its answer: acknowledged or not. */
static void finish(bool acknowledged)
{
	k_spinlock_key_t key = k_spin_lock(&lock);
	bool was_in_flight = in_flight;
	bool had_report = carries_report;
	uint32_t sequence = in_flight_sequence;

	in_flight = false;
	k_spin_unlock(&lock, key);
	if (was_in_flight && acknowledged) {
		if (had_report) {
			iof_core_report_delivered(sequence);
		}
		iof_core_contact();
	}
}

static void disconnected(void)
{
	finish(false);
	k_spinlock_key_t key = k_spin_lock(&lock);

	subscribed = false;
	k_spin_unlock(&lock, key);
}

static void connected(struct mqtt_client *client, const struct mqtt_connack_param *connack)
{
	/* The library resends nothing, so a check-in from before is lost. */
	disconnected();
	if (connack->return_code != 0) {
		return;
	}
	k_spinlock_key_t key = k_spin_lock(&lock);
	/* The broker kept the session and the subscription it granted (IOF-19). */
	bool kept = connack->session_present_flag && granted;

	subscribed = kept;
	/* A new SUBSCRIBE is granted only by its own SUBACK. */
	granted = kept;
	k_spin_unlock(&lock, key);
	if (kept) {
		return;
	}
	struct mqtt_topic topic = {
		.topic = {.utf8 = (const uint8_t *)cfg->flag_set_topic,
			  .size = strlen(cfg->flag_set_topic)},
		.qos = MQTT_QOS_1_AT_LEAST_ONCE,
	};
	const struct mqtt_subscription_list list = {
		.list = &topic,
		.list_count = 1,
		.message_id = cfg->message_id,
	};
	int rc = mqtt_subscribe(client, &list);

	if (rc < 0) {
		LOG_WRN("flag set topic not subscribed: %d", rc);
	}
}

static bool subscription_acknowledged(const struct mqtt_suback_param *suback)
{
	if (suback->message_id != cfg->message_id) {
		return false;
	}
	bool accepted = suback->return_codes.len == 1 && suback->return_codes.data[0] < FAILURE;

	if (!accepted) {
		LOG_WRN("the broker refused the flag set topic");
	}
	k_spinlock_key_t key = k_spin_lock(&lock);

	subscribed = accepted;
	granted = accepted;
	k_spin_unlock(&lock, key);
	return true;
}

static bool check_in_acknowledged(const struct mqtt_puback_param *puback)
{
	if (puback->message_id != cfg->message_id) {
		return false;
	}
#if defined(CONFIG_MQTT_VERSION_5_0)
	if (puback->reason_code >= FAILURE) {
		LOG_WRN("the broker refused the check-in: 0x%02x", puback->reason_code);
		finish(false);
		return true;
	}
#endif
	finish(true);
	return true;
}

static bool is_topic(const struct mqtt_utf8 *topic, const char *name)
{
	size_t len = strlen(name);

	return topic->size == len && memcmp(topic->utf8, name, len) == 0;
}

/* Reads a payload this transport drops, so the client reads the next packet from where it
 * starts. */
static int discard(struct mqtt_client *client, size_t len)
{
	uint8_t scrap[32];

	while (len > 0) {
		size_t n = MIN(len, sizeof(scrap));
		int rc = mqtt_readall_publish_payload(client, scrap, n);

		if (rc < 0) {
			return rc;
		}
		len -= n;
	}
	return 0;
}

static void flag_set_arrived(struct mqtt_client *client, const struct mqtt_publish_param *publish)
{
	size_t len = publish->message.payload.len;
	int rc;

	if (len > sizeof(flag_set)) {
		LOG_WRN("flag set of %zu bytes dropped: larger than the receive buffer", len);
		rc = discard(client, len);
	} else if (!atomic_cas(&checking, 0, 1)) {
		LOG_WRN("flag set dropped: the last one is still being checked");
		rc = discard(client, len);
	} else {
		rc = mqtt_readall_publish_payload(client, flag_set, len);
		if (rc == 0) {
			flag_set_len = len;
			k_work_submit(&check_work);
		} else {
			atomic_clear(&checking);
		}
	}
	if (rc < 0) {
		LOG_WRN("flag set not read: %d", rc);
		return;
	}
	if (publish->message.topic.qos == MQTT_QOS_1_AT_LEAST_ONCE) {
		const struct mqtt_puback_param ack = {.message_id = publish->message_id};

		(void)mqtt_publish_qos1_ack(client, &ack);
	}
}

bool iof_mqtt_event(struct mqtt_client *client, const struct mqtt_evt *evt)
{
	if (cfg == NULL || client != cfg->client) {
		return false;
	}
	switch (evt->type) {
	case MQTT_EVT_CONNACK:
		connected(client, &evt->param.connack);
		return false;
	case MQTT_EVT_DISCONNECT:
		disconnected();
		return false;
	case MQTT_EVT_SUBACK:
		return subscription_acknowledged(&evt->param.suback);
	case MQTT_EVT_PUBACK:
		return check_in_acknowledged(&evt->param.puback);
	case MQTT_EVT_PUBLISH:
		if (!is_topic(&evt->param.publish.message.topic.topic, cfg->flag_set_topic)) {
			return false;
		}
		flag_set_arrived(client, &evt->param.publish);
		return true;
	default:
		return false;
	}
}

int iof_mqtt_check_in(void)
{
	k_spinlock_key_t key = k_spin_lock(&lock);

	if (cfg == NULL || !subscribed) {
		k_spin_unlock(&lock, key);
		return IOF_ERR_SEND;
	}
	if (in_flight) {
		k_spin_unlock(&lock, key);
		return IOF_ERR_BUSY;
	}
	in_flight = true;
	k_spin_unlock(&lock, key);

	size_t len = 0;
	uint32_t sequence = 0;
	int rc = iof_core_report_take(report, sizeof(report), &len, &sequence);

	if (rc == IOF_ERR_NO_REPORT) {
		len = 0;
		rc = 0;
	} else if (rc != 0) {
		finish(false);
		return rc;
	}
	/* Recorded before the check-in leaves, so its PUBACK finds it. */
	key = k_spin_lock(&lock);
	carries_report = len > 0;
	in_flight_sequence = sequence;
	k_spin_unlock(&lock, key);

	const struct mqtt_publish_param publish = {
		.message = {
			.topic = {
				.topic = {.utf8 = (const uint8_t *)cfg->check_in_topic,
					  .size = strlen(cfg->check_in_topic)},
				.qos = MQTT_QOS_1_AT_LEAST_ONCE,
			},
			.payload = {.data = report, .len = len},
		},
		.message_id = cfg->message_id,
	};

	rc = mqtt_publish(cfg->client, &publish);
	if (rc < 0) {
		LOG_WRN("check-in not sent: %d", rc);
		finish(false);
		return IOF_ERR_SEND;
	}
	return 0;
}
