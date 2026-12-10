/* The MQTT transport of the Zephyr package (design: MQTT v1; IOF-62, IOF-137, IOF-138).
 * It uses the application's own Zephyr MQTT client, on MQTT 3.1.1 or 5, whichever the
 * application connects with, and the topics of the MQTT example connector.
 *
 * - It subscribes to the flag set topic at QoS 1 on each accepted CONNACK, unless the
 *   broker kept the session and has granted this subscription since iof_mqtt_init. So
 *   each start of the firmware subscribes once, even on a kept session. A message there is a flag set: it is read whole and the core
 *   checks it on the system work queue, so the firmware's flag callbacks run there.
 *   Acceptance or refusal comes in the report. A set larger than
 *   CONFIG_IOF_RECEIVE_BUFFER_SIZE, or one that arrives while the core still checks the
 *   last, is acknowledged and dropped: IoF offers it again at the next check-in.
 * - A check-in is a QoS 1 publish to the check-in topic of the pending report, or of
 *   nothing when no report waits. The broker's PUBACK delivers the report and is server
 *   contact.
 *
 * The application passes every event of its client to iof_mqtt_event. */
#ifndef IOF_MQTT_H
#define IOF_MQTT_H

#include <stdbool.h>
#include <stdint.h>

#include <zephyr/net/mqtt.h>

#include "iof/transport.h"

/* The topics hold the device ID, so they are set at run time: with the MQTT example
 * connector, ROOT/<device ID>/check-in and ROOT/<device ID>/flag-set. IoF sets no default
 * topic. The strings must outlive the transport. */
struct iof_mqtt_config {
	/* The application's client. */
	struct mqtt_client *client;
	/* Where the device publishes its check-ins. */
	const char *check_in_topic;
	/* Where the connector publishes the device's flag sets. */
	const char *flag_set_topic;
	/* The packet identifier, from 1, the transport sends its subscription and its
	 * check-ins under, one at a time. The application must not use it. */
	uint16_t message_id;
};

/* Starts the transport on `config`, which must outlive it. Call it before the client
 * connects; calling it again replaces the configuration and forgets any subscription and
 * any check-in that waits. Returns 0, or -EINVAL when a field is missing or a topic
 * empty. */
int iof_mqtt_init(const struct iof_mqtt_config *config);

/* Pass every event of the application's mqtt_evt_cb_t. Returns true when the event was
 * the transport's alone, which the application then skips: the acknowledgement of its
 * subscription or its check-in, and a message on the flag set topic, whose payload it
 * has read. Returns false for every other event, CONNACK and DISCONNECT included. */
bool iof_mqtt_event(struct mqtt_client *client, const struct mqtt_evt *evt);

/* Publishes a check-in: the pending report, or nothing when none waits, which asks IoF
 * for the device's flag set. The firmware calls it when its own policy says (IOF-101),
 * such as from iof_app_report_ready and at intervals. A report not delivered stays
 * pending for the next call.
 *
 * Returns 0 once the check-in is on its way; IOF_ERR_BUSY while the last one waits for
 * its PUBACK; IOF_ERR_SEND before the subscription is acknowledged, or when the client
 * refuses the publish; or a code of iof_core_report_take other than IOF_ERR_NO_REPORT,
 * which sends nothing. A report larger than CONFIG_IOF_MQTT_REPORT_SIZE gives
 * IOF_ERR_TOO_SMALL. */
int iof_mqtt_check_in(void);

#endif
