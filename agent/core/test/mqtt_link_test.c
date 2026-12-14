/* The shared MQTT rules (design/transports.md, "Shared MQTT rules"; IOF-4, IOF-127),
 * against the real agent core on a platform with no operating system, with a fake MQTT
 * client. No threads library is linked. */
#include <string.h>

#include "check.h"
#include "flag_set_support.h"
#include "iof/core.h"
#include "iof/mqtt_link.h"

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag, (void)reason;
}

void iof_app_restart_pending(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag, (void)reason;
}

void iof_app_report_ready(void)
{
}

/* The platform: records in an array, every signature accepted, a clock the test sets. */
static struct {
    bool used;
    uint32_t id;
    uint8_t data[512];
    size_t len;
} records[64];
static uint32_t retained[IOF_RETAINED_BYTES(IOF_FLAG_COUNT) / 4];
static uint32_t uptime;

static int find(uint32_t id)
{
    for (size_t i = 0; i < sizeof records / sizeof records[0]; i++) {
        if (records[i].used && records[i].id == id)
            return (int)i;
    }
    return -1;
}

static int store_read(void *ctx, uint32_t id, void *buf, size_t cap, size_t *len)
{
    (void)ctx;
    int i = find(id);
    if (i < 0)
        return IOF_ERR_NOT_FOUND;
    if (records[i].len > cap)
        return -1;
    memcpy(buf, records[i].data, records[i].len);
    *len = records[i].len;
    return 0;
}

static int store_write(void *ctx, uint32_t id, const void *data, size_t len)
{
    (void)ctx;
    int i = find(id);
    for (size_t j = 0; i < 0 && j < sizeof records / sizeof records[0]; j++) {
        if (!records[j].used)
            i = (int)j;
    }
    if (i < 0 || len > sizeof records[i].data)
        return -1;
    records[i].used = true;
    records[i].id = id;
    memcpy(records[i].data, data, len);
    records[i].len = len;
    return 0;
}

static int store_delete(void *ctx, uint32_t id)
{
    (void)ctx;
    int i = find(id);
    if (i >= 0)
        records[i].used = false;
    return 0;
}

static int accept_signature(void *ctx, const uint8_t *key, const struct iof_part *parts,
                            size_t count, const uint8_t *signature)
{
    (void)ctx, (void)key, (void)parts, (void)count, (void)signature;
    return 0;
}

static bool no_crash(void *ctx)
{
    (void)ctx;
    return false;
}

static void nothing(void *ctx)
{
    (void)ctx;
}

static uint32_t uptime_s(void *ctx)
{
    (void)ctx;
    return uptime;
}

static const struct iof_platform platform = {
    .store_read = store_read,
    .store_write = store_write,
    .store_delete = store_delete,
    .store_record_max = 512,
    .verify_p256 = accept_signature,
    .retained = retained,
    .retained_len = sizeof retained,
    .reset_was_crash = no_crash,
    .reset_handled = nothing,
    .uptime_s = uptime_s,
    .lock = nothing,
    .unlock = nothing,
};

/* The fake client, and the context every function of the config is handed. */
static struct client {
    unsigned published;
    char topic[64];
    uint8_t payload[512];
    size_t len;
    int result;      /* what publish returns */
    bool ack_inside; /* the broker acknowledges before publish returns */
    int lock_depth;
    unsigned locks;
    int depth_at_publish;
    unsigned delivered;
    uint8_t set[256];
    size_t set_len;
} client;

static struct iof_mqtt_link link;
static uint8_t report_buf[512];
/* "fleet/iof" and "d": 3 * (9 + 1) + 32. */
static char topic_buf[62];

static int fake_publish(void *ctx, const char *topic, const uint8_t *payload, size_t len)
{
    struct client *c = ctx;
    if (c->result != 0)
        return c->result;
    c->published++;
    c->depth_at_publish = c->lock_depth;
    snprintf(c->topic, sizeof c->topic, "%s", topic);
    if (len > 0)
        memcpy(c->payload, payload, len);
    c->len = len;
    if (c->ack_inside)
        iof_mqtt_link_published(&link);
    return 0;
}

static void fake_lock(void *ctx)
{
    struct client *c = ctx;
    c->lock_depth++;
    c->locks++;
}

static void fake_unlock(void *ctx)
{
    ((struct client *)ctx)->lock_depth--;
}

static int fake_deliver(void *ctx, const uint8_t *message, size_t len)
{
    struct client *c = ctx;
    c->delivered++;
    c->set_len = len < sizeof c->set ? len : sizeof c->set;
    memcpy(c->set, message, c->set_len);
    return 42;
}

