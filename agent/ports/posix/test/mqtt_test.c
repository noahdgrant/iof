/* The MQTT transport on the POSIX port, with a fake MQTT client and the real agent core
 * (design/posix.md, Transports; IOF-62, IOF-138, IOF-19, IOF-101). The fake records what
 * the transport publishes; the test plays the broker and the connector. */
#define _GNU_SOURCE
#include <dirent.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "check.h"
#include "flag_set_support.h"
#include "iof/core.h"
#include "iof/mqtt.h"
#include "iof/posix_port.h"

#ifndef IOF_TEST_HOOKS_ELSEWHERE /* app_hooks.c, in the NuttX image */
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
#endif

static int accept_signature(void *ctx, const uint8_t *key, const struct iof_part *parts,
                            size_t count, const uint8_t *signature)
{
    (void)ctx, (void)key, (void)parts, (void)count, (void)signature;
    return 0;
}

/* The fake client. */
static struct {
    unsigned published;
    char topic[128];
    uint8_t payload[512];
    size_t len;
    int result;       /* what publish returns */
    bool ack_inside;  /* the broker acknowledges before publish returns */
    bool restart_inside; /* the transport starts again, twice, before publish reads */
} client;

static void restart_twice(void);

static int fake_publish(void *ctx, const char *topic, const uint8_t *payload, size_t len)
{
    (void)ctx;
    if (client.result != 0)
        return client.result;
    if (client.restart_inside)
        restart_twice();
    client.published++;
    snprintf(client.topic, sizeof client.topic, "%s", topic);
    memcpy(client.payload, payload, len);
    client.len = len;
    if (client.ack_inside)
        iof_mqtt_published();
    return 0;
}

static uint8_t report_buf[512];
static struct iof_mqtt_config mqtt_config = {fake_publish, NULL, "fleet/iof", "d", report_buf,
                                             sizeof report_buf};

/* The second start allocates what the first one freed, if it did. */
static void restart_twice(void)
{
    struct iof_mqtt_config other = mqtt_config;
    other.root = "other/iof";
    CHECK(iof_mqtt_init(&other) == 0);
    CHECK(iof_mqtt_init(&other) == 0);
}

static char dir[256], state_dir[272], retained_path[272];
static struct iof_platform platform;
static const uint8_t point[65] = {0x04};
static const struct iof_key key_1 = {1, point};

static struct iof_posix *start(void)
{
    const char *tmp = getenv("TMPDIR");
    snprintf(dir, sizeof dir, "%s/iof-mqtt-XXXXXX", tmp != NULL && tmp[0] != '\0' ? tmp : "/tmp");
    CHECK(mkdtemp(dir) != NULL);
    snprintf(state_dir, sizeof state_dir, "%s/state", dir);
    snprintf(retained_path, sizeof retained_path, "%s/retained", dir);
    struct iof_posix_config c = {
        .state_dir = state_dir,
        .retained_path = retained_path,
        .record_max = 512,
        .retained_len = IOF_RETAINED_BYTES(IOF_FLAG_COUNT),
        .unknown_reboot = IOF_POSIX_UNKNOWN_IS_POWER_CUT,
    };
    struct iof_posix *port = iof_posix_open(&c);
    CHECK(port != NULL);
    platform = *iof_posix_platform(port);
    platform.verify_p256 = accept_signature;
    struct iof_config config = {&platform, "d", "1.0.0", "r1", &key_1, 1};
    CHECK(iof_init(&config) == 0);
    memset(&client, 0, sizeof client);
    CHECK(iof_mqtt_init(&mqtt_config) == 0);
    return port;
}

/* Not system("rm -rf"): the NuttX image has no shell command for it. */
static void remove_dir(void)
{
    DIR *d = opendir(state_dir);
    struct dirent *e;
    while (d != NULL && (e = readdir(d)) != NULL) {
        char path[600];
        snprintf(path, sizeof path, "%s/%s", state_dir, e->d_name);
        unlink(path);
    }
    if (d != NULL)
        closedir(d);
    rmdir(state_dir);
    unlink(retained_path);
    CHECK(rmdir(dir) == 0);
}

