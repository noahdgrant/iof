/* The ESP-IDF MQTT transport (iof/esp_idf_mqtt.h; IOF-324) on FreeRTOS's POSIX port,
 * with the real agent core and FreeRTOS transport and a fake esp-mqtt client. The fake
 * records what the transport subscribes and publishes; the test plays the client's
 * events, the broker and the connector. The signature check accepts every set. The tests
 * run in order in one task: the transport starts once and runs until the process exits. */
#include <stdlib.h>
#include <string.h>

#include "FreeRTOS.h"
#include "semphr.h"
#include "task.h"

#include "check.h"
#include "flag_set_support.h"
#include "iof/esp_idf_mqtt.h"
#include "iof/linux_port.h"
#include "iof/mqtt_link.h"

#define FLAG_SET "fleet/iof/d/flag-set"
#define REFUSAL "fleet/iof/d/refusal"
#define CHECK_IN "fleet/iof/d/check-in"

static SemaphoreHandle_t changed;
static unsigned contacts;
static bool check_in_when_ready; /* iof_app_report_ready checks in, as a firmware may */
static int check_in_from_ready = -100;

/* What the client's task does between a check-in's start and its publish. */
static void (*before_publish)(void);
static bool no_memory; /* the next allocation fails */

void *__real_malloc(size_t size);
void *__wrap_malloc(size_t size);

void *__wrap_malloc(size_t size)
{
    if (no_memory) {
        no_memory = false;
        return NULL;
    }
    return __real_malloc(size);
}

int __real_iof_mqtt_link_check_in(struct iof_mqtt_link *link);
int __wrap_iof_mqtt_link_check_in(struct iof_mqtt_link *link);

int __wrap_iof_mqtt_link_check_in(struct iof_mqtt_link *link)
{
    void (*first)(void) = before_publish;

    before_publish = NULL;
    if (first != NULL)
        first();
    return __real_iof_mqtt_link_check_in(link);
}

void __real_iof_core_contact(void);
void __wrap_iof_core_contact(void);

void __wrap_iof_core_contact(void)
{
    contacts++;
    __real_iof_core_contact();
}

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag, (void)reason;
    (void)xSemaphoreGive(changed);
}

void iof_app_restart_pending(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag, (void)reason;
}

void iof_app_report_ready(void)
{
    if (check_in_when_ready) {
        check_in_when_ready = false;
        check_in_from_ready = iof_esp_idf_mqtt_check_in();
    }
}

/* The fake client. */
static struct esp_mqtt_client {
    int next_id;

    unsigned subscribes;
    bool refuse_subscribe;
    char filters[2][64];
    int qos[2];
    int subscribe_id;

    unsigned published;
    char topic[64];
    uint8_t payload[IOF_FREERTOS_REPORT_SIZE];
    int len, publish_qos, retain;
    bool had_data;
    int publish_id;

    int refuse;                /* what publish returns instead, when not 0 */
    bool disconnect_inside;    /* the connection is lost while publishing */
    bool fail_after_disconnect; /* and publish says so, as when its write failed */
    bool ack_inside;           /* the PUBACK arrives before publish returns */
    int ack_reason;            /* an MQTT 5 reason code it carries, or -1 for none */
    unsigned others_inside;    /* PUBACKs of the application's, before publish returns */
    int others_reason;         /* the MQTT 5 reason code they carry, or -1 for none */
    int check_in_inside;       /* what a second check-in gave while publishing */
    bool try_check_in_inside;
} client = {.next_id = 100, .ack_reason = -1, .others_reason = -1};

static bool event(esp_mqtt_event_t *e)
{
    e->client = &client;
    return iof_esp_idf_mqtt_event(e);
}

static bool connected(bool session_present)
{
    esp_mqtt_event_t e = {.event_id = MQTT_EVENT_CONNECTED,
                          .session_present = session_present};
    return event(&e);
}

static bool disconnected(void)
{
    esp_mqtt_event_t e = {.event_id = MQTT_EVENT_DISCONNECTED};
    return event(&e);
}

static bool suback_of(int id, uint8_t first, uint8_t second)
{
    char codes[2] = {(char)first, (char)second};
    esp_mqtt_event_t e = {.event_id = MQTT_EVENT_SUBSCRIBED, .msg_id = id, .data = codes,
                          .data_len = 2, .total_data_len = 2};
    return event(&e);
}

