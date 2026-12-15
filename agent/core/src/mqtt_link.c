#include "iof/mqtt_link.h"

#include <string.h>

#define FLAG_SET_LEVEL "flag-set"
#define REFUSAL_LEVEL "refusal"
#define CHECK_IN_LEVEL "check-in"

static bool valid_root(const char *root)
{
    if (root == NULL || root[0] == '\0' || root[strlen(root) - 1] == '/' || root[0] == '/') {
        return false;
    }
    for (const char *p = root; *p != '\0'; p++) {
        if (*p == '+' || *p == '#' || (*p == '/' && p[1] == '/')) {
            return false;
        }
    }
    return true;
}

/* Of string.h, this file uses only memcmp, memcpy and strlen, which Rust firmware on bare
 * metal has without a C library (agent/rust/mqtt-link). */
static bool valid_device_id(const char *id)
{
    if (id == NULL || id[0] == '\0') {
        return false;
    }
    size_t len = strlen(id);

    if (len <= 2 && memcmp(id, "..", len) == 0) {
        return false;
    }
    for (size_t i = 0; i < len; i++) {
        if (id[i] == '/' || id[i] == '+' || id[i] == '#') {
            return false;
        }
    }
    return true;
}

static bool valid_config(const struct iof_mqtt_link_config *c)
{
    return c != NULL && c->publish != NULL && c->report_buf != NULL && c->report_cap != 0 &&
           c->topic_buf != NULL && (c->lock == NULL) == (c->unlock == NULL) &&
           valid_root(c->root) && valid_device_id(c->device_id) &&
           c->topic_cap >= IOF_MQTT_LINK_TOPICS_SIZE(strlen(c->root), strlen(c->device_id));
}

/* Writes `text` and then `end` at `*next`, and moves `*next` past them. */
static void put(char **next, const char *text, char end)
{
    size_t len = strlen(text);

    memcpy(*next, text, len);
    (*next)[len] = end;
    *next += len + 1;
}

/* Writes "root/id/level" at `*next`, moves `*next` past it and returns it. */
static const char *put_topic(char **next, const char *root, const char *id, const char *level)
{
    char *topic = *next;

    put(next, root, '/');
    put(next, id, '/');
    put(next, level, '\0');
    return topic;
}

int iof_mqtt_link_init(struct iof_mqtt_link *link, const struct iof_mqtt_link_config *config)
{
    if (!valid_config(config)) {
        return IOF_MQTT_LINK_ERR_CONFIG;
    }
    char *next = config->topic_buf;

    link->config = *config;
    link->flag_set_topic = put_topic(&next, config->root, config->device_id, FLAG_SET_LEVEL);
    link->refusal_topic = put_topic(&next, config->root, config->device_id, REFUSAL_LEVEL);
    link->check_in_topic = put_topic(&next, config->root, config->device_id, CHECK_IN_LEVEL);
    link->in_flight = false;
    return 0;
}

static void lock(struct iof_mqtt_link *link)
{
    if (link->config.lock != NULL) {
        link->config.lock(link->config.ctx);
    }
}

static void unlock(struct iof_mqtt_link *link)
{
    if (link->config.unlock != NULL) {
        link->config.unlock(link->config.ctx);
    }
}

const char *iof_mqtt_link_flag_set_topic(const struct iof_mqtt_link *link)
{
    return link->flag_set_topic;
}

const char *iof_mqtt_link_refusal_topic(const struct iof_mqtt_link *link)
{
    return link->refusal_topic;
}

static bool topic_is(const char *topic, size_t len, const char *expected)
{
    return expected != NULL && strlen(expected) == len && memcmp(topic, expected, len) == 0;
}

void iof_mqtt_link_gave_up(struct iof_mqtt_link *link)
{
    lock(link);
    link->in_flight = false;
    unlock(link);
}

int iof_mqtt_link_receive(struct iof_mqtt_link *link, const char *topic, size_t topic_len,
                          const uint8_t *payload, size_t len)
{
    if (topic_is(topic, topic_len, link->refusal_topic)) {
        iof_mqtt_link_gave_up(link);
        return 0;
    }
    if (!topic_is(topic, topic_len, link->flag_set_topic)) {
        return IOF_MQTT_LINK_ERR_TOPIC;
    }
    iof_core_contact();
    if (link->config.deliver != NULL) {
        return link->config.deliver(link->config.ctx, payload, len);
    }
    return iof_core_receive(payload, len);
}

/* The in-flight report got its PUBACK, or the client refused it. */
static void finish(struct iof_mqtt_link *link, bool delivered)
{
    lock(link);
    bool was_in_flight = link->in_flight;
    uint32_t sequence = link->in_flight_sequence;

    link->in_flight = false;
    unlock(link);
    if (was_in_flight && delivered) {
        iof_core_report_delivered(sequence);
    }
}

static int send_report(struct iof_mqtt_link *link, bool empty_when_none)
{
    const struct iof_mqtt_link_config *c = &link->config;

    if (link->check_in_topic == NULL) {
        return IOF_MQTT_LINK_ERR_CONFIG;
    }
    lock(link);
    if (link->in_flight) {
        unlock(link);
        return IOF_ERR_BUSY;
    }
    size_t len = 0;
    uint32_t sequence = 0;
    int rc = iof_core_report_take(c->report_buf, c->report_cap, &len, &sequence);

    if (rc == 0) {
        /* Recorded before the report leaves, so its acknowledgement finds it. */
        link->in_flight = true;
        link->in_flight_sequence = sequence;
    }
    unlock(link);

    if (rc == IOF_ERR_NO_REPORT && empty_when_none) {
        return c->publish(c->ctx, link->check_in_topic, NULL, 0) == 0 ? 0
                                                                      : IOF_MQTT_LINK_ERR_SEND;
    }
    if (rc == 0 && c->publish(c->ctx, link->check_in_topic, c->report_buf, len) != 0) {
        finish(link, false);
        return IOF_MQTT_LINK_ERR_SEND;
    }
    return rc;
}

int iof_mqtt_link_report_send(struct iof_mqtt_link *link)
{
    return send_report(link, false);
}

int iof_mqtt_link_check_in(struct iof_mqtt_link *link)
{
    return send_report(link, true);
}

void iof_mqtt_link_published(struct iof_mqtt_link *link)
{
    finish(link, true);
    iof_core_contact();
}