static void stop(struct iof_posix *port)
{
    iof_mqtt_close();
    iof_posix_free(port);
    remove_dir();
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
    return iof_mqtt_receive(topic, strlen(topic), payload, len);
}

static void topics_follow_the_root_and_device_id(void)
{
    struct iof_posix *port = start();
    CHECK(strcmp(iof_mqtt_flag_set_topic(), "fleet/iof/d/flag-set") == 0);
    CHECK(strcmp(iof_mqtt_refusal_topic(), "fleet/iof/d/refusal") == 0);
    stop(port);
    CHECK(iof_mqtt_flag_set_topic() == NULL);
}

static void a_root_or_id_that_cannot_be_a_topic_is_refused(void)
{
    struct iof_mqtt_config c = mqtt_config;
    const char *roots[] = {NULL, "", "/iof", "iof/", "a//b", "a/+", "a/#"};
    for (size_t i = 0; i < sizeof roots / sizeof roots[0]; i++) {
        c.root = roots[i];
        CHECK(iof_mqtt_init(&c) == IOF_MQTT_ERR_CONFIG);
    }
    c = mqtt_config;
    const char *ids[] = {NULL, "", ".", "..", "a/b", "a+", "#"};
    for (size_t i = 0; i < sizeof ids / sizeof ids[0]; i++) {
        c.device_id = ids[i];
        CHECK(iof_mqtt_init(&c) == IOF_MQTT_ERR_CONFIG);
    }
    c = mqtt_config;
    c.publish = NULL;
    CHECK(iof_mqtt_init(&c) == IOF_MQTT_ERR_CONFIG);
    c = mqtt_config;
    c.report_cap = 0;
    CHECK(iof_mqtt_init(&c) == IOF_MQTT_ERR_CONFIG);
    CHECK(iof_mqtt_report_send() == IOF_MQTT_ERR_CONFIG);
}