static bool suback(void)
{
    return suback_of(client.subscribe_id, 1, 1);
}

static bool puback_of(int id, esp_mqtt_protocol_ver_t version, int reason)
{
    char code = (char)reason;
    esp_mqtt_event_t e = {.event_id = MQTT_EVENT_PUBLISHED, .msg_id = id,
                          .protocol_ver = version, .data = reason < 0 ? NULL : &code,
                          .data_len = reason < 0 ? 0 : 1};
    return event(&e);
}

static bool puback(void)
{
    return puback_of(client.publish_id, MQTT_PROTOCOL_V_3_1_1, -1);
}

static bool deleted(int id)
{
    esp_mqtt_event_t e = {.event_id = MQTT_EVENT_DELETED, .msg_id = id};
    return event(&e);
}

/* One event of a message: the first carries the topic. */
static bool data(const char *topic, const uint8_t *bytes, int len, int offset, int total)
{
    esp_mqtt_event_t e = {.event_id = MQTT_EVENT_DATA,
                          .topic = (char *)topic,
                          .topic_len = topic == NULL ? 0 : (int)strlen(topic),
                          .data = len == 0 ? NULL : (char *)bytes,
                          .data_len = len,
                          .current_data_offset = offset,
                          .total_data_len = total};
    return event(&e);
}

int esp_mqtt_client_subscribe_multiple(esp_mqtt_client_handle_t c,
                                       const esp_mqtt_topic_t *list, int size)
{
    CHECK(c == &client && size == 2);
    for (int i = 0; i < 2; i++) {
        snprintf(c->filters[i], sizeof c->filters[i], "%s", list[i].filter);
        c->qos[i] = list[i].qos;
    }
    c->subscribes++;
    if (c->refuse_subscribe)
        return -1;
    c->subscribe_id = c->next_id++;
    return c->subscribe_id;
}

int esp_mqtt_client_publish(esp_mqtt_client_handle_t c, const char *topic, const char *bytes,
                            int len, int qos, int retain)
{
    CHECK(c == &client);
    if (c->refuse != 0)
        return c->refuse;
    c->published++;
    snprintf(c->topic, sizeof c->topic, "%s", topic);
    c->had_data = bytes != NULL;
    c->len = len;
    if (len > 0)
        memcpy(c->payload, bytes, (size_t)len);
    c->publish_qos = qos;
    c->retain = retain;
    int id = c->publish_id = c->next_id++;
    if (c->try_check_in_inside) {
        c->try_check_in_inside = false;
        c->check_in_inside = iof_esp_idf_mqtt_check_in();
    }
    if (c->disconnect_inside) {
        c->disconnect_inside = false;
        CHECK(!disconnected());
        if (c->fail_after_disconnect)
            return -1;
    }
    for (unsigned i = 0; i < c->others_inside; i++)
        CHECK(!puback_of(id + 1000 + (int)i,
                         c->others_reason < 0 ? MQTT_PROTOCOL_V_3_1_1 : MQTT_PROTOCOL_V_5,
                         c->others_reason));
    c->others_inside = 0;
    if (c->ack_inside) {
        c->ack_inside = false;
        CHECK(!puback_of(id, c->ack_reason < 0 ? MQTT_PROTOCOL_V_3_1_1 : MQTT_PROTOCOL_V_5,
                         c->ack_reason));
    }
    return id;
}

/* Set `number` for device "d", listing new-filter or nothing. Returns its length. */
static size_t flag_set(uint8_t *message, uint8_t number, bool listed)
{
    static const uint8_t head[] = {0xa5, 0x00, 0x82, 0x01, 0x00, 0x01, 0x61, 0x64, 0x02};
    static const uint8_t with[] = {0x03, 0x81, 0xa1, 0x00, 0x6a, 'n',  'e',  'w',  '-',
                                   'f',  'i',  'l',  't',  'e',  'r',  0x04, 0x80};
    static const uint8_t without[] = {0x03, 0x80, 0x04, 0x80};
    uint8_t payload[64];
    size_t n = sizeof head;

    memcpy(payload, head, n);
    payload[n++] = number; /* under 24, so one byte of CBOR */
    const uint8_t *tail = listed ? with : without;
    size_t tail_len = listed ? sizeof with : sizeof without;
    memcpy(payload + n, tail, tail_len);
    return cose_wrap(message, esp256_kid_1, sizeof esp256_kid_1, payload, n + tail_len);
}

