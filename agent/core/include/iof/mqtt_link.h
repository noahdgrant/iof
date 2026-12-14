/* The rules of the MQTT transports that need no client (design/transports.md, "Shared MQTT
 * rules"; IOF-62, IOF-138): the topics ROOT/<device ID>/check-in, flag-set and refusal,
 * those of the MQTT connector (connectors/mqtt/README.md, "The topics"), one report in
 * flight, delivery and server contact on the PUBACK, and an empty check-in only when the
 * firmware asks. Portable C with no operating system and no heap, which calls the agent
 * core. It runs no network code: the firmware publishes what the link hands it, and passes
 * it what its client receives and acknowledges.
 *
 * The firmware subscribes its client, at QoS 1, to iof_mqtt_link_flag_set_topic and
 * iof_mqtt_link_refusal_topic on every connection, before it checks in.
 *
 * It is not one of the core's sources (agent/core/sources.cmake), so a firmware builds
 * src/mqtt_link.c only beside a transport that uses it. */
#ifndef IOF_MQTT_LINK_H
#define IOF_MQTT_LINK_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "iof/busy.h"
#include "iof/core.h"

/* What the link's calls return besides 0, IOF_ERR_BUSY and the codes of iof/core.h. */
enum {
    IOF_MQTT_LINK_ERR_CONFIG = -30, /* a config the link can't run on, or no start */
    IOF_MQTT_LINK_ERR_SEND = -31,   /* the client refused the message */
    IOF_MQTT_LINK_ERR_TOPIC = -32   /* a message on a topic that is not the agent's */
};

/* The bytes of topic buffer a root of `root_len` characters and a device ID of
 * `device_id_len` characters need. */
#define IOF_MQTT_LINK_TOPICS_SIZE(root_len, device_id_len)                                        \
    (3 * ((root_len) + (device_id_len)) + 32)

struct iof_mqtt_link_config {
    /* Publishes `payload` (`len` bytes, none for an empty message) on `topic` at QoS 1,
     * not retained. Returns 0 once the client has the message. The firmware calls
     * iof_mqtt_link_published when the broker acknowledges it. Called with the lock
     * released, so it may call iof_mqtt_link_published itself. */
    int (*publish)(void *ctx, const char *topic, const uint8_t *payload, size_t len);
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
    /* Where the three topics are written, at least IOF_MQTT_LINK_TOPICS_SIZE bytes. */
    char *topic_buf;
    size_t topic_cap;
    /* Guard the link's state where more than one thread calls it: both, or neither where
     * one thread makes every call. */
    void (*lock)(void *ctx);
    void (*unlock)(void *ctx);
    /* Takes a whole flag set to be checked, such as by handing it to the port's task, and
     * returns what iof_mqtt_link_receive returns for it. `message` is valid only during
     * the call. With none, the set goes to iof_core_receive in the caller's thread. */
    int (*deliver)(void *ctx, const uint8_t *message, size_t len);
    /* Handed to publish, lock, unlock and deliver. */
    void *ctx;
};

/* One transport's state. The caller owns it, and the buffers its config names, for as
 * long as it calls the link. One that is all zeroes has not started. */
struct iof_mqtt_link {
    struct iof_mqtt_link_config config;
    const char *flag_set_topic, *refusal_topic, *check_in_topic;
    /* A report published and not yet acknowledged, and its sequence number. */
    bool in_flight;
    uint32_t in_flight_sequence;
};

/* Starts the link, replacing what it held. Writes the topics into the topic buffer, so the
 * root and device ID need not outlive the call. Returns 0, or IOF_MQTT_LINK_ERR_CONFIG,
 * which leaves the link as it was. No other call on the link may run at the same time. */
int iof_mqtt_link_init(struct iof_mqtt_link *link, const struct iof_mqtt_link_config *config);

/* The topic the connector publishes this device's flag sets on, and the one it tells the
 * device that IoF refused its report on. NULL before the link starts. */
const char *iof_mqtt_link_flag_set_topic(const struct iof_mqtt_link *link);
const char *iof_mqtt_link_refusal_topic(const struct iof_mqtt_link *link);

/* The client received a message. A flag set is server contact, and goes whole to deliver,
 * whose answer this returns, or, with none, to iof_core_receive, whose answer this
 * returns: 0 when the device holds the set, else a refusal reason of protocol/iof.cddl or
 * an error of iof/core.h. A message on the refusal topic drops the report in flight,
 * which stays pending to be sent again, and returns 0. Another topic gives
 * IOF_MQTT_LINK_ERR_TOPIC. `topic` need not end in a NUL. */
int iof_mqtt_link_receive(struct iof_mqtt_link *link, const char *topic, size_t topic_len,
                          const uint8_t *payload, size_t len);

/* Publishes the pending report as a check-in, when the firmware's own policy says
 * (IOF-101). Returns 0 once the report is with the client; IOF_ERR_BUSY while the last one
 * waits; IOF_MQTT_LINK_ERR_SEND when the client refuses it, which leaves it pending;
 * IOF_ERR_NO_REPORT when nothing waits, which sends nothing (IOF-19); or another code of
 * iof_core_report_take. */
int iof_mqtt_link_report_send(struct iof_mqtt_link *link);

/* Like iof_mqtt_link_report_send, but with nothing to report it publishes an empty
 * check-in, which asks the connector for the device's flag set. */
int iof_mqtt_link_check_in(struct iof_mqtt_link *link);

/* The broker acknowledged the check-in (PUBACK). The report it carried is delivered
 * (iof_core_report_delivered) and the acknowledgement is server contact. */
void iof_mqtt_link_published(struct iof_mqtt_link *link);

/* The client gave up on a publish, after a lost connection or an MQTT 5 PUBACK of 0x80 or
 * more: the wait ends and the report stays pending to be sent again. A firmware whose
 * client does not resend makes this call, or the next report is refused as busy. */
void iof_mqtt_link_gave_up(struct iof_mqtt_link *link);

#endif
