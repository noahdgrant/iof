#define _POSIX_C_SOURCE 200809L /* strdup, in C99 mode */
/* The MQTT transport for the POSIX platform layer (design: posix v1, Transports). */
#include "iof/mqtt.h"

#include <pthread.h>
#include <stdbool.h>
#include <stdlib.h>
#include <string.h>

#include "iof/core.h"

#define FLAG_SET_LEVEL "flag-set"
#define REFUSAL_LEVEL "refusal"
#define CHECK_IN_LEVEL "check-in"

static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static struct iof_mqtt_config config;
static char *flag_set_topic, *refusal_topic, *check_in_topic;
/* A report published and not yet acknowledged, and its sequence number. */
static bool in_flight;
static uint32_t in_flight_sequence;

static bool valid_root(const char *root)
{
    if (root == NULL || root[0] == '\0' || root[strlen(root) - 1] == '/' || root[0] == '/')
        return false;
    for (const char *p = root; *p != '\0'; p++) {
        if (*p == '+' || *p == '#' || (*p == '/' && p[1] == '/'))
            return false;
    }
    return true;
}

static bool valid_device_id(const char *id)
{
    if (id == NULL || id[0] == '\0' || strcmp(id, ".") == 0 || strcmp(id, "..") == 0)
        return false;
    return strpbrk(id, "/+#") == NULL;
}

static char *make_topic(const char *root, const char *id, const char *level)
{
    size_t n = strlen(root) + strlen(id) + strlen(level) + 3;
    char *topic = malloc(n);
    if (topic != NULL) {
        strcpy(topic, root);
        strcat(topic, "/");
        strcat(topic, id);
        strcat(topic, "/");
        strcat(topic, level);
    }
    return topic;
}

static void free_topics(void)
{
    free(flag_set_topic);
    free(refusal_topic);
    free(check_in_topic);
    flag_set_topic = refusal_topic = check_in_topic = NULL;
}

int iof_mqtt_init(const struct iof_mqtt_config *c)
{
    if (c == NULL || c->publish == NULL || c->report_buf == NULL || c->report_cap == 0 ||
        !valid_root(c->root) || !valid_device_id(c->device_id))
        return IOF_MQTT_ERR_CONFIG;
    pthread_mutex_lock(&lock);
    free_topics();
    config = *c;
    flag_set_topic = make_topic(c->root, c->device_id, FLAG_SET_LEVEL);
    refusal_topic = make_topic(c->root, c->device_id, REFUSAL_LEVEL);
    check_in_topic = make_topic(c->root, c->device_id, CHECK_IN_LEVEL);
    in_flight = false;
    int rc = 0;
    if (flag_set_topic == NULL || refusal_topic == NULL || check_in_topic == NULL) {
        free_topics();
        rc = IOF_MQTT_ERR_MEMORY;
    }
    pthread_mutex_unlock(&lock);
    return rc;
}

void iof_mqtt_close(void)
{
    pthread_mutex_lock(&lock);
    free_topics();
    in_flight = false;
    pthread_mutex_unlock(&lock);
}

const char *iof_mqtt_flag_set_topic(void)
{
    return flag_set_topic;
}

const char *iof_mqtt_refusal_topic(void)
{
    return refusal_topic;
}

static bool topic_is(const char *topic, size_t len, const char *expected)
{
    return expected != NULL && strlen(expected) == len && memcmp(topic, expected, len) == 0;
}

int iof_mqtt_receive(const char *topic, size_t topic_len, const uint8_t *payload, size_t len)
{
    pthread_mutex_lock(&lock);
    bool is_set = topic_is(topic, topic_len, flag_set_topic);
    bool is_refusal = topic_is(topic, topic_len, refusal_topic);
    if (is_refusal)
        in_flight = false;
    pthread_mutex_unlock(&lock);

    if (is_refusal)
        return 0;
    if (!is_set)
        return IOF_MQTT_ERR_TOPIC;
    iof_core_contact();
    return iof_core_receive(payload, len);
}

/* The in-flight report got its answer; `delivered` says whether it was acknowledged. */
static void finish(bool delivered)
{
    pthread_mutex_lock(&lock);
    bool was_in_flight = in_flight;
    uint32_t sequence = in_flight_sequence;
    in_flight = false;
    pthread_mutex_unlock(&lock);
    if (was_in_flight && delivered)
        iof_core_report_delivered(sequence);
}

static int send_report(bool empty_when_none)
{
    pthread_mutex_lock(&lock);
    if (in_flight || check_in_topic == NULL) {
        bool unstarted = check_in_topic == NULL;
        pthread_mutex_unlock(&lock);
        return unstarted ? IOF_MQTT_ERR_CONFIG : IOF_MQTT_ERR_BUSY;
    }
    struct iof_mqtt_config c = config;
    char *topic = strdup(check_in_topic);
    if (topic == NULL) {
        pthread_mutex_unlock(&lock);
        return IOF_MQTT_ERR_MEMORY;
    }
    size_t len = 0;
    uint32_t sequence = 0;
    int rc = iof_core_report_take(c.report_buf, c.report_cap, &len, &sequence);
    if (rc == 0) {
        /* Recorded before the report leaves, so its acknowledgement finds it. */
        in_flight = true;
        in_flight_sequence = sequence;
    }
    pthread_mutex_unlock(&lock);

    if (rc == IOF_ERR_NO_REPORT && empty_when_none)
        rc = c.publish(c.ctx, topic, NULL, 0) == 0 ? 0 : IOF_MQTT_ERR_SEND;
    else if (rc == 0 && c.publish(c.ctx, topic, c.report_buf, len) != 0) {
        finish(false);
        rc = IOF_MQTT_ERR_SEND;
    }
    free(topic);
    return rc;
}

int iof_mqtt_report_send(void)
{
    return send_report(false);
}

int iof_mqtt_check_in(void)
{
    return send_report(true);
}

void iof_mqtt_published(void)
{
    finish(true);
    iof_core_contact();
}