/* Waits for a flag to change; the timeout only ends a test that would hang. */
static bool flag_changed(void)
{
    return xSemaphoreTake(changed, 10 * configTICK_RATE_HZ) == pdTRUE;
}

/* The transport's task outranks the test, so it has checked a set once the delivery
 * returns. */
static void deliver_set(uint8_t number, bool listed)
{
    uint8_t message[160];
    size_t len = flag_set(message, number, listed);

    CHECK(data(FLAG_SET, message, (int)len, 0, (int)len));
}

/* Acknowledges check-ins until no report waits. */
static void drain(void)
{
    for (int i = 0; i < 4; i++) {
        CHECK(iof_esp_idf_mqtt_check_in() == 0);
        bool empty = client.len == 0;
        CHECK(puback());
        if (empty)
            return;
    }
    CHECK(false);
}

static void a_config_that_cannot_work_is_refused(void)
{
    struct iof_esp_idf_mqtt_config good = {&client, "fleet/iof", "d"};
    struct iof_esp_idf_mqtt_config c = good;

    CHECK(iof_esp_idf_mqtt_check_in() == IOF_ERR_CONFIG);
    CHECK(!connected(false));
    CHECK(client.subscribes == 0);
    CHECK(iof_esp_idf_mqtt_start(NULL, 1) == IOF_ERR_CONFIG);
    c.client = NULL;
    CHECK(iof_esp_idf_mqtt_start(&c, 1) == IOF_ERR_CONFIG);
    c = good;
    c.root = NULL;
    CHECK(iof_esp_idf_mqtt_start(&c, 1) == IOF_ERR_CONFIG);
    c.root = "a/+";
    CHECK(iof_esp_idf_mqtt_start(&c, 1) == IOF_ERR_CONFIG);
    c = good;
    c.device_id = NULL;
    CHECK(iof_esp_idf_mqtt_start(&c, 1) == IOF_ERR_CONFIG);
    c.device_id = "a/b";
    CHECK(iof_esp_idf_mqtt_start(&c, 1) == IOF_ERR_CONFIG);
}

static int send_of_its_own(void *ctx, const uint8_t *report, size_t len)
{
    (void)ctx, (void)report, (void)len;
    return 0;
}

static void no_memory_for_the_topics_refuses_the_start(void)
{
    struct iof_esp_idf_mqtt_config c = {&client, "fleet/iof", "d"};

    no_memory = true;
    CHECK(iof_esp_idf_mqtt_start(&c, 1) == IOF_ERR_STORE);
    CHECK(iof_esp_idf_mqtt_check_in() == IOF_ERR_CONFIG);
}

/* A firmware that started the FreeRTOS transport itself: run in a process of its own,
 * since the transport starts once. */
static void a_started_freertos_transport_refuses_the_start(void)
{
    static const struct iof_freertos_link link = {NULL, send_of_its_own};
    struct iof_esp_idf_mqtt_config c = {&client, "fleet/iof", "d"};

    CHECK(iof_freertos_transport_start(1, &link) == 0);
    CHECK(iof_esp_idf_mqtt_start(&c, 1) == IOF_ERR_CONFIG);
    CHECK(iof_esp_idf_mqtt_check_in() == IOF_ERR_CONFIG);
    CHECK(!connected(false));
}

static void it_starts_once(UBaseType_t priority)
{
    char root[] = "fleet/iof", id[] = "d";
    struct iof_esp_idf_mqtt_config c = {&client, root, id};

    CHECK(iof_esp_idf_mqtt_start(&c, priority) == 0);
    memset(root, 'x', sizeof root - 1); /* copied: the caller's need not stay */
    id[0] = 'x';
    CHECK(iof_esp_idf_mqtt_start(&c, priority) == IOF_ERR_CONFIG);
    /* The report is not this transport's to deliver without a PUBACK. */
    CHECK(iof_freertos_report_send() == IOF_ERR_SEND);
}

