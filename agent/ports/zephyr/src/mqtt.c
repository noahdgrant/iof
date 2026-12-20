/* The MQTT transport (design/mqtt.md), and its shadow mode (design/aws-shadow.md). */
#include "iof/mqtt.h"

#include "iof/core.h"

#include <errno.h>
#include <stdio.h>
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

#if defined(CONFIG_IOF_MQTT_SHADOW)
#include <zephyr/random/random.h>

#include "document.h"

/* A document as it arrives, read and checked on the client's event callback. */
static uint8_t document_in[CONFIG_IOF_MQTT_SHADOW_DOCUMENT_SIZE];
/* The check-in's document. Only the check-in that holds in_flight writes it. */
static uint8_t document_out[CONFIG_IOF_MQTT_SHADOW_DOCUMENT_SIZE];
/* Set while flag_set holds the set the core last took, which a delta that carries it
 * again does not hand the core a second time. */
static atomic_t remembered;
/* Under the lock: the last check-in's clientToken, while the shadow's answer to it is
 * awaited; whether it carried a report, and that report's sequence number. The PUBACK does
 * not end the wait, nor does a reconnection: the service may answer an update sent before
 * one. */
#define TOKEN_SIZE 16
static char awaited_token[TOKEN_SIZE];
static bool awaiting;
static bool awaited_report;
static uint32_t awaited_sequence;
static uint32_t next_token;
#endif

static void check_flag_set(struct k_work *work)
{
	ARG_UNUSED(work);
	/* The report carries the result. */
	int rc = iof_core_receive(flag_set, flag_set_len);

#if defined(CONFIG_IOF_MQTT_SHADOW)
	/* A set the core could not store is taken again when it comes again. */
	if (rc >= 0) {
		atomic_set(&remembered, 1);
	}
#else
	ARG_UNUSED(rc);
#endif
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
	const struct iof_mqtt_shadow *shadow = config->shadow;

	if (shadow != NULL) {
#if defined(CONFIG_IOF_MQTT_SHADOW)
		if (!iof_document_key_ok(shadow->key) || shadow->accepted_topic == NULL ||
		    shadow->accepted_topic[0] == '\0' || shadow->rejected_topic == NULL ||
		    shadow->rejected_topic[0] == '\0') {
			return -EINVAL;
		}
#else
		return -ENOTSUP;
#endif
	}
#if defined(CONFIG_IOF_MQTT_SHADOW)
	/* Tokens start at random, so an answer to an update of an earlier boot, which a kept
	 * session can still bring, is not taken for one of this boot's: the cycle counter
	 * starts at the same value at each boot. Drawn before the lock, since an entropy
	 * driver may block. */
	uint32_t first_token = sys_rand32_get();
#endif
	k_spinlock_key_t key = k_spin_lock(&lock);

	cfg = config;
	subscribed = false;
	granted = false;
	in_flight = false;
#if defined(CONFIG_IOF_MQTT_SHADOW)
	awaiting = false;
	atomic_clear(&remembered);
	next_token = first_token;
#endif
	k_spin_unlock(&lock, key);
	return 0;
}

/* The check-in in flight got its answer: acknowledged or not. In shadow mode the PUBACK
 * delivers nothing: the shadow's accepted document does (shadow_answered). */
