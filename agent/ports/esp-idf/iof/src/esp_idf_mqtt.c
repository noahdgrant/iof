/* The MQTT transport on the application's esp-mqtt client (iof/esp_idf_mqtt.h;
 * design/transports.md, "MQTT on ESP-IDF"): the shared rules of iof/mqtt_link.h, the
 * FreeRTOS transport's task to check each flag set, and what esp-mqtt's events need.
 *
 * esp-mqtt calls the event handler with its API lock held, and publish takes that lock.
 * So this file never holds its own mutex across a call into the client. */
#include <stdlib.h>
#include <string.h>

#include "esp_log.h"
#include "freertos/FreeRTOS.h"
#include "freertos/semphr.h"

#include "iof/esp_idf_mqtt.h"
#include "iof/mqtt_link.h"

#ifndef IOF_FREERTOS_REPORT_SIZE
#error "Define IOF_FREERTOS_REPORT_SIZE, the largest report in bytes (see iof/freertos.h)"
#endif
#ifndef IOF_RECEIVE_BUFFER_SIZE
#error "Define IOF_RECEIVE_BUFFER_SIZE, the largest flag set in bytes (see iof/freertos.h)"
#endif

/* A SUBACK return code, or MQTT 5 reason code, of this or more is a failure, and so is
 * such a reason code in an MQTT 5 PUBACK. */
#define FAILURE 0x80
/* The PUBACKs kept while a check-in is being published, among them its own when it
 * arrives before publish has returned its message ID. The others are of the
 * application's publishes from other tasks. */
#define EARLY_ACKS 8

static const char *const tag = "iof_mqtt";

static struct iof_mqtt_link link;
static esp_mqtt_client_handle_t client;
static uint8_t report[IOF_FREERTOS_REPORT_SIZE];

/* The flag set as it arrives, one event after another. Only the client's task touches
 * these. */
static uint8_t flag_set[IOF_RECEIVE_BUFFER_SIZE];
static size_t flag_set_len, flag_set_total;
static bool collecting;

static StaticSemaphore_t guard_storage;
static SemaphoreHandle_t guard;

/* What the client's events and the firmware's check-ins share, under the guard. */
static struct {
    bool subscribed;
    /* The broker granted the subscriptions this transport last sent. A kept session
     * holds the topics only then: it may be older than the firmware's use of this
     * transport, or have lost or refused the SUBSCRIBE. */
    bool granted;
    int subscription; /* the SUBSCRIBE's message ID while its SUBACK is due, else 0 */
    /* A check-in not yet acknowledged: `starting` until the client has taken it, then
     * sent under the message ID `check_in`. */
    bool waiting, starting;
    int check_in;
    /* The connections ended, and how many had when the latest check-in started. */
    unsigned disconnects, started_after;
    /* The PUBACKs that arrived while starting: the message ID, negative when the
     * broker refused it. */
    int early[EARLY_ACKS];
    unsigned early_count;
} state;

static void lock(void *ctx)
{
    (void)ctx;
    (void)xSemaphoreTake(guard, portMAX_DELAY);
}

static void unlock(void *ctx)
{
    (void)ctx;
    (void)xSemaphoreGive(guard);
}

/* Publishes a check-in for the shared rules, and finds its message ID. A failure here
 * leaves the report pending, and the check-in for its caller to end. So does a connection
 * that ended since the check-in started: its end found nothing to give up. */
static int publish(void *ctx, const char *topic, const uint8_t *payload, size_t len)
{
    (void)ctx;
    lock(NULL);
    bool lost = state.disconnects != state.started_after;
    state.early_count = 0;
    unlock(NULL);
    if (lost)
        return -1;

    /* esp-mqtt takes the length of data with a length of 0 as a string's, so an empty
     * check-in has no data. */
    int id = esp_mqtt_client_publish(client, topic, len > 0 ? (const char *)payload : NULL,
                                     (int)len, 1, 0);

    bool acknowledged = false, refused = false;
    lock(NULL);
    lost = state.disconnects != state.started_after;
    unsigned kept = state.early_count < EARLY_ACKS ? state.early_count : EARLY_ACKS;
    for (unsigned i = 0; id > 0 && !lost && i < kept; i++) {
        acknowledged = acknowledged || state.early[i] == id;
        refused = refused || state.early[i] == -id;
    }
    bool sent = id > 0 && !lost && !refused;
    if (sent) {
        state.starting = false;
        state.waiting = !acknowledged;
        state.check_in = id;
    }
    unlock(NULL);

    if (sent && acknowledged)
        iof_mqtt_link_published(&link);
    return sent ? 0 : -1;
}