static void it_subscribes_on_connecting_and_sends_nothing_before_the_grant(void)
{
    CHECK(iof_esp_idf_mqtt_check_in() == IOF_ERR_SEND);
    CHECK(!connected(false));
    CHECK(client.subscribes == 1);
    CHECK(strcmp(client.filters[0], FLAG_SET) == 0 && client.qos[0] == 1);
    CHECK(strcmp(client.filters[1], REFUSAL) == 0 && client.qos[1] == 1);
    CHECK(iof_esp_idf_mqtt_check_in() == IOF_ERR_SEND);
    CHECK(!suback_of(client.subscribe_id + 1, 1, 1)); /* one of the application's */
    CHECK(suback_of(client.subscribe_id, 1, 0x80));   /* refused */
    CHECK(iof_esp_idf_mqtt_check_in() == IOF_ERR_SEND);
    CHECK(!connected(false));
    CHECK(suback_of(client.subscribe_id, 0x80, 1)); /* the first topic refused */
    CHECK(iof_esp_idf_mqtt_check_in() == IOF_ERR_SEND);
    CHECK(client.published == 0);

    client.refuse_subscribe = true; /* the client does not take the SUBSCRIBE */
    CHECK(!connected(false));
    CHECK(!suback_of(0, 1, 1));
    CHECK(iof_esp_idf_mqtt_check_in() == IOF_ERR_SEND);
    client.refuse_subscribe = false;
    CHECK(!connected(true)); /* a kept session that never had the grant */
    CHECK(client.subscribes == 4);
    CHECK(suback());
    CHECK(!suback()); /* granted once */
}

static void a_puback_delivers_the_report_and_is_contact(void)
{
    unsigned before = contacts;

    /* The first report is due from iof_init. */
    CHECK(iof_esp_idf_mqtt_check_in() == 0);
    CHECK(strcmp(client.topic, CHECK_IN) == 0);
    CHECK(client.publish_qos == 1 && client.retain == 0 && client.len > 0);
    CHECK(iof_esp_idf_mqtt_check_in() == IOF_ERR_BUSY);
    CHECK(!puback_of(client.publish_id + 1, MQTT_PROTOCOL_V_3_1_1, -1));
    CHECK(iof_esp_idf_mqtt_check_in() == IOF_ERR_BUSY);
    CHECK(contacts == before);
    CHECK(puback());
    CHECK(contacts > before);
    CHECK(!puback()); /* acknowledged once */

    /* With nothing to report, an empty check-in: no payload, not an empty string. */
    before = contacts;
    CHECK(iof_esp_idf_mqtt_check_in() == 0);
    CHECK(client.len == 0 && !client.had_data);
    CHECK(puback());
    CHECK(contacts > before);
}

static void a_flag_set_in_several_events_reaches_the_core(void)
{
    uint8_t message[160];
    int len = (int)flag_set(message, 2, true);

    CHECK(data(FLAG_SET, message, 7, 0, len));
    CHECK(data(NULL, message + 7, 40, 7, len));
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    unsigned before = contacts;
    CHECK(data(NULL, message + 47, len - 47, 47, len));
    CHECK(flag_changed());
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(contacts > before);

    /* A first event can hold the topic and no payload. */
    len = (int)flag_set(message, 3, false);
    CHECK(data(FLAG_SET, message, 0, 0, len));
    CHECK(data(NULL, message, len, 0, len));
    CHECK(flag_changed());
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    drain();
}

static void a_message_cut_short_or_with_a_gap_is_dropped(void)
{
    uint8_t message[160];
    int len = (int)flag_set(message, 4, true);

    CHECK(data(FLAG_SET, message, 10, 0, len));
    CHECK(data(NULL, message + 20, len - 20, 20, len)); /* a gap */
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(data(FLAG_SET, message, 10, 0, len));
    CHECK(!disconnected()); /* cut short */
    CHECK(!data(NULL, message + 10, len - 10, 10, len));
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(!connected(false));
    CHECK(suback());
    /* A whole set after them still applies. */
    deliver_set(4, true);
    CHECK(flag_changed());
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    drain();
}

static void a_flag_set_too_large_is_dropped_whole(void)
{
    static uint8_t huge[IOF_RECEIVE_BUFFER_SIZE + 1];
    int total = (int)sizeof huge;
    unsigned before = contacts;

    CHECK(data(FLAG_SET, huge, 100, 0, total));
    CHECK(data(NULL, huge + 100, total - 100, 100, total));
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    CHECK(contacts == before);
    deliver_set(5, false);
    CHECK(flag_changed());
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    drain();
}