static struct iof_mqtt_link_config config(void)
{
    struct iof_mqtt_link_config c = {
        .publish = fake_publish,
        .root = "fleet/iof",
        .device_id = "d",
        .report_buf = report_buf,
        .report_cap = sizeof report_buf,
        .topic_buf = topic_buf,
        .topic_cap = sizeof topic_buf,
        .ctx = &client,
    };
    return c;
}

/* The agent on an empty store, with a full report pending, and no link yet. */
static void new_device(void)
{
    static const uint8_t point[65] = {0x04};
    static const struct iof_key key_1 = {1, point};
    struct iof_config agent = {&platform, "d", "1.0.0", "r1", &key_1, 1};

    memset(records, 0, sizeof records);
    memset(retained, 0, sizeof retained);
    uptime = 0;
    CHECK(iof_init(&agent) == 0);
    memset(&client, 0, sizeof client);
    memset(&link, 0, sizeof link);
}

static void start(void)
{
    new_device();
    struct iof_mqtt_link_config c = config();
    CHECK(iof_mqtt_link_init(&link, &c) == 0);
}

/* Set 10 for device "d", which lists new-filter, wrapped as a signed message. */
static size_t flag_set_10(uint8_t *message)
{
    static const uint8_t payload[] = {
        0xa5, 0x00, 0x82, 0x01, 0x00, 0x01, 0x61, 0x64, 0x02, 0x0a, 0x03, 0x81,
        0xa1, 0x00, 0x6a, 'n',  'e',  'w',  '-',  'f',  'i',  'l',  't',  'e',
        'r',  0x04, 0x80};
    return cose_wrap(message, esp256_kid_1, sizeof esp256_kid_1, payload, sizeof payload);
}

static int receive(const char *topic, const uint8_t *payload, size_t len)
{
    return iof_mqtt_link_receive(&link, topic, strlen(topic), payload, len);
}

static void topics_follow_the_root_and_device_id(void)
{
    start();
    CHECK(strcmp(iof_mqtt_link_flag_set_topic(&link), "fleet/iof/d/flag-set") == 0);
    CHECK(strcmp(iof_mqtt_link_refusal_topic(&link), "fleet/iof/d/refusal") == 0);
    CHECK(iof_mqtt_link_report_send(&link) == 0);
    CHECK(strcmp(client.topic, "fleet/iof/d/check-in") == 0);
    CHECK(IOF_MQTT_LINK_TOPICS_SIZE(9, 1) == 62);
}

static void a_config_the_link_cannot_run_on_is_refused(void)
{
    new_device();
    struct iof_mqtt_link_config c;
    const char *roots[] = {NULL, "", "/iof", "iof/", "a//b", "a/+", "a/#"};
    for (size_t i = 0; i < sizeof roots / sizeof roots[0]; i++) {
        c = config();
        c.root = roots[i];
        CHECK(iof_mqtt_link_init(&link, &c) == IOF_MQTT_LINK_ERR_CONFIG);
    }
    const char *ids[] = {NULL, "", ".", "..", "a/b", "a+", "#"};
    for (size_t i = 0; i < sizeof ids / sizeof ids[0]; i++) {
        c = config();
        c.device_id = ids[i];
        CHECK(iof_mqtt_link_init(&link, &c) == IOF_MQTT_LINK_ERR_CONFIG);
    }
    CHECK(iof_mqtt_link_init(&link, NULL) == IOF_MQTT_LINK_ERR_CONFIG);
    c = config();
    c.publish = NULL;
    CHECK(iof_mqtt_link_init(&link, &c) == IOF_MQTT_LINK_ERR_CONFIG);
    c = config();
    c.report_buf = NULL;
    CHECK(iof_mqtt_link_init(&link, &c) == IOF_MQTT_LINK_ERR_CONFIG);
    c = config();
    c.report_cap = 0;
    CHECK(iof_mqtt_link_init(&link, &c) == IOF_MQTT_LINK_ERR_CONFIG);
    c = config();
    c.topic_buf = NULL;
    CHECK(iof_mqtt_link_init(&link, &c) == IOF_MQTT_LINK_ERR_CONFIG);
    c = config();
    c.topic_cap = sizeof topic_buf - 1;
    CHECK(iof_mqtt_link_init(&link, &c) == IOF_MQTT_LINK_ERR_CONFIG);
    c = config();
    c.lock = fake_lock;
    CHECK(iof_mqtt_link_init(&link, &c) == IOF_MQTT_LINK_ERR_CONFIG);
    c = config();
    c.unlock = fake_unlock;
    CHECK(iof_mqtt_link_init(&link, &c) == IOF_MQTT_LINK_ERR_CONFIG);
}