static int deliver(void *ctx, const uint8_t *message, size_t len)
{
    (void)ctx;
    return iof_freertos_deliver(message, len);
}

/* The FreeRTOS transport's link: a report is delivered only by the broker's PUBACK,
 * so iof_freertos_report_send delivers none. */
static int send_nothing(void *ctx, const uint8_t *bytes, size_t len)
{
    (void)ctx, (void)bytes, (void)len;
    return -1;
}

int iof_esp_idf_mqtt_start(const struct iof_esp_idf_mqtt_config *config, UBaseType_t priority)
{
    static const struct iof_freertos_link no_link = {NULL, send_nothing};

    if (client != NULL || config == NULL || config->client == NULL || config->root == NULL ||
        config->device_id == NULL)
        return IOF_ERR_CONFIG;
    size_t cap = IOF_MQTT_LINK_TOPICS_SIZE(strlen(config->root), strlen(config->device_id));
    char *topics = malloc(cap);
    if (topics == NULL)
        return IOF_ERR_STORE;
    if (guard == NULL)
        guard = xSemaphoreCreateMutexStatic(&guard_storage);
    const struct iof_mqtt_link_config rules = {
        .publish = publish,
        .root = config->root,
        .device_id = config->device_id,
        .report_buf = report,
        .report_cap = sizeof report,
        .topic_buf = topics,
        .topic_cap = cap,
        .lock = lock,
        .unlock = unlock,
        .deliver = deliver,
    };
    int rc = iof_mqtt_link_init(&link, &rules) != 0
                 ? IOF_ERR_CONFIG
                 : iof_freertos_transport_start(priority, &no_link);
    if (rc != 0) {
        free(topics);
        return rc;
    }
    client = config->client;
    return 0;
}

/* The connection is gone, or new: a check-in from before gets no PUBACK that counts, and
 * a message half received is not finished. A check-in still starting is ended by publish. */
static void end_of_connection(void)
{
    collecting = false;
    lock(NULL);
    state.disconnects++;
    state.subscribed = false;
    state.subscription = 0;
    bool gave_up = state.waiting && !state.starting;
    if (gave_up)
        state.waiting = false;
    unlock(NULL);
    if (gave_up)
        iof_mqtt_link_gave_up(&link);
}

static void connected(bool session_present)
{
    end_of_connection();
    lock(NULL);
    /* The broker kept the session and the subscriptions it granted (IOF-19). */
    bool kept = session_present && state.granted;
    state.subscribed = kept;
    state.granted = kept;
    unlock(NULL);
    if (kept)
        return;
    const esp_mqtt_topic_t topics[] = {
        {.filter = iof_mqtt_link_flag_set_topic(&link), .qos = 1},
        {.filter = iof_mqtt_link_refusal_topic(&link), .qos = 1},
    };
    /* The SUBACK can't come before this returns: the client's task is in this call. */
    int id = esp_mqtt_client_subscribe_multiple(client, topics, 2);
    if (id <= 0)
        ESP_LOGW(tag, "the topics were not subscribed: %d", id);
    lock(NULL);
    state.subscription = id > 0 ? id : 0;
    unlock(NULL);
}

static bool subscribed(esp_mqtt_event_handle_t event)
{
    lock(NULL);
    bool ours = state.subscription != 0 && event->msg_id == state.subscription;
    bool granted = ours && event->data_len == 2 && (uint8_t)event->data[0] < FAILURE &&
                   (uint8_t)event->data[1] < FAILURE;
    if (ours) {
        state.subscription = 0;
        state.subscribed = granted;
        state.granted = granted;
    }
    unlock(NULL);
    if (ours && !granted)
        ESP_LOGW(tag, "the broker refused a topic");
    return ours;
}

/* A PUBACK, or MQTT_EVENT_PUBLISHED. */
static bool published(esp_mqtt_event_handle_t event)
{
    /* The event's data is the reason code only on MQTT 5. */
    bool refused = event->protocol_ver == MQTT_PROTOCOL_V_5 && event->data_len == 1 &&
                   (uint8_t)event->data[0] >= FAILURE;
    if (refused)
        ESP_LOGW(tag, "the broker refused the check-in: 0x%02x", (uint8_t)event->data[0]);

    lock(NULL);
    if (state.starting) {
        state.early[state.early_count++ % EARLY_ACKS] = refused ? -event->msg_id : event->msg_id;
        unlock(NULL);
        return false;
    }
    bool ours = state.waiting && event->msg_id == state.check_in;
    if (ours)
        state.waiting = false;
    unlock(NULL);
    if (ours && refused)
        iof_mqtt_link_gave_up(&link);
    else if (ours)
        iof_mqtt_link_published(&link);
    return ours;
}

