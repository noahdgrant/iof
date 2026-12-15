/* The MQTT transport on ThreadX (design/transports.md, "MQTT on FreeRTOS, ThreadX and
 * bare metal"; IOF-326): the shared MQTT rules (iof/mqtt_link.h) on the ThreadX transport
 * (iof/threadx.h), with the topics of the MQTT connector (connectors/mqtt/README.md, "The
 * topics"). It runs no network code: it uses the firmware's own MQTT client, whatever
 * library that is, on MQTT 3.1.1 or 5.
 *
 * The firmware calls iof_init, then iof_threadx_mqtt_start, and then:
 * - subscribes its client, at QoS 1, to iof_threadx_mqtt_flag_set_topic and
 *   iof_threadx_mqtt_refusal_topic on every connection, before it checks in;
 * - passes what arrives on them to iof_threadx_mqtt_receive;
 * - calls iof_threadx_mqtt_published on the PUBACK of a check-in;
 * - calls iof_threadx_mqtt_gave_up when the client gives a check-in up;
 * - calls iof_threadx_mqtt_check_in or iof_threadx_mqtt_report_send when its policy
 *   says.
 * The start calls iof_threadx_transport_start, whose thread checks each flag set and calls
 * iof_core_tick, so the firmware does not. It does not call iof_threadx_report_send
 * either, which would deliver a report the broker has not acknowledged: with this
 * transport it delivers none and returns IOF_ERR_SEND.
 *
 * Call the transport from threads only: its lock is a mutex, which an interrupt or an
 * application timer cannot wait for.
 *
 * It needs the build settings of iof/threadx.h, and IOF_RECEIVE_BUFFER_SIZE is also the
 * largest flag set it takes. The firmware builds src/threadx_mqtt.c and the core's
 * src/mqtt_link.c beside the port. */
#ifndef IOF_THREADX_MQTT_H
#define IOF_THREADX_MQTT_H

#include <stddef.h>
#include <stdint.h>

#include "iof/threadx.h"
#include "iof/mqtt_link.h"

/* IoF has no default for any of these. */
struct iof_threadx_mqtt_config {
    /* Publishes `payload` (`len` bytes, none for an empty message) on `topic` at QoS 1,
     * not retained. Returns 0 once the client has the message. It runs on the thread that
     * calls check_in or report_send. */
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
     * for. IOF_THREADX_REPORT_SIZE does not bound it. */
    uint8_t *report_buf;
    size_t report_cap;
    /* Where the topics are written: at least IOF_MQTT_LINK_TOPICS_SIZE bytes. */
    char *topic_buf;
    size_t topic_cap;
};

/* Starts the transport, and the ThreadX transport's thread at `priority`, where 0 is the
 * highest. The buffers must
 * stay valid; the root and device ID need not. Call it once, before the calls below.
 * Returns 0, or IOF_ERR_CONFIG for a missing member, a root or device ID that cannot be a
 * topic, a topic buffer too small, or a transport already started, this one or another on
 * the ThreadX transport, a priority of TX_MAX_PRIORITIES or more, or a call from where
 * ThreadX makes no mutex, such as a timer. */
int iof_threadx_mqtt_start(const struct iof_threadx_mqtt_config *config, UINT priority);

/* The topic the connector publishes this device's flag sets on, and the one it tells the
 * device that IoF refused its report on. NULL before the start. */
const char *iof_threadx_mqtt_flag_set_topic(void);
const char *iof_threadx_mqtt_refusal_topic(void);

/* The client received a whole message; `topic` need not end in a NUL, and both are copied
 * before the call returns. A flag set is server contact, and the ThreadX transport's thread
 * checks it, so the firmware's flag callbacks run there; acceptance or refusal comes in the
 * report. A message on the refusal topic drops the report in flight, which stays pending.
 *
 * Returns 0; IOF_MQTT_LINK_ERR_TOPIC for a topic that is not the agent's, or before the
 * start; or for a flag set what iof_threadx_deliver returns: IOF_ERR_BUSY while the last
 * one waits for the thread and IOF_ERR_TOO_SMALL for one larger than
 * IOF_RECEIVE_BUFFER_SIZE, both dropped, and IoF offers it again at the next check-in. */
int iof_threadx_mqtt_receive(const char *topic, size_t topic_len, const uint8_t *payload,
                              size_t len);

/* Publishes the pending report as a check-in. Returns 0 once it is with the client;
 * IOF_ERR_BUSY while the last one waits for its PUBACK; IOF_MQTT_LINK_ERR_SEND when the
 * client refuses it, which leaves it pending; IOF_ERR_NO_REPORT when nothing waits, which
 * sends nothing (IOF-19); IOF_MQTT_LINK_ERR_CONFIG before the start; or another code of
 * iof_core_report_take. */
int iof_threadx_mqtt_report_send(void);

/* Like iof_threadx_mqtt_report_send, but with nothing to report it publishes an empty
 * check-in, which asks the connector for the device's flag set. */
int iof_threadx_mqtt_check_in(void);

/* The broker acknowledged a check-in (PUBACK): the report it carried is delivered, and the
 * acknowledgement is server contact. Call it for the PUBACK of the latest message publish
 * handed the client, and for no other: not for the firmware's own publishes, and not for
 * an empty check-in once a later report has been published, whose report it would deliver
 * unacknowledged. */
void iof_threadx_mqtt_published(void);

/* The client gave up on a check-in, after a lost connection or an MQTT 5 PUBACK of 0x80 or
 * more: the wait ends and the report stays pending to be sent again. A firmware whose
 * client does not resend makes this call, or the next report is refused as busy. */
void iof_threadx_mqtt_gave_up(void);

#endif
