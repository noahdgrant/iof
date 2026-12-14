/* The MQTT transport for the POSIX platform layer (design/posix.md, Transports): the
 * shared rules of iof/mqtt_link.h, with a topic buffer from the heap and a pthread mutex. */
#include "iof/mqtt.h"

#include <pthread.h>
#include <stdlib.h>
#include <string.h>

#include "iof/mqtt_link.h"

/* One start of the transport. A call holds it while it runs, so that a close or a new
 * start made meanwhile does not free the topics the client is publishing on. */
struct transport {
    struct iof_mqtt_link link;
    unsigned calls;
    char topics[];
};

static pthread_mutex_t mutex = PTHREAD_MUTEX_INITIALIZER;
static struct transport *current;
/* What a call runs on when there is no start: a link that does nothing. */
static struct transport stopped;

static void lock(void *ctx)
{
    (void)ctx;
    pthread_mutex_lock(&mutex);
}

static void unlock(void *ctx)
{
    (void)ctx;
    pthread_mutex_unlock(&mutex);
}

static struct transport *acquire(void)
{
    pthread_mutex_lock(&mutex);
    struct transport *t = current != NULL ? current : &stopped;
    t->calls++;
    pthread_mutex_unlock(&mutex);
    return t;
}

static void release(struct transport *t)
{
    pthread_mutex_lock(&mutex);
    if (--t->calls == 0 && t != current && t != &stopped)
        free(t);
    pthread_mutex_unlock(&mutex);
}

static void replace(struct transport *t)
{
    pthread_mutex_lock(&mutex);
    if (current != NULL && current->calls == 0)
        free(current);
    current = t;
    pthread_mutex_unlock(&mutex);
}

int iof_mqtt_init(const struct iof_mqtt_config *config)
{
    if (config == NULL || config->root == NULL || config->device_id == NULL)
        return IOF_MQTT_ERR_CONFIG;
    size_t topics = IOF_MQTT_LINK_TOPICS_SIZE(strlen(config->root), strlen(config->device_id));
    struct transport *t = calloc(1, sizeof *t + topics);
    if (t == NULL)
        return IOF_MQTT_ERR_MEMORY;
    struct iof_mqtt_link_config c = {
        .publish = config->publish,
        .root = config->root,
        .device_id = config->device_id,
        .report_buf = config->report_buf,
        .report_cap = config->report_cap,
        .topic_buf = t->topics,
        .topic_cap = topics,
        .lock = lock,
        .unlock = unlock,
        .ctx = config->ctx,
    };
    if (iof_mqtt_link_init(&t->link, &c) != 0) {
        free(t);
        return IOF_MQTT_ERR_CONFIG;
    }
    replace(t);
    return 0;
}

void iof_mqtt_close(void)
{
    replace(NULL);
}

const char *iof_mqtt_flag_set_topic(void)
{
    struct transport *t = acquire();
    const char *topic = iof_mqtt_link_flag_set_topic(&t->link);
    release(t);
    return topic;
}

const char *iof_mqtt_refusal_topic(void)
{
    struct transport *t = acquire();
    const char *topic = iof_mqtt_link_refusal_topic(&t->link);
    release(t);
    return topic;
}

/* What iof/mqtt.h returns for what the shared rules return. */
static int result(int rc)
{
    switch (rc) {
    case IOF_ERR_BUSY:
        return IOF_MQTT_ERR_BUSY;
    case IOF_MQTT_LINK_ERR_CONFIG:
        return IOF_MQTT_ERR_CONFIG;
    case IOF_MQTT_LINK_ERR_SEND:
        return IOF_MQTT_ERR_SEND;
    case IOF_MQTT_LINK_ERR_TOPIC:
        return IOF_MQTT_ERR_TOPIC;
    default:
        return rc;
    }
}

int iof_mqtt_receive(const char *topic, size_t topic_len, const uint8_t *payload, size_t len)
{
    struct transport *t = acquire();
    int rc = result(iof_mqtt_link_receive(&t->link, topic, topic_len, payload, len));
    release(t);
    return rc;
}

int iof_mqtt_report_send(void)
{
    struct transport *t = acquire();
    int rc = result(iof_mqtt_link_report_send(&t->link));
    release(t);
    return rc;
}

int iof_mqtt_check_in(void)
{
    struct transport *t = acquire();
    int rc = result(iof_mqtt_link_check_in(&t->link));
    release(t);
    return rc;
}

void iof_mqtt_published(void)
{
    struct transport *t = acquire();
    iof_mqtt_link_published(&t->link);
    release(t);
}