static void messages_on_other_topics_are_the_applications(void)
{
    const uint8_t bytes[] = {1, 2, 3, 4};

    CHECK(!data("fleet/iof/d/other", bytes, 2, 0, 4));
    CHECK(!data(NULL, bytes + 2, 2, 2, 4));
    CHECK(!data("fleet/iof/d/flag-sets", bytes, 4, 0, 4));
}

/* An event of another client is not the transport's. */
static void another_clients_events_are_left_alone(void)
{
    static struct esp_mqtt_client other;
    esp_mqtt_event_t e = {.event_id = MQTT_EVENT_CONNECTED, .client = &other};
    unsigned before = client.subscribes;

    CHECK(!iof_esp_idf_mqtt_event(&e));
    CHECK(client.subscribes == before);
}

/* A new report: the flag it lists turns on or off. */
static void make_a_report_due(uint8_t number, bool listed)
{
    deliver_set(number, listed);
    CHECK(flag_changed());
}

static void a_disconnect_ends_the_wait_and_keeps_the_report(void)
{
    uint8_t first[IOF_FREERTOS_REPORT_SIZE];

    make_a_report_due(6, true);
    CHECK(iof_esp_idf_mqtt_check_in() == 0);
    int len = client.len, lost = client.publish_id;
    memcpy(first, client.payload, (size_t)len);
    unsigned before = contacts;
    CHECK(!disconnected());
    CHECK(iof_esp_idf_mqtt_check_in() == IOF_ERR_SEND);
    CHECK(!connected(false));
    CHECK(suback());
    /* The client resends from its outbox, and the old PUBACK is nothing to us. */
    CHECK(!puback_of(lost, MQTT_PROTOCOL_V_3_1_1, -1));
    CHECK(contacts == before);
    CHECK(iof_esp_idf_mqtt_check_in() == 0);
    CHECK(client.len >= len - 2 && client.len <= len + 2); /* the take number grows */
    CHECK(puback());
    drain();
}

static void a_connection_lost_during_the_publish_is_a_failed_send(void)
{
    make_a_report_due(7, false);
    for (int failed = 0; failed < 2; failed++) {
        client.disconnect_inside = true;
        client.fail_after_disconnect = failed != 0;
        CHECK(iof_esp_idf_mqtt_check_in() == IOF_ERR_SEND);
        CHECK(!connected(false));
        CHECK(suback());
    }
    CHECK(iof_esp_idf_mqtt_check_in() == 0);
    CHECK(client.len > 0); /* still pending */
    CHECK(puback());
    drain();
}

static void a_kept_session_is_not_subscribed_again(void)
{
    unsigned before = client.subscribes;

    CHECK(!disconnected());
    CHECK(!connected(true));
    CHECK(client.subscribes == before);
    CHECK(iof_esp_idf_mqtt_check_in() == 0);
    CHECK(puback());
    /* A session the broker dropped is subscribed again. */
    CHECK(!disconnected());
    CHECK(!connected(false));
    CHECK(client.subscribes == before + 1);
    CHECK(iof_esp_idf_mqtt_check_in() == IOF_ERR_SEND);
    /* And the grant of a subscription cut off before its SUBACK is not assumed. */
    CHECK(!disconnected());
    CHECK(!connected(true));
    CHECK(client.subscribes == before + 2);
    CHECK(suback());
}

static void a_publish_the_client_refuses_leaves_the_report_pending(void)
{
    make_a_report_due(8, true);
    client.refuse = -2; /* the outbox is full */
    CHECK(iof_esp_idf_mqtt_check_in() == IOF_ERR_SEND);
    client.refuse = 0;
    CHECK(iof_esp_idf_mqtt_check_in() == 0);
    CHECK(client.len > 0);
    CHECK(puback());
    drain();
}

static void a_puback_before_publish_returns_counts(void)
{
    make_a_report_due(9, false);
    unsigned before = contacts;
    client.ack_inside = true;
    client.try_check_in_inside = true;
    CHECK(iof_esp_idf_mqtt_check_in() == 0);
    CHECK(client.check_in_inside == IOF_ERR_BUSY);
    CHECK(contacts > before);
    CHECK(iof_esp_idf_mqtt_check_in() == 0);
    CHECK(client.len == 0); /* delivered, so nothing is left */
    CHECK(puback());
}