static void a_refused_config_leaves_a_started_link_as_it_was(void)
{
    start();
    struct iof_mqtt_link_config c = config();
    c.root = "other";
    c.publish = NULL;
    CHECK(iof_mqtt_link_init(&link, &c) == IOF_MQTT_LINK_ERR_CONFIG);
    CHECK(strcmp(iof_mqtt_link_flag_set_topic(&link), "fleet/iof/d/flag-set") == 0);
    CHECK(iof_mqtt_link_report_send(&link) == 0);
}

static void a_link_not_started_does_nothing(void)
{
    new_device();
    uint8_t message[256];
    size_t n = flag_set_10(message);
    CHECK(iof_mqtt_link_flag_set_topic(&link) == NULL);
    CHECK(iof_mqtt_link_refusal_topic(&link) == NULL);
    CHECK(iof_mqtt_link_report_send(&link) == IOF_MQTT_LINK_ERR_CONFIG);
    CHECK(iof_mqtt_link_check_in(&link) == IOF_MQTT_LINK_ERR_CONFIG);
    CHECK(receive("fleet/iof/d/flag-set", message, n) == IOF_MQTT_LINK_ERR_TOPIC);
    iof_mqtt_link_published(&link);
    iof_mqtt_link_gave_up(&link);
    CHECK(client.published == 0);
}

static void one_report_is_in_flight_until_its_puback_delivers_it(void)
{
    start();
    CHECK(iof_mqtt_link_report_send(&link) == 0);
    CHECK(client.published == 1);
    CHECK(client.len > 0);
    CHECK(iof_mqtt_link_report_send(&link) == IOF_ERR_BUSY);
    CHECK(iof_mqtt_link_check_in(&link) == IOF_ERR_BUSY);
    CHECK(client.published == 1);
    iof_mqtt_link_published(&link);
    CHECK(iof_mqtt_link_report_send(&link) == IOF_ERR_NO_REPORT);
    CHECK(client.published == 1);
}

static void an_acknowledgement_inside_publish_is_found(void)
{
    start();
    client.ack_inside = true;
    CHECK(iof_mqtt_link_report_send(&link) == 0);
    CHECK(iof_mqtt_link_report_send(&link) == IOF_ERR_NO_REPORT);
}

static void a_publish_the_client_refuses_leaves_the_report_pending(void)
{
    start();
    client.result = -1;
    CHECK(iof_mqtt_link_report_send(&link) == IOF_MQTT_LINK_ERR_SEND);
    client.result = 0;
    CHECK(iof_mqtt_link_report_send(&link) == 0);
    CHECK(client.published == 1);
}

static void a_refusal_from_the_connector_lets_the_report_go_again(void)
{
    start();
    CHECK(iof_mqtt_link_report_send(&link) == 0);
    CHECK(receive("fleet/iof/d/refusal", NULL, 0) == 0);
    CHECK(iof_mqtt_link_report_send(&link) == 0);
    CHECK(client.published == 2);
}

static void giving_up_ends_the_wait_and_keeps_the_report(void)
{
    start();
    CHECK(iof_mqtt_link_report_send(&link) == 0);
    iof_mqtt_link_gave_up(&link);
    /* A PUBACK after that delivers nothing: the report goes again. */
    iof_mqtt_link_published(&link);
    CHECK(iof_mqtt_link_report_send(&link) == 0);
    CHECK(client.published == 2);
    CHECK(client.len > 0);
}

static void a_report_too_large_for_the_buffer_stays_pending(void)
{
    new_device();
    struct iof_mqtt_link_config c = config();
    c.report_cap = 1;
    CHECK(iof_mqtt_link_init(&link, &c) == 0);
    CHECK(iof_mqtt_link_report_send(&link) == IOF_ERR_TOO_SMALL);
    CHECK(client.published == 0);
    c = config();
    CHECK(iof_mqtt_link_init(&link, &c) == 0);
    CHECK(iof_mqtt_link_report_send(&link) == 0);
}

static void an_empty_check_in_goes_only_when_asked(void)
{
    start();
    CHECK(iof_mqtt_link_check_in(&link) == 0);
    CHECK(client.len > 0);
    iof_mqtt_link_published(&link);
    CHECK(iof_mqtt_link_report_send(&link) == IOF_ERR_NO_REPORT);
    CHECK(client.published == 1);
    CHECK(iof_mqtt_link_check_in(&link) == 0);
    CHECK(client.published == 2);
    CHECK(client.len == 0);
    CHECK(strcmp(client.topic, "fleet/iof/d/check-in") == 0);
    client.result = -1;
    CHECK(iof_mqtt_link_check_in(&link) == IOF_MQTT_LINK_ERR_SEND);
}

