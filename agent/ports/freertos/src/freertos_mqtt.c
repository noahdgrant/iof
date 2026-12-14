/* The MQTT transport on FreeRTOS (iof/freertos_mqtt.h): the shared rules of
 * iof/mqtt_link.h, with a mutex in static memory and the FreeRTOS transport's task to check
 * each flag set. */
#include "iof/freertos_mqtt.h"

#include "semphr.h"

/* All zeroes until the start, when the shared rules do nothing. */
static struct iof_mqtt_link mqtt;
static StaticSemaphore_t guard_storage;
static SemaphoreHandle_t guard;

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

static int deliver(void *ctx, const uint8_t *message, size_t len)
{
    (void)ctx;
    return iof_freertos_deliver(message, len);
}

/* The FreeRTOS transport's link: a report is delivered only by the broker's PUBACK, so
 * iof_freertos_report_send delivers none. */
static int send_nothing(void *ctx, const uint8_t *report, size_t len)
{
    (void)ctx, (void)report, (void)len;
    return -1;
}

static bool started(void)
{
    return iof_mqtt_link_flag_set_topic(&mqtt) != NULL;
}

int iof_freertos_mqtt_start(const struct iof_freertos_mqtt_config *config, UBaseType_t priority)
{
    static const struct iof_freertos_link no_link = {NULL, send_nothing};
    struct iof_mqtt_link next;

    /* Checked first: a second start must not write over the topics in use. */
    if (started() || config == NULL)
        return IOF_ERR_CONFIG;
    const struct iof_mqtt_link_config rules = {
        .publish = config->publish,
        .root = config->root,
        .device_id = config->device_id,
        .report_buf = config->report_buf,
        .report_cap = config->report_cap,
        .topic_buf = config->topic_buf,
        .topic_cap = config->topic_cap,
        .lock = lock,
        .unlock = unlock,
        .deliver = deliver,
        .ctx = config->ctx,
    };
    if (iof_mqtt_link_init(&next, &rules) != 0)
        return IOF_ERR_CONFIG;
    if (guard == NULL)
        guard = xSemaphoreCreateMutexStatic(&guard_storage);
    int rc = iof_freertos_transport_start(priority, &no_link);
    if (rc == 0)
        mqtt = next;
    return rc;
}

const char *iof_freertos_mqtt_flag_set_topic(void)
{
    return iof_mqtt_link_flag_set_topic(&mqtt);
}

const char *iof_freertos_mqtt_refusal_topic(void)
{
    return iof_mqtt_link_refusal_topic(&mqtt);
}

int iof_freertos_mqtt_receive(const char *topic, size_t topic_len, const uint8_t *payload,
                              size_t len)
{
    return iof_mqtt_link_receive(&mqtt, topic, topic_len, payload, len);
}

int iof_freertos_mqtt_report_send(void)
{
    return iof_mqtt_link_report_send(&mqtt);
}

int iof_freertos_mqtt_check_in(void)
{
    return iof_mqtt_link_check_in(&mqtt);
}

void iof_freertos_mqtt_published(void)
{
    if (started())
        iof_mqtt_link_published(&mqtt);
}

void iof_freertos_mqtt_gave_up(void)
{
    iof_mqtt_link_gave_up(&mqtt);
}