static void a_refused_puback_keeps_the_report(void)
{
    make_a_report_due(10, true);
    unsigned before = contacts;

    CHECK(iof_esp_idf_mqtt_check_in() == 0);
    CHECK(puback_of(client.publish_id, MQTT_PROTOCOL_V_5, 0x87));
    CHECK(contacts == before);
    CHECK(iof_esp_idf_mqtt_check_in() == 0);
    CHECK(client.len > 0);
    /* MQTT 5's "no matching subscribers" is below 0x80: accepted. */
    CHECK(puback_of(client.publish_id, MQTT_PROTOCOL_V_5, 0x10));
    CHECK(contacts > before);
    CHECK(iof_esp_idf_mqtt_check_in() == 0);
    CHECK(client.len == 0);
    CHECK(puback());

    make_a_report_due(11, false);
    client.ack_inside = true;
    client.ack_reason = 0x97;
    CHECK(iof_esp_idf_mqtt_check_in() == IOF_ERR_SEND);
    client.ack_reason = -1;
    CHECK(iof_esp_idf_mqtt_check_in() == 0);
    CHECK(client.len > 0);
    CHECK(puback());
    drain();
}

static void a_message_the_client_deletes_ends_the_wait(void)
{
    make_a_report_due(12, true);
    CHECK(iof_esp_idf_mqtt_check_in() == 0);
    CHECK(!deleted(client.publish_id + 1));
    CHECK(iof_esp_idf_mqtt_check_in() == IOF_ERR_BUSY);
    CHECK(deleted(client.publish_id));
    CHECK(iof_esp_idf_mqtt_check_in() == 0);
    CHECK(client.len > 0);
    CHECK(puback());
    drain();
}

static void another_messages_puback_during_the_publish_is_not_ours(void)
{
    static const int reasons[] = {-1, 0x87}; /* accepted, and refused */

    for (int i = 0; i < 2; i++) {
        make_a_report_due((uint8_t)(16 + i), i == 0);
        unsigned before = contacts;
        client.others_inside = 1;
        client.others_reason = reasons[i];
        CHECK(iof_esp_idf_mqtt_check_in() == 0);
        CHECK(contacts == before);
        CHECK(iof_esp_idf_mqtt_check_in() == IOF_ERR_BUSY);
        CHECK(puback());
        CHECK(contacts > before);
        drain();
    }
    client.others_reason = -1;
}

/* More PUBACKs than are kept: the latest ones are, its own among them. */
static void its_own_puback_is_found_after_many_others(void)
{
    make_a_report_due(18, true);
    unsigned before = contacts;
    client.others_inside = 9;
    client.ack_inside = true;
    CHECK(iof_esp_idf_mqtt_check_in() == 0);
    CHECK(contacts > before);
    CHECK(iof_esp_idf_mqtt_check_in() == 0);
    CHECK(client.len == 0); /* delivered */
    CHECK(puback());
}

/* Only MQTT 5 puts a reason code in a PUBACK's event. */
static void a_byte_in_an_mqtt_3_puback_is_no_refusal(void)
{
    make_a_report_due(19, false);
    unsigned before = contacts;
    CHECK(iof_esp_idf_mqtt_check_in() == 0);
    CHECK(puback_of(client.publish_id, MQTT_PROTOCOL_V_3_1_1, 0x87));
    CHECK(contacts > before);
    CHECK(iof_esp_idf_mqtt_check_in() == 0);
    CHECK(client.len == 0);
    CHECK(puback());
}

static void lose_the_connection(void)
{
    CHECK(!disconnected());
}

static void lose_it_and_resume_the_session(void)
{
    CHECK(!disconnected());
    CHECK(!connected(true));
}

/* With a report and with none, the connection is gone or new before the publish. */
static void a_connection_lost_before_the_publish_is_a_failed_send(void)
{
    static void (*const losses[])(void) = {lose_the_connection,
                                           lose_it_and_resume_the_session};

    for (int i = 0; i < 4; i++) {
        bool report = i < 2;
        if (report)
            make_a_report_due((uint8_t)(20 + i), i == 0);
        before_publish = losses[i % 2];
        CHECK(iof_esp_idf_mqtt_check_in() == IOF_ERR_SEND);
        if (i % 2 == 0)
            CHECK(!connected(true));
        CHECK(iof_esp_idf_mqtt_check_in() == 0);
        CHECK((client.len > 0) == report);
        CHECK(puback());
        drain();
    }
}

