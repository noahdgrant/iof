/* The MQTT transport with no operating system (design/transports.md, "MQTT on FreeRTOS,
 * ThreadX and bare metal"; IOF-327): the shared MQTT rules (iof/mqtt_link.h) on the bare
 * metal layer (iof/baremetal.h), with the topics of the MQTT connector
 * (connectors/mqtt/README.md, "The topics"). It runs no network code: it uses the
 * firmware's own MQTT client, whatever library that is, on MQTT 3.1.1 or 5.
 *
 * The firmware calls iof_baremetal_platform, iof_init and iof_baremetal_mqtt_start, and
 * then:
 * - calls iof_baremetal_poll on every pass of its main loop, which checks a flag set that
 *   arrived and calls iof_core_tick;
 * - subscribes its client, at QoS 1, to iof_baremetal_mqtt_flag_set_topic and
 *   iof_baremetal_mqtt_refusal_topic on every connection, before it checks in;
 * - passes what arrives on them to iof_baremetal_mqtt_receive;
 * - calls iof_baremetal_mqtt_published on the PUBACK of a check-in;
 * - calls iof_baremetal_mqtt_gave_up when the client gives a check-in up;
 * - calls iof_baremetal_mqtt_check_in or iof_baremetal_mqtt_report_send when its policy
 *   says.
 *
 * Make every call here from the main loop, never from an interrupt: the transport has no
 * lock. A client that receives in an interrupt hands the message to the main loop first.
 *
 * It needs the build settings of iof/baremetal.h, and IOF_RECEIVE_BUFFER_SIZE is also the
 * largest flag set it takes. The firmware builds src/baremetal_mqtt.c and the core's
 * src/mqtt_link.c beside the layer. */
#ifndef IOF_BAREMETAL_MQTT_H
#define IOF_BAREMETAL_MQTT_H

#include <stddef.h>
#include <stdint.h>

#include "iof/baremetal.h"
#include "iof/mqtt_link.h"

/* IoF has no default for any of these. */
struct iof_baremetal_mqtt_config {
    /* Publishes `payload` (`len` bytes, none for an empty message) on `topic` at QoS 1,
     * not retained. Returns 0 once the client has the message. It runs inside check_in or
     * report_send. */
    int (*publish)(void *ctx, const char *topic, const uint8_t *payload, size_t len);
    void *ctx;
    /* The topic levels every topic is under, such as "iof": one or more levels, none
     * empty, with no + or #. */
    const char *root;
    /* The device ID the firmware gave the agent: one topic level, so no `/`, `+` or `#`,
     * and neither empty nor "." or "..". */
    const char *device_id;
    /* Where a report is taken to be sent; one that does not fit is IOF_ERR_TOO_SMALL and
     * stays pending. A client may keep the bytes until the PUBACK, which they stay valid
     * for. */
    uint8_t *report_buf;
    size_t report_cap;
    /* Where the topics are written: at least IOF_MQTT_LINK_TOPICS_SIZE bytes. */
    char *topic_buf;
    size_t topic_cap;
};

/* Starts the transport. The buffers must stay valid; the root and device ID need not.
 * Call it once, before the calls below. Returns 0, or IOF_ERR_CONFIG for a missing
 * member, a root or device ID that cannot be a topic, a topic buffer too small, or a
 * transport already started. */
int iof_baremetal_mqtt_start(const struct iof_baremetal_mqtt_config *config);

/* The topic the connector publishes this device's flag sets on, and the one it tells the
 * device that IoF refused its report on. NULL before the start. */
const char *iof_baremetal_mqtt_flag_set_topic(void);
const char *iof_baremetal_mqtt_refusal_topic(void);

/* The client received a whole message; `topic` need not end in a NUL, and both are copied
 * before the call returns. A flag set is server contact, and the next iof_baremetal_poll
 * checks it, so the firmware's flag callbacks run there; acceptance or refusal comes in
 * the report. A message on the refusal topic drops the report in flight, which stays
 * pending.
 *
 * Returns 0; IOF_MQTT_LINK_ERR_TOPIC for a topic that is not the agent's, or before the
 * start; or for a flag set what iof_baremetal_deliver returns: IOF_ERR_BUSY while the
 * last one waits for a poll, IOF_ERR_TOO_SMALL for one larger than
 * IOF_RECEIVE_BUFFER_SIZE and IOF_ERR_CONFIG for an empty one, all dropped, and IoF
 * offers it again at the next check-in. */
int iof_baremetal_mqtt_receive(const char *topic, size_t topic_len, const uint8_t *payload,
                               size_t len);

/* Publishes the pending report as a check-in. Returns 0 once it is with the client;
 * IOF_ERR_BUSY while the last one waits for its PUBACK; IOF_MQTT_LINK_ERR_SEND when the
 * client refuses it, which leaves it pending; IOF_ERR_NO_REPORT when nothing waits, which
 * sends nothing (IOF-19); IOF_MQTT_LINK_ERR_CONFIG before the start; or another code of
 * iof_core_report_take. */
int iof_baremetal_mqtt_report_send(void);

/* Like iof_baremetal_mqtt_report_send, but with nothing to report it publishes an empty
 * check-in, which asks the connector for the device's flag set. */
int iof_baremetal_mqtt_check_in(void);

/* The broker acknowledged a check-in (PUBACK): the report it carried is delivered, and the
 * acknowledgement is server contact. Call it for the PUBACK of the latest message publish
 * handed the client, and for no other: not for the firmware's own publishes, and not for
 * an empty check-in once a later report has been published, whose report it would deliver
 * unacknowledged. */
void iof_baremetal_mqtt_published(void);

/* The client gave up on a check-in, after a lost connection or an MQTT 5 PUBACK of 0x80 or
 * more: the wait ends and the report stays pending to be sent again. A firmware whose
 * client does not resend makes this call, or the next report is refused as busy. */
void iof_baremetal_mqtt_gave_up(void);

#endif