static void a_flag_set_with_no_deliver_goes_to_the_core(void)
{
    start();
    uint8_t message[256];
    size_t n = flag_set_10(message);
    CHECK(receive("fleet/iof/d/flag-set", message, n) == 0);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    const uint8_t garbage[] = {0x01, 0x02};
    int rc = receive("fleet/iof/d/flag-set", garbage, sizeof garbage);
    CHECK(rc >= 1 && rc <= 6);
}

static void a_flag_set_goes_to_deliver_when_there_is_one(void)
{
    new_device();
    struct iof_mqtt_link_config c = config();
    c.deliver = fake_deliver;
    CHECK(iof_mqtt_link_init(&link, &c) == 0);
    uint8_t message[256];
    size_t n = flag_set_10(message);
    CHECK(receive("fleet/iof/d/flag-set", message, n) == 42);
    CHECK(client.delivered == 1);
    CHECK(client.set_len == n);
    CHECK(memcmp(client.set, message, n) == 0);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
}

static void another_topic_is_not_the_agents(void)
{
    start();
    uint8_t message[256];
    size_t n = flag_set_10(message);
    CHECK(receive("fleet/iof/other/flag-set", message, n) == IOF_MQTT_LINK_ERR_TOPIC);
    CHECK(receive("fleet/iof/d/flag-set/x", message, n) == IOF_MQTT_LINK_ERR_TOPIC);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    /* A topic the client did not end in a NUL: only its length counts. */
    CHECK(iof_mqtt_link_receive(&link, "fleet/iof/d/flag-setXX", 20, message, n) == 0);
}

/* The contact limit of this build is 60 seconds: a flag on trial that was read reverts
 * once that passes, unless the server was reached in between. */
static void on_trial_then_contact_after_40_seconds(void (*contact)(void))
{
    start();
    uint8_t message[256];
    size_t n = flag_set_10(message);
    CHECK(iof_core_receive(message, n) == 0);
    CHECK(iof_mqtt_link_report_send(&link) == 0);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    uptime = 40;
    iof_core_tick();
    if (contact != NULL)
        contact();
    uptime = 80;
    iof_core_tick();
}

static void puback(void)
{
    iof_mqtt_link_published(&link);
}

static void a_delivered_set(void)
{
    uint8_t message[256];
    size_t n = flag_set_10(message);
    CHECK(receive("fleet/iof/d/flag-set", message, n) == 0);
}

static void a_puback_and_a_flag_set_are_server_contact(void)
{
    on_trial_then_contact_after_40_seconds(NULL);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    on_trial_then_contact_after_40_seconds(puback);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    on_trial_then_contact_after_40_seconds(a_delivered_set);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
}

static void a_lock_is_taken_and_released_and_not_held_while_publishing(void)
{
    new_device();
    struct iof_mqtt_link_config c = config();
    c.lock = fake_lock;
    c.unlock = fake_unlock;
    CHECK(iof_mqtt_link_init(&link, &c) == 0);
    client.ack_inside = true;
    CHECK(iof_mqtt_link_report_send(&link) == 0);
    CHECK(client.depth_at_publish == 0);
    CHECK(iof_mqtt_link_report_send(&link) == IOF_ERR_NO_REPORT);
    CHECK(receive("fleet/iof/d/refusal", NULL, 0) == 0);
    iof_mqtt_link_gave_up(&link);
    CHECK(client.locks > 0);
    CHECK(client.lock_depth == 0);
}

int main(void)
{
    topics_follow_the_root_and_device_id();
    a_config_the_link_cannot_run_on_is_refused();
    a_refused_config_leaves_a_started_link_as_it_was();
    a_link_not_started_does_nothing();
    one_report_is_in_flight_until_its_puback_delivers_it();
    an_acknowledgement_inside_publish_is_found();
    a_publish_the_client_refuses_leaves_the_report_pending();
    a_refusal_from_the_connector_lets_the_report_go_again();
    giving_up_ends_the_wait_and_keeps_the_report();
    a_report_too_large_for_the_buffer_stays_pending();
    an_empty_check_in_goes_only_when_asked();
    a_flag_set_with_no_deliver_goes_to_the_core();
    a_flag_set_goes_to_deliver_when_there_is_one();
    another_topic_is_not_the_agents();
    a_puback_and_a_flag_set_are_server_contact();
    a_lock_is_taken_and_released_and_not_held_while_publishing();
    if (failures != 0) {
        printf("%d checks failed\n", failures);
        return 1;
    }
    printf("ok\n");
    return 0;
}
