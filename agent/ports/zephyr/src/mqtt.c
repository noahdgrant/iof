/* The MQTT transport (design/mqtt.md), its shadow mode (design/aws-shadow.md) and its twin
 * mode (design/azure-twin.md). The two modes share the documents: the envelope, delivery on
 * the service's answer to a check-in, and dropping a set the core already took. */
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

#if defined(CONFIG_IOF_MQTT_DOCUMENT)
#include <zephyr/random/random.h>

#include "document.h"

/* A build may have both modes, so the buffers hold the larger document; each mode holds a
 * document to its own size (document_cap). */
#if defined(CONFIG_IOF_MQTT_SHADOW) && defined(CONFIG_IOF_MQTT_TWIN)
#define DOCUMENT_SIZE MAX(CONFIG_IOF_MQTT_SHADOW_DOCUMENT_SIZE, CONFIG_IOF_MQTT_TWIN_DOCUMENT_SIZE)
#elif defined(CONFIG_IOF_MQTT_SHADOW)
#define DOCUMENT_SIZE CONFIG_IOF_MQTT_SHADOW_DOCUMENT_SIZE
#else
#define DOCUMENT_SIZE CONFIG_IOF_MQTT_TWIN_DOCUMENT_SIZE
#endif

/* A document as it arrives, read and checked on the client's event callback. */
static uint8_t document_in[DOCUMENT_SIZE];
/* The check-in's document. Only the check-in that holds in_flight writes it. */
static uint8_t document_out[DOCUMENT_SIZE];
/* Set while flag_set holds the set the core last took, which a document that carries it
 * again does not hand the core a second time. */
static atomic_t remembered;
/* Under the lock: the last check-in's token, a shadow's clientToken or a twin's $rid, while
 * the service's answer to it is awaited; whether it carried a report, and that report's
 * sequence number. The PUBACK does not end the wait, nor does a reconnection: the service
 * may answer an update sent before one. */
#define TOKEN_SIZE 16
static char awaited_token[TOKEN_SIZE];
static bool awaiting;
static bool awaited_report;
static uint32_t awaited_sequence;
static uint32_t next_token;
#endif

#if defined(CONFIG_IOF_MQTT_TWIN)
/* IoT Hub's twin topics, the same for every device: its connection names the device. */
#define TWIN "$iothub/twin/"
#define TWIN_REPORTED TWIN "PATCH/properties/reported/?$rid="
#define TWIN_DESIRED TWIN "PATCH/properties/desired/"
#define TWIN_RESPONSE TWIN "res/"
#define TWIN_GET TWIN "GET/?$rid="
/* Under the lock: the $rid of the GET of the full twin sent at this connection, while its
 * answer is awaited. */
static char get_token[TOKEN_SIZE];
static bool getting;
#endif