/* IoF refused the report: the connector says so and the report stays pending. */
static void a_refusal_keeps_the_report(void)
{
    make_a_report_due(13, false);
    CHECK(iof_esp_idf_mqtt_check_in() == 0);
    CHECK(data(REFUSAL, NULL, 0, 0, 0));
    CHECK(puback()); /* still this transport's, and it delivers nothing */
    CHECK(iof_esp_idf_mqtt_check_in() == 0);
    CHECK(client.len > 0);
    CHECK(puback());
    drain();
}

/* A firmware that checks in from iof_app_report_ready does so while the PUBACK that
 * delivered the last report is still being handled. */
static void a_check_in_from_the_report_ready_callback_is_taken(void)
{
    make_a_report_due(14, true);
    CHECK(iof_esp_idf_mqtt_check_in() == 0);
    make_a_report_due(15, false); /* joins the next report */
    check_in_when_ready = true;
    CHECK(puback());
    if (!check_in_when_ready) {
        CHECK(check_in_from_ready == 0);
        CHECK(puback());
    }
    check_in_when_ready = false;
    drain();
}

static int accept_signature(void *ctx, const uint8_t *key, const struct iof_part *parts,
                            size_t count, const uint8_t *signature)
{
    (void)ctx, (void)key, (void)parts, (void)count, (void)signature;
    return 0;
}

static bool own_transport_first;

static void test_task(void *arg)
{
    (void)arg;
    static struct iof_platform platform;
    static const uint8_t point[65] = {0x04};
    static const struct iof_key key = {1, point};
    struct iof_config config = {&platform, "d", "1.0.0", "r1", &key, 1};
    struct iof_linux *port = iof_linux_new(256, IOF_RETAINED_BYTES(IOF_FLAG_COUNT));

    changed = xSemaphoreCreateBinary();
    CHECK(port != NULL);
    platform = *iof_linux_platform(port);
    platform.verify_p256 = accept_signature;
    CHECK(iof_init(&config) == 0);
    if (own_transport_first) {
        a_started_freertos_transport_refuses_the_start();
        exit(failures != 0);
    }

    a_config_that_cannot_work_is_refused();
    no_memory_for_the_topics_refuses_the_start();
    it_starts_once(uxTaskPriorityGet(NULL) + 1);
    it_subscribes_on_connecting_and_sends_nothing_before_the_grant();
    a_puback_delivers_the_report_and_is_contact();
    a_flag_set_in_several_events_reaches_the_core();
    a_message_cut_short_or_with_a_gap_is_dropped();
    a_flag_set_too_large_is_dropped_whole();
    messages_on_other_topics_are_the_applications();
    another_clients_events_are_left_alone();
    a_disconnect_ends_the_wait_and_keeps_the_report();
    a_connection_lost_during_the_publish_is_a_failed_send();
    a_kept_session_is_not_subscribed_again();
    a_publish_the_client_refuses_leaves_the_report_pending();
    a_puback_before_publish_returns_counts();
    a_refused_puback_keeps_the_report();
    a_message_the_client_deletes_ends_the_wait();
    a_refusal_keeps_the_report();
    a_check_in_from_the_report_ready_callback_is_taken();
    another_messages_puback_during_the_publish_is_not_ours();
    its_own_puback_is_found_after_many_others();
    a_byte_in_an_mqtt_3_puback_is_no_refusal();
    a_connection_lost_before_the_publish_is_a_failed_send();

    printf(failures == 0 ? "esp_idf_mqtt_test: ok\n" : "esp_idf_mqtt_test: failed\n");
    exit(failures != 0);
}

int main(int argc, char **argv)
{
    own_transport_first = argc > 1 && strcmp(argv[1], "own-transport-first") == 0;
    (void)xTaskCreate(test_task, "test", 8192, NULL, 3, NULL);
    vTaskStartScheduler();
    return 2; /* the scheduler returns only without memory for its idle task */
}