/* The client dropped a message from its outbox, so it won't send it again. */
static bool deleted(int id)
{
    lock(NULL);
    bool ours = state.waiting && !state.starting && id == state.check_in;
    if (ours)
        state.waiting = false;
    unlock(NULL);
    if (ours)
        iof_mqtt_link_gave_up(&link);
    return ours;
}

static bool topic_is(esp_mqtt_event_handle_t event, const char *topic)
{
    return (size_t)event->topic_len == strlen(topic) &&
           memcmp(event->topic, topic, (size_t)event->topic_len) == 0;
}

/* Hands the shared rules a whole flag set. */
static void receive_flag_set(void)
{
    const char *topic = iof_mqtt_link_flag_set_topic(&link);
    int rc = iof_mqtt_link_receive(&link, topic, strlen(topic), flag_set, flag_set_len);

    if (rc != 0)
        ESP_LOGW(tag, "flag set of %u bytes dropped: %d", (unsigned)flag_set_len, rc);
}

/* One event of a received message. Only the first event of a message has its topic. */
static bool received(esp_mqtt_event_handle_t event)
{
    size_t len = (size_t)event->data_len, offset = (size_t)event->current_data_offset;

    if (event->topic_len > 0) {
        collecting = false;
        const char *refusal = iof_mqtt_link_refusal_topic(&link);
        if (topic_is(event, refusal)) {
            (void)iof_mqtt_link_receive(&link, refusal, strlen(refusal), NULL, 0);
            return true;
        }
        if (!topic_is(event, iof_mqtt_link_flag_set_topic(&link)))
            return false;
        collecting = true;
        flag_set_len = 0;
        flag_set_total = (size_t)event->total_data_len;
        if (flag_set_total > sizeof flag_set)
            ESP_LOGW(tag, "flag set of %u bytes dropped: larger than the receive buffer",
                     (unsigned)flag_set_total);
    } else if (!collecting) {
        return false;
    }
    if (flag_set_total > sizeof flag_set)
        return true; /* dropped, and IoF offers it again */
    if (offset != flag_set_len || len > flag_set_total - flag_set_len) {
        ESP_LOGW(tag, "flag set dropped: part of it did not arrive");
        collecting = false;
        return true;
    }
    if (len > 0)
        memcpy(flag_set + flag_set_len, event->data, len);
    flag_set_len += len;
    if (flag_set_len == flag_set_total) {
        collecting = false;
        receive_flag_set();
    }
    return true;
}

bool iof_esp_idf_mqtt_event(esp_mqtt_event_handle_t event)
{
    if (client == NULL || event == NULL || event->client != client)
        return false;
    switch (event->event_id) {
    case MQTT_EVENT_CONNECTED:
        connected(event->session_present != 0);
        return false;
    case MQTT_EVENT_DISCONNECTED:
        end_of_connection();
        return false;
    case MQTT_EVENT_SUBSCRIBED:
        return subscribed(event);
    case MQTT_EVENT_PUBLISHED:
        return published(event);
    case MQTT_EVENT_DELETED:
        return deleted(event->msg_id);
    case MQTT_EVENT_DATA:
        return received(event);
    default:
        return false;
    }
}

int iof_esp_idf_mqtt_check_in(void)
{
    if (client == NULL)
        return IOF_ERR_CONFIG;
    lock(NULL);
    int rc = !state.subscribed ? IOF_ERR_SEND : state.waiting ? IOF_ERR_BUSY : 0;
    if (rc == 0) {
        state.waiting = state.starting = true;
        state.started_after = state.disconnects;
    }
    unlock(NULL);
    if (rc != 0)
        return rc;
    rc = iof_mqtt_link_check_in(&link);
    if (rc != 0) {
        /* Nothing left, and the report is no longer in flight. */
        lock(NULL);
        state.waiting = state.starting = false;
        unlock(NULL);
    }
    return rc == IOF_MQTT_LINK_ERR_SEND ? IOF_ERR_SEND : rc;
}