static void check_flag_set(struct k_work *work)
{
	ARG_UNUSED(work);
	/* The report carries the result. */
	int rc = iof_core_receive(flag_set, flag_set_len);

#if defined(CONFIG_IOF_MQTT_DOCUMENT)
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

#if defined(CONFIG_IOF_MQTT_TWIN)
/* A twin key the transport matches and IoT Hub takes: the envelope's rules, and none of
 * '.', '$' or a space, which IoT Hub refuses in a property's name. */
static bool twin_key_ok(const char *key)
{
	return iof_document_key_ok(key) && strpbrk(key, ".$ ") == NULL;
}
#endif

/* Whether the configuration is one of the two document modes. */
static bool documents(void)
{
	return cfg->shadow != NULL || cfg->twin != NULL;
}

int iof_mqtt_init(const struct iof_mqtt_config *config)
{
	if (config == NULL || config->client == NULL || config->message_id == 0 ||
	    (config->shadow != NULL && config->twin != NULL)) {
		return -EINVAL;
	}
	const struct iof_mqtt_shadow *shadow = config->shadow;

	if (config->twin != NULL) {
#if defined(CONFIG_IOF_MQTT_TWIN)
		/* IoT Hub names the topics, so a topic given would go unused. */
		if (config->check_in_topic != NULL || config->flag_set_topic != NULL ||
		    !twin_key_ok(config->twin->key)) {
			return -EINVAL;
		}
#else
		return -ENOTSUP;
#endif
	} else if (config->check_in_topic == NULL || config->check_in_topic[0] == '\0' ||
		   config->flag_set_topic == NULL || config->flag_set_topic[0] == '\0') {
		return -EINVAL;
	}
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
#if defined(CONFIG_IOF_MQTT_DOCUMENT)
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
#if defined(CONFIG_IOF_MQTT_DOCUMENT)
	awaiting = false;
	atomic_clear(&remembered);
	next_token = first_token;
#endif
#if defined(CONFIG_IOF_MQTT_TWIN)
	getting = false;
#endif
	k_spin_unlock(&lock, key);
	return 0;
}

/* The check-in in flight got its answer: acknowledged or not. In a document mode the PUBACK
 * delivers nothing: the service's answer does (answered). */
static void finish(bool acknowledged)
{
	k_spinlock_key_t key = k_spin_lock(&lock);
	bool was_in_flight = in_flight;
	bool had_report = carries_report;
	uint32_t sequence = in_flight_sequence;

	in_flight = false;
	k_spin_unlock(&lock, key);
	if (was_in_flight && acknowledged && !documents()) {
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

/* The topics the transport subscribes to, and how many. */
static size_t subscription(const char *names[3])
{
#if defined(CONFIG_IOF_MQTT_TWIN)
	if (cfg->twin != NULL) {
		/* A filter whose first level is a wildcard matches no topic that starts with '$'. */
		names[0] = TWIN_DESIRED "#";
		names[1] = TWIN_RESPONSE "#";
		return 2;
	}
#endif
	names[0] = cfg->flag_set_topic;
	if (cfg->shadow != NULL) {
		names[1] = cfg->shadow->accepted_topic;
		names[2] = cfg->shadow->rejected_topic;
		return 3;
	}
	return 1;
}

#if defined(CONFIG_IOF_MQTT_TWIN)
/* Asks IoT Hub for the full twin, whose desired properties hold the last set the connector
 * wrote, so a set written while the device was away reaches it. At QoS 0: a GET lost goes
 * with its connection, and the next connection asks again. */
static void request_twin(struct mqtt_client *client)
{
	char topic[sizeof(TWIN_GET) + TOKEN_SIZE];
	k_spinlock_key_t key = k_spin_lock(&lock);

	snprintf(get_token, sizeof(get_token), "iof-%08x", (unsigned int)next_token++);
	snprintf(topic, sizeof(topic), TWIN_GET "%s", get_token);
	getting = true;
	k_spin_unlock(&lock, key);

	const struct mqtt_publish_param publish = {
		.message = {
			.topic = {
				.topic = {.utf8 = (const uint8_t *)topic, .size = strlen(topic)},
				.qos = MQTT_QOS_0_AT_MOST_ONCE,
			},
		},
	};
	int rc = mqtt_publish(client, &publish);

	if (rc < 0) {
		LOG_WRN("twin not asked for: %d", rc);
		key = k_spin_lock(&lock);
		getting = false;
		k_spin_unlock(&lock, key);
	}
}
#endif

/* The subscription stands, at a connection on a kept session or once granted. */
static void ready(struct mqtt_client *client)
{
#if defined(CONFIG_IOF_MQTT_TWIN)
	if (cfg->twin != NULL) {
		request_twin(client);
	}
#else
	ARG_UNUSED(client);
#endif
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
		ready(client);
		return;
	}
	const char *names[3];
	size_t count = subscription(names);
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

static bool subscription_acknowledged(struct mqtt_client *client,
				      const struct mqtt_suback_param *suback)
{
	if (suback->message_id != cfg->message_id) {
		return false;
	}
	const char *names[3];
	size_t count = subscription(names);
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
	if (accepted) {
		ready(client);
	}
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
#if defined(CONFIG_IOF_MQTT_DOCUMENT)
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

#if defined(CONFIG_IOF_MQTT_DOCUMENT)
/* The largest document of the configuration's mode. */
static size_t document_cap(void)
{
#if defined(CONFIG_IOF_MQTT_SHADOW)
	if (cfg->shadow != NULL) {
		return CONFIG_IOF_MQTT_SHADOW_DOCUMENT_SIZE;
	}
#endif
#if defined(CONFIG_IOF_MQTT_TWIN)
	return CONFIG_IOF_MQTT_TWIN_DOCUMENT_SIZE;
#else
	return 0;
#endif
}

/* Reads a document whole into document_in and acknowledges it. Returns its length, or
 * -ENOMEM for one larger than the mode's documents, read and dropped, or another error of
 * the client's, when nothing is acknowledged. */
static int read_document(struct mqtt_client *client, const struct mqtt_publish_param *publish)
{
	size_t len = publish->message.payload.len;
	bool fits = len <= document_cap();
	int rc;

	if (!fits) {
		LOG_WRN("document of %zu bytes dropped: larger than the mode's document size",
			len);
		rc = discard(client, len);
	} else {
		rc = mqtt_readall_publish_payload(client, document_in, len);
	}
	if (rc < 0) {
		LOG_WRN("document not read: %d", rc);
		return rc;
	}
	acknowledge(client, publish);
	return fits ? (int)len : -ENOMEM;
}

/* The service answered an update, accepting it or not: the last check-in's, if it carries
 * its token. */
static void answered(const uint8_t *token, size_t token_len, bool accepted)
{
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
		LOG_WRN("the service refused the check-in; the report stays pending");
		return;
	}
	if (had_report) {
		iof_core_report_delivered(sequence);
	}
	iof_core_contact();
}

/* The flag set at `path` in the document of `len` bytes in document_in, unless it is one to
 * drop: none there, a refusal, one too large, one that is not base64 and the set the core
 * last took. */
static void take_set(size_t len, const char *const *path)
{
	const uint8_t *text;
	size_t text_len;
	size_t set_len;
	int rc = iof_document_find(document_in, len, path, &text, &text_len);

	if (rc == -ENOENT) {
		/* A change of the application's own state. */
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
		LOG_WRN("document dropped: not JSON with a base64 string at the key");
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
		/* The set the core last took, which the service may send again. */
		atomic_clear(&checking);
		return;
	}
	atomic_clear(&remembered);
	memcpy(flag_set, text, set_len);
	flag_set_len = set_len;
	k_work_submit(&check_work);
}
#endif

#if defined(CONFIG_IOF_MQTT_SHADOW)
/* The shadow accepted or rejected an update. */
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

	if (iof_document_find(document_in, (size_t)len, token_path, &token, &token_len) == 0) {
		answered(token, token_len, accepted);
	}
}

/* A delta: the flag set at state.<key>. */
static void delta_arrived(struct mqtt_client *client, const struct mqtt_publish_param *publish)
{
	int len = read_document(client, publish);

	if (len >= 0) {
		const char *const path[] = {"state", cfg->shadow->key, NULL};

		take_set((size_t)len, path);
	}
}
#endif

#if defined(CONFIG_IOF_MQTT_TWIN)
static bool has_prefix(const struct mqtt_utf8 *topic, const char *prefix)
{
	size_t len = strlen(prefix);

	return topic->size >= len && memcmp(topic->utf8, prefix, len) == 0;
}

/* Reads `$iothub/twin/res/<status>/?<properties>`: the status, and the $rid property's
 * value. Returns 0, or -EINVAL for a topic of another shape or one without a $rid. */
static int twin_response(const struct mqtt_utf8 *topic, int *status, const uint8_t **rid,
			 size_t *rid_len)
{
	const uint8_t *p = topic->utf8 + strlen(TWIN_RESPONSE);
	const uint8_t *end = topic->utf8 + topic->size;
	int digits = 0;

	*status = 0;
	while (p < end && *p >= '0' && *p <= '9' && digits < 3) {
		*status = *status * 10 + (*p++ - '0');
		digits++;
	}
	if (digits != 3 || end - p < 2 || p[0] != '/' || p[1] != '?') {
		return -EINVAL;
	}
	p += 2;
	while (p < end) {
		const uint8_t *amp = memchr(p, '&', (size_t)(end - p));
		const uint8_t *stop = amp != NULL ? amp : end;
		static const char name[] = "$rid=";

		if ((size_t)(stop - p) >= sizeof(name) - 1 && memcmp(p, name, sizeof(name) - 1) == 0) {
			*rid = p + sizeof(name) - 1;
			*rid_len = (size_t)(stop - *rid);
			return 0;
		}
		p = amp != NULL ? amp + 1 : end;
	}
	return -EINVAL;
}

/* IoT Hub answered the transport: a check-in's reported patch, or the GET of the twin. */
static void twin_answered(struct mqtt_client *client, const struct mqtt_publish_param *publish)
{
	int len = read_document(client, publish);
	int status;
	const uint8_t *rid;
	size_t rid_len;

	/* The answer is in the topic, so one whose body is too large still counts. */
	if (len < 0 && len != -ENOMEM) {
		return;
	}
	if (twin_response(&publish->message.topic.topic, &status, &rid, &rid_len) != 0) {
		LOG_WRN("twin answer dropped: its topic has no status or $rid");
		return;
	}
	k_spinlock_key_t key = k_spin_lock(&lock);
	bool got = getting && rid_len == strlen(get_token) && memcmp(rid, get_token, rid_len) == 0;

	if (got) {
		getting = false;
	}
	k_spin_unlock(&lock, key);
	if (!got) {
		/* A 2xx accepts the reported patch; 4xx, 429 and 5xx leave the report pending. */
		answered(rid, rid_len, status >= 200 && status < 300);
		return;
	}
	if (status != 200) {
		LOG_WRN("IoT Hub did not give the twin: %d", status);
		return;
	}
	if (len < 0) {
		/* A twin larger than the document buffer: its set is not taken. */
		return;
	}
	const char *const path[] = {"desired", cfg->twin->key, NULL};

	take_set((size_t)len, path);
}

/* A desired-properties patch: the flag set at <key>. */
static void twin_patch_arrived(struct mqtt_client *client, const struct mqtt_publish_param *publish)
{
	int len = read_document(client, publish);

	if (len >= 0) {
		const char *const path[] = {cfg->twin->key, NULL};

		take_set((size_t)len, path);
	}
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
		return subscription_acknowledged(client, &evt->param.suback);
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
#if defined(CONFIG_IOF_MQTT_TWIN)
		/* IoT Hub adds properties after a '?', so the twin's topics match by their
		 * start. */
		if (cfg->twin != NULL) {
			if (has_prefix(topic, TWIN_DESIRED)) {
				twin_patch_arrived(client, &evt->param.publish);
			} else if (has_prefix(topic, TWIN_RESPONSE)) {
				twin_answered(client, &evt->param.publish);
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
	const char *topic = cfg->check_in_topic;

#if defined(CONFIG_IOF_MQTT_DOCUMENT)
	char token[TOKEN_SIZE];
#if defined(CONFIG_IOF_MQTT_TWIN)
	char twin_topic[sizeof(TWIN_REPORTED) + TOKEN_SIZE];
#endif

	if (documents()) {
		/* A shadow's update names its token in the document. A twin's patch names its
		 * $rid in the topic, and carries it beside the report too, so that every patch
		 * changes the twin and raises a change event, an empty or repeated report's as
		 * well (design/azure-twin.md, The document). */
		const char *const shadow_path[] = {"state", "reported",
						   cfg->shadow != NULL ? cfg->shadow->key : NULL,
						   NULL};
		const char *const twin_path[] = {cfg->twin != NULL ? cfg->twin->key : NULL,
						 "report", NULL};
		bool shadow = cfg->shadow != NULL;

		key = k_spin_lock(&lock);
		snprintf(token, sizeof(token), "iof-%08x", (unsigned int)next_token++);
		k_spin_unlock(&lock, key);
		if (iof_document_write(document_out, document_cap(), shadow ? shadow_path : twin_path,
				       report, len, shadow ? "clientToken" : "token", token,
				       !shadow, &payload_len) != 0) {
			finish(false);
			return IOF_ERR_TOO_SMALL;
		}
		payload = document_out;
#if defined(CONFIG_IOF_MQTT_TWIN)
		if (!shadow) {
			snprintf(twin_topic, sizeof(twin_topic), TWIN_REPORTED "%s", token);
			topic = twin_topic;
		}
#endif
	}
#endif
	/* Recorded before the check-in leaves, so its PUBACK, or the service's answer, finds
	 * it. */
	key = k_spin_lock(&lock);
	carries_report = len > 0;
	in_flight_sequence = sequence;
#if defined(CONFIG_IOF_MQTT_DOCUMENT)
	if (documents()) {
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
				.topic = {.utf8 = (const uint8_t *)topic, .size = strlen(topic)},
				.qos = MQTT_QOS_1_AT_LEAST_ONCE,
			},
			.payload = {.data = payload, .len = payload_len},
		},
		.message_id = cfg->message_id,
	};

	rc = mqtt_publish(cfg->client, &publish);
	if (rc < 0) {
		LOG_WRN("check-in not sent: %d", rc);
#if defined(CONFIG_IOF_MQTT_DOCUMENT)
		key = k_spin_lock(&lock);
		awaiting = false;
		k_spin_unlock(&lock, key);
#endif
		finish(false);
		return IOF_ERR_SEND;
	}
	return 0;
}
