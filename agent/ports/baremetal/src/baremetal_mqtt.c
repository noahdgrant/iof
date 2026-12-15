/* The MQTT transport with no operating system (iof/baremetal_mqtt.h): the shared rules of
 * iof/mqtt_link.h, with no lock, and the main loop's poll to check each flag set. */
#include "iof/baremetal_mqtt.h"

#include <stdbool.h>

/* All zeroes until the start, when the shared rules do nothing. */
static struct iof_mqtt_link mqtt;

static int deliver(void *ctx, const uint8_t *message, size_t len)
{
    (void)ctx;
    return iof_baremetal_deliver(message, len);
}

static bool started(void)
{
    return iof_mqtt_link_flag_set_topic(&mqtt) != NULL;
}

int iof_baremetal_mqtt_start(const struct iof_baremetal_mqtt_config *config)
{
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
        .deliver = deliver,
        .ctx = config->ctx,
    };
    return iof_mqtt_link_init(&mqtt, &rules) == 0 ? 0 : IOF_ERR_CONFIG;
}

const char *iof_baremetal_mqtt_flag_set_topic(void)
{
    return iof_mqtt_link_flag_set_topic(&mqtt);
}

const char *iof_baremetal_mqtt_refusal_topic(void)
{
    return iof_mqtt_link_refusal_topic(&mqtt);
}

int iof_baremetal_mqtt_receive(const char *topic, size_t topic_len, const uint8_t *payload,
                               size_t len)
{
    return iof_mqtt_link_receive(&mqtt, topic, topic_len, payload, len);
}

int iof_baremetal_mqtt_report_send(void)
{
    return iof_mqtt_link_report_send(&mqtt);
}

int iof_baremetal_mqtt_check_in(void)
{
    return iof_mqtt_link_check_in(&mqtt);
}

void iof_baremetal_mqtt_published(void)
{
    if (started())
        iof_mqtt_link_published(&mqtt);
}

void iof_baremetal_mqtt_gave_up(void)
{
    iof_mqtt_link_gave_up(&mqtt);
}
