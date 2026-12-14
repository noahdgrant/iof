/* The MQTT transport for ESP-IDF (design/transports.md, "MQTT on ESP-IDF"; IOF-324), on
 * the application's own esp-mqtt client, the shared MQTT rules (iof/mqtt_link.h) and the
 * FreeRTOS transport (iof/freertos.h), with the topics of the MQTT connector
 * (connectors/mqtt/README.md, "The topics"). It works on MQTT 3.1.1 or 5, whichever the
 * application connects with. It is built only when CONFIG_IOF_MQTT is set.
 *
 * - It subscribes to the flag set and refusal topics at QoS 1 on each connection, unless
 *   the broker kept the session and has granted these subscriptions since the start. So
 *   each start of the firmware subscribes once, even on a kept session.
 * - A message on the flag set topic is a flag set. It may arrive in several events, which
 *   are collected into a buffer of IOF_RECEIVE_BUFFER_SIZE bytes of the transport's own,
 *   and the FreeRTOS transport's task checks it, so the firmware's flag callbacks run
 *   there. Acceptance or refusal comes in the report. A set larger than the buffer, or
 *   one that arrives while the last still waits for the task, is dropped: IoF offers it
 *   again at the next check-in.
 * - A check-in is a QoS 1 publish to the check-in topic of the pending report, or of
 *   nothing when no report waits. The event that reports the broker's PUBACK
 *   (MQTT_EVENT_PUBLISHED) delivers the report and is server contact. A disconnect ends
 *   the wait and the report stays pending.
 *
 * The firmware calls iof_init, then iof_esp_idf_mqtt_start, then starts its client, and
 * passes every event of the client to iof_esp_idf_mqtt_event from its event handler. It
 * does not call iof_freertos_transport_start, which the start calls, and not
 * iof_freertos_report_send, which here reports IOF_ERR_SEND.
 *
 * The transport calls the core on the MQTT client's task, where some calls write flash,
 * so that task needs the stack for them. */
#ifndef IOF_ESP_IDF_MQTT_H
#define IOF_ESP_IDF_MQTT_H

#include <stdbool.h>

#include "mqtt_client.h"

#include "iof/freertos.h"

struct iof_esp_idf_mqtt_config {
    /* The application's client. */
    esp_mqtt_client_handle_t client;
    /* The topic levels every topic is under, such as "iof": one or more levels, none
     * empty, with no + or #. IoF sets no default. */
    const char *root;
    /* The device ID the firmware gave the agent: one topic level, so no `/`, `+` or `#`,
     * and neither empty nor "." or "..". IoF sets no default. */
    const char *device_id;
};

/* Starts the transport, and the FreeRTOS transport's task at `priority`. The root and
 * device ID are copied. Call it once, before the client starts. Returns 0;
 * IOF_ERR_CONFIG for a missing client, a root or device ID that cannot be a topic, or a
 * transport already started, this one or the FreeRTOS one; and IOF_ERR_STORE when there
 * is no memory for the topics. */
int iof_esp_idf_mqtt_start(const struct iof_esp_idf_mqtt_config *config, UBaseType_t priority);

/* Pass every event of the application's client, from its event handler. Returns true
 * when the event was the transport's alone, which the application then skips: the
 * acknowledgement of its subscription or its check-in, the client's deletion of its
 * check-in (MQTT_EVENT_DELETED), and a message on the flag set or refusal topic. Returns false for every other event, MQTT_EVENT_CONNECTED and
 * MQTT_EVENT_DISCONNECTED included, and for an acknowledgement that arrives while
 * iof_esp_idf_mqtt_check_in is still publishing, which the transport cannot yet tell
 * from one of the application's. */
bool iof_esp_idf_mqtt_event(esp_mqtt_event_handle_t event);

/* Publishes a check-in: the pending report, or nothing when none waits, which asks IoF
 * for the device's flag set. The firmware calls it when its own policy says (IOF-101),
 * such as from iof_app_report_ready and at intervals. A report not delivered stays
 * pending for the next call.
 *
 * Returns 0 once the check-in is on its way; IOF_ERR_BUSY while the last one waits for
 * its PUBACK; IOF_ERR_SEND before the subscription is granted, or when the client does
 * not take the publish or loses the connection during it; IOF_ERR_CONFIG before the
 * start; or a code of iof_core_report_take other than IOF_ERR_NO_REPORT, which sends
 * nothing. A report larger than CONFIG_IOF_REPORT_SIZE gives IOF_ERR_TOO_SMALL. */
int iof_esp_idf_mqtt_check_in(void);

#endif