static void finish(bool acknowledged)
{
	k_spinlock_key_t key = k_spin_lock(&lock);
	bool was_in_flight = in_flight;
	bool had_report = carries_report;
	uint32_t sequence = in_flight_sequence;

	in_flight = false;
	k_spin_unlock(&lock, key);
	if (was_in_flight && acknowledged && cfg->shadow == NULL) {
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
	const char *names[3] = {cfg->flag_set_topic};
	size_t count = 1;

	if (cfg->shadow != NULL) {
		names[count++] = cfg->shadow->accepted_topic;
		names[count++] = cfg->shadow->rejected_topic;
	}
	struct mqtt_topic topics[3];

	for (size_t i = 0; i < count; i++) {
		topics[i] = (struct mqtt_topic){
			.topic = {.utf8 = (const uint8_t *)names[i], .size = strlen(names[i])},
			.qos = MQTT_QOS_1_AT_LEAST_ONCE,
		};
	}
	const struct mqtt_subscription_list list = {
		.list = topics,
		.list_count = (uint16_t)count,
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
	size_t count = cfg->shadow != NULL ? 3 : 1;
	bool accepted = suback->return_codes.len == count;

	for (size_t i = 0; accepted && i < count; i++) {
		accepted = suback->return_codes.data[i] < FAILURE;
	}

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
#if defined(CONFIG_IOF_MQTT_SHADOW)
		k_spinlock_key_t key = k_spin_lock(&lock);

		awaiting = false;
		k_spin_unlock(&lock, key);
#endif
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

static void acknowledge(struct mqtt_client *client, const struct mqtt_publish_param *publish)
{
	if (publish->message.topic.qos == MQTT_QOS_1_AT_LEAST_ONCE) {
		const struct mqtt_puback_param ack = {.message_id = publish->message_id};

		(void)mqtt_publish_qos1_ack(client, &ack);
	}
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
	acknowledge(client, publish);
}

#if defined(CONFIG_IOF_MQTT_SHADOW)
/* Reads a shadow document whole into document_in and acknowledges it. Returns its length,
 * or -ENOMEM for one larger than the buffer, read and dropped, or another error of the
 * client's, when nothing is acknowledged. */
static int read_document(struct mqtt_client *client, const struct mqtt_publish_param *publish)
{
	size_t len = publish->message.payload.len;
	int rc;

	if (len > sizeof(document_in)) {
		LOG_WRN("shadow document of %zu bytes dropped: larger than "
			"CONFIG_IOF_MQTT_SHADOW_DOCUMENT_SIZE",
			len);
		rc = discard(client, len);
	} else {
		rc = mqtt_readall_publish_payload(client, document_in, len);
	}
	if (rc < 0) {
		LOG_WRN("shadow document not read: %d", rc);
		return rc;
	}
	acknowledge(client, publish);
	return len > sizeof(document_in) ? -ENOMEM : (int)len;
}

/* The shadow accepted or rejected an update: the last check-in's, if it carries its
 * token. */
static void shadow_answered(struct mqtt_client *client, const struct mqtt_publish_param *publish,
			    bool accepted)
{
	int len = read_document(client, publish);

	if (len < 0) {
		return;
	}
	static const char *const token_path[] = {"clientToken", NULL};
	const uint8_t *token;
	size_t token_len;

	if (iof_document_find(document_in, (size_t)len, token_path, &token, &token_len) != 0) {
		return;
	}
	k_spinlock_key_t key = k_spin_lock(&lock);
	bool ours = awaiting && token_len == strlen(awaited_token) &&
		    memcmp(token, awaited_token, token_len) == 0;
	bool had_report = awaited_report;
	uint32_t sequence = awaited_sequence;

	if (ours) {
		awaiting = false;
	}
	k_spin_unlock(&lock, key);
	if (!ours) {
		return;
	}
	if (!accepted) {
		LOG_WRN("the shadow service rejected the check-in; the report stays pending");
		return;
	}
	if (had_report) {
		iof_core_report_delivered(sequence);
	}
	iof_core_contact();
}

/* A delta: the flag set under the key, unless it is one to drop. */
static void delta_arrived(struct mqtt_client *client, const struct mqtt_publish_param *publish)
{
	int len = read_document(client, publish);

	if (len < 0) {
		return;
	}
	const char *const path[] = {"state", cfg->shadow->key, NULL};
	const uint8_t *text;
	size_t text_len;
	size_t set_len;
	int rc = iof_document_find(document_in, (size_t)len, path, &text, &text_len);

	if (rc == -ENOENT) {
		/* A change of the shadow's other state. */
		return;
	}
	/* Decoded where it lies: the bytes are never written ahead of the text. */
	if (rc == 0) {
		rc = iof_document_decode(text, text_len, (uint8_t *)text, sizeof(flag_set), &set_len);
	}
	if (rc == -ENOMEM) {
		LOG_WRN("flag set dropped: larger than the receive buffer");
		return;
	}
	if (rc != 0) {
		LOG_WRN("delta dropped: not JSON with a base64 string at state.%s", cfg->shadow->key);
		return;
	}
	if (set_len == 0) {
		/* IoF refused the report, which was delivered; the device has nothing to do. */
		return;
	}
	if (!atomic_cas(&checking, 0, 1)) {
		LOG_WRN("flag set dropped: the last one is still being checked");
		return;
	}
	if (atomic_get(&remembered) && set_len == flag_set_len &&
	    memcmp(text, flag_set, set_len) == 0) {
		/* The set the core last took, which the service publishes again after a report
		 * while desired and reported differ. */
		atomic_clear(&checking);
		return;
	}
	atomic_clear(&remembered);
	memcpy(flag_set, text, set_len);
	flag_set_len = set_len;
	k_work_submit(&check_work);
}
#endif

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
	case MQTT_EVT_PUBLISH: {
		const struct mqtt_utf8 *topic = &evt->param.publish.message.topic.topic;

#if defined(CONFIG_IOF_MQTT_SHADOW)
		if (cfg->shadow != NULL) {
			if (is_topic(topic, cfg->flag_set_topic)) {
				delta_arrived(client, &evt->param.publish);
			} else if (is_topic(topic, cfg->shadow->accepted_topic)) {
				shadow_answered(client, &evt->param.publish, true);
			} else if (is_topic(topic, cfg->shadow->rejected_topic)) {
				shadow_answered(client, &evt->param.publish, false);
			} else {
				return false;
			}
			return true;
		}
#endif
		if (!is_topic(topic, cfg->flag_set_topic)) {
			return false;
		}
		flag_set_arrived(client, &evt->param.publish);
		return true;
	}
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
	uint8_t *payload = report;
	size_t payload_len = len;

#if defined(CONFIG_IOF_MQTT_SHADOW)
	char token[TOKEN_SIZE];

	if (cfg->shadow != NULL) {
		const char *const path[] = {"state", "reported", cfg->shadow->key, NULL};

		key = k_spin_lock(&lock);
		snprintf(token, sizeof(token), "iof-%08x", (unsigned int)next_token++);
		k_spin_unlock(&lock, key);
		if (iof_document_write(document_out, sizeof(document_out), path, report, len,
				       "clientToken", token, &payload_len) != 0) {
			finish(false);
			return IOF_ERR_TOO_SMALL;
		}
		payload = document_out;
	}
#endif
	/* Recorded before the check-in leaves, so its PUBACK, or the shadow's answer, finds
	 * it. */
	key = k_spin_lock(&lock);
	carries_report = len > 0;
	in_flight_sequence = sequence;
#if defined(CONFIG_IOF_MQTT_SHADOW)
	if (cfg->shadow != NULL) {
		memcpy(awaited_token, token, sizeof(token));
		awaited_report = len > 0;
		awaited_sequence = sequence;
		awaiting = true;
	}
#endif
	k_spin_unlock(&lock, key);

	const struct mqtt_publish_param publish = {
		.message = {
			.topic = {
				.topic = {.utf8 = (const uint8_t *)cfg->check_in_topic,
					  .size = strlen(cfg->check_in_topic)},
				.qos = MQTT_QOS_1_AT_LEAST_ONCE,
			},
			.payload = {.data = payload, .len = payload_len},
		},
		.message_id = cfg->message_id,
	};

	rc = mqtt_publish(cfg->client, &publish);
	if (rc < 0) {
		LOG_WRN("check-in not sent: %d", rc);
#if defined(CONFIG_IOF_MQTT_SHADOW)
		key = k_spin_lock(&lock);
		awaiting = false;
		k_spin_unlock(&lock, key);
#endif
		finish(false);
		return IOF_ERR_SEND;
	}
	return 0;
}