static void a_flag_set_on_its_topic_reaches_the_core(void)
{
    struct iof_posix *port = start();
    uint8_t message[256];
    size_t n = flag_set_10(message);
    CHECK(receive("fleet/iof/d/flag-set", message, n) == 0);
    CHECK(iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    stop(port);
}

static void a_refused_flag_set_gives_the_core_reason(void)
{
    struct iof_posix *port = start();
    const uint8_t garbage[] = {0x01, 0x02};
    int rc = receive("fleet/iof/d/flag-set", garbage, sizeof garbage);
    CHECK(rc >= 1 && rc <= 6);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    stop(port);
}

static void another_topic_is_not_the_agents(void)
{
    struct iof_posix *port = start();
    uint8_t message[256];
    size_t n = flag_set_10(message);
    CHECK(receive("fleet/iof/other/flag-set", message, n) == IOF_MQTT_ERR_TOPIC);
    CHECK(receive("fleet/iof/d/flag-set/x", message, n) == IOF_MQTT_ERR_TOPIC);
    CHECK(!iof_flag_is_on(IOF_FLAG_NEW_FILTER));
    /* A topic the client did not end in a NUL: only its length counts. */
    CHECK(iof_mqtt_receive("fleet/iof/d/flag-setXX", 20, message, n) == 0);
    stop(port);
}

static void nothing_to_report_sends_nothing(void)
{
    struct iof_posix *port = start();
    /* The first report is a full one; deliver it, so none is pending. */
    CHECK(iof_mqtt_report_send() == 0);
    iof_mqtt_published();
    unsigned before = client.published;
    CHECK(iof_mqtt_report_send() == IOF_ERR_NO_REPORT);
    CHECK(client.published == before);
    stop(port);
}

static void a_report_goes_out_as_a_check_in_until_acknowledged(void)
{
    struct iof_posix *port = start();
    CHECK(iof_mqtt_report_send() == 0);
    CHECK(client.published == 1);
    CHECK(strcmp(client.topic, "fleet/iof/d/check-in") == 0);
    CHECK(client.len > 0);
    CHECK(iof_mqtt_report_send() == IOF_MQTT_ERR_BUSY);
    CHECK(client.published == 1);
    iof_mqtt_published();
    CHECK(iof_mqtt_report_send() == IOF_ERR_NO_REPORT);
    stop(port);
}

static void an_acknowledgement_inside_publish_is_found(void)
{
    struct iof_posix *port = start();
    client.ack_inside = true;
    CHECK(iof_mqtt_report_send() == 0);
    CHECK(iof_mqtt_report_send() == IOF_ERR_NO_REPORT);
    stop(port);
}

static void a_refused_publish_leaves_the_report_pending(void)
{
    struct iof_posix *port = start();
    client.result = -1;
    CHECK(iof_mqtt_report_send() == IOF_MQTT_ERR_SEND);
    CHECK(client.published == 0);
    client.result = 0;
    CHECK(iof_mqtt_report_send() == 0);
    CHECK(client.published == 1);
    stop(port);
}

static void a_refusal_from_the_connector_lets_the_report_go_again(void)
{
    struct iof_posix *port = start();
    CHECK(iof_mqtt_report_send() == 0);
    CHECK(receive("fleet/iof/d/refusal", NULL, 0) == 0);
    CHECK(iof_mqtt_report_send() == 0);
    CHECK(client.published == 2);
    /* A late PUBACK of the first send still ends the report in flight: only one is. */
    iof_mqtt_published();
    CHECK(iof_mqtt_report_send() == IOF_ERR_NO_REPORT);
    stop(port);
}

static void a_report_too_large_for_the_buffer_stays_pending(void)
{
    struct iof_posix *port = start();
    struct iof_mqtt_config c = mqtt_config;
    uint8_t tiny[1];
    c.report_buf = tiny;
    c.report_cap = sizeof tiny;
    CHECK(iof_mqtt_init(&c) == 0);
    CHECK(iof_mqtt_report_send() == IOF_ERR_TOO_SMALL);
    CHECK(client.published == 0);
    CHECK(iof_mqtt_init(&mqtt_config) == 0);
    CHECK(iof_mqtt_report_send() == 0);
    stop(port);
}

static void a_check_in_with_nothing_to_report_is_empty(void)
{
    struct iof_posix *port = start();
    CHECK(iof_mqtt_report_send() == 0);
    iof_mqtt_published();
    CHECK(iof_mqtt_check_in() == 0);
    CHECK(client.published == 2);
    CHECK(strcmp(client.topic, "fleet/iof/d/check-in") == 0);
    CHECK(client.len == 0);
    client.result = -1;
    CHECK(iof_mqtt_check_in() == IOF_MQTT_ERR_SEND);
    stop(port);
}

static void a_check_in_with_a_report_carries_it(void)
{
    struct iof_posix *port = start();
    CHECK(iof_mqtt_check_in() == 0);
    CHECK(client.len > 0);
    CHECK(iof_mqtt_check_in() == IOF_MQTT_ERR_BUSY);
    stop(port);
}

static void a_restart_while_publishing_leaves_the_topic_being_published(void)
{
    struct iof_posix *port = start();
    client.restart_inside = true;
    CHECK(iof_mqtt_check_in() == 0);
    CHECK(strcmp(client.topic, "fleet/iof/d/check-in") == 0);
    CHECK(strcmp(iof_mqtt_flag_set_topic(), "other/iof/d/flag-set") == 0);
    stop(port);
}

int main(void)
{
    topics_follow_the_root_and_device_id();
    a_root_or_id_that_cannot_be_a_topic_is_refused();
    a_flag_set_on_its_topic_reaches_the_core();
    a_refused_flag_set_gives_the_core_reason();
    another_topic_is_not_the_agents();
    nothing_to_report_sends_nothing();
    a_report_goes_out_as_a_check_in_until_acknowledged();
    an_acknowledgement_inside_publish_is_found();
    a_refused_publish_leaves_the_report_pending();
    a_refusal_from_the_connector_lets_the_report_go_again();
    a_report_too_large_for_the_buffer_stays_pending();
    a_check_in_with_nothing_to_report_is_empty();
    a_check_in_with_a_report_carries_it();
    a_restart_while_publishing_leaves_the_topic_being_published();
    if (failures != 0) {
        printf("%d checks failed\n", failures);
        return 1;
    }
    printf("ok\n");
    return 0;
}
