/* The MQTT transport for the POSIX platform layer (design: posix v1, Transports;
 * IOF-62, IOF-138). It uses the application's own MQTT client, whatever library that
 * is, and runs no network code of its own: the application hands it a function that
 * publishes, and passes it what its client receives and acknowledges. The topics are
 * those of the MQTT example connector (connectors/mqtt-example/README.md, "The topics"),
 * under a root the firmware developer names. IoF sets no default topic.
 *
 * The application subscribes its client, at QoS 1, to iof_mqtt_flag_set_topic and
 * iof_mqtt_refusal_topic on every connection, before it checks in. */
#ifndef IOF_MQTT_H
#define IOF_MQTT_H

#include <stddef.h>
#include <stdint.h>

/* What the transport's calls return besides 0 and the codes of iof/core.h. */
enum {
    IOF_MQTT_ERR_CONFIG = -10, /* a root or device ID that cannot be a topic, or no client */
    IOF_MQTT_ERR_BUSY = -11,   /* the last report waits for its acknowledgement */
    IOF_MQTT_ERR_SEND = -12,   /* the client refused the message */
    IOF_MQTT_ERR_TOPIC = -13,  /* a message on a topic that is not the agent's */
    IOF_MQTT_ERR_MEMORY = -14
};

struct iof_mqtt_config {
    /* Publishes `payload` (`len` bytes, none for an empty message) on `topic` at QoS 1,
     * not retained. Returns 0 once the client has the message. The firmware calls
     * iof_mqtt_published when the broker acknowledges it. May be called with the
     * transport's lock released, so it may call iof_mqtt_published itself. */
    int (*publish)(void *ctx, const char *topic, const uint8_t *payload, size_t len);
    void *ctx;
    /* The topic levels every topic is under, such as "iof": one or more levels, none
     * empty, with no + or #. */
    const char *root;
    /* The device ID the firmware gave the agent: one topic level, so no `/`, `+` or `#`,
     * and neither empty nor "." or "..". */
    const char *device_id;
    /* Where a report is taken to be sent. The firmware sizes it (IOF-4: IoF fixes no
     * maximum); a report that does not fit is IOF_ERR_TOO_SMALL and stays pending. */
    uint8_t *report_buf;
    size_t report_cap;
};

/* Starts the transport, replacing an earlier start. Copies the root and device ID. */
int iof_mqtt_init(const struct iof_mqtt_config *config);

/* Stops it and frees what init allocated. */
void iof_mqtt_close(void);

/* The topic the connector publishes this device's flag sets on, and the one it tells the
 * device that IoF refused its report on. NULL before init succeeds. */
const char *iof_mqtt_flag_set_topic(void);
const char *iof_mqtt_refusal_topic(void);

/* The application's client received a message. A flag set is given whole to the core
 * (iof_core_receive) in the caller's thread, so the firmware's flag callbacks run there.
 * It returns the core's answer: 0 when the device holds the set, else a refusal reason
 * of protocol/iof.cddl or an error of iof/core.h; the reason is in the report. A message
 * on the refusal topic drops the report in flight, which stays pending to be sent
 * again, and returns 0. Another topic gives IOF_MQTT_ERR_TOPIC. Receiving a flag set is
 * server contact (iof_core_contact). `topic` need not end in a NUL. */
int iof_mqtt_receive(const char *topic, size_t topic_len, const uint8_t *payload, size_t len);

/* Publishes the pending report as a check-in, when the firmware's own policy says
 * (IOF-101), such as from iof_app_report_ready. Returns 0 once the report is with the
 * client; IOF_MQTT_ERR_BUSY while the last one waits; IOF_MQTT_ERR_SEND when the client
 * refuses it, which leaves it pending; IOF_ERR_NO_REPORT when nothing waits, which sends
 * nothing (IOF-19); or another code of iof_core_report_take. */
int iof_mqtt_report_send(void);

/* Like iof_mqtt_report_send, but with nothing to report it publishes an empty check-in,
 * which asks the connector for the device's flag set. The firmware calls it when it
 * wants a flag set and has nothing to say; the empty message is the only one the
 * transport adds on its own account, and only when called. */
int iof_mqtt_check_in(void);

/* The broker acknowledged the check-in (PUBACK). The report it carried is delivered
 * (iof_core_report_delivered) and the acknowledgement is server contact. */
void iof_mqtt_published(void);

#endif
