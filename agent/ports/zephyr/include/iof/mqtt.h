/* The MQTT transport of the Zephyr package (design/mqtt.md; IOF-62, IOF-137, IOF-138).
 * It uses the application's own Zephyr MQTT client, on MQTT 3.1.1 or 5, whichever the
 * application connects with, and the topics of the MQTT connector, or in shadow mode those
 * of an AWS IoT Device Shadow (design/aws-shadow.md), or in twin mode those of an Azure IoT
 * Hub device twin (design/azure-twin.md), which the end of this file covers.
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
 * topic. In twin mode IoT Hub names the topics, and both are NULL. The strings must outlive
 * the transport. */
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
	/* Shadow mode, built with CONFIG_IOF_MQTT_SHADOW, or NULL for the plain topics above. */
	const struct iof_mqtt_shadow *shadow;
	/* Twin mode, built with CONFIG_IOF_MQTT_TWIN, or NULL. At most one of the two modes. */
	const struct iof_mqtt_twin *twin;
};

/* Shadow mode (design/aws-shadow.md): the flag set and the report travel in an AWS IoT
 * Device Shadow, under a key the firmware developer chooses, as base64. The check-in topic
 * is then the shadow's update topic and the flag set topic its update/delta, and the
 * transport subscribes to these two as well. The shadow is IoF's alone: the transport takes
 * every message on these topics, so the application keeps its own state in another shadow.
 * Every field is required, and IoF sets no default. The strings must outlive the transport.
 *
 * - A check-in publishes {"state":{"reported":{"<key>":"<report>"}},"clientToken":"<t>"},
 *   with "" for nothing to report and a new token each time. It must fit
 *   CONFIG_IOF_MQTT_SHADOW_DOCUMENT_SIZE, or gives IOF_ERR_TOO_SMALL.
 * - The accepted document carrying the token delivers the report and is server contact; a
 *   rejected one leaves it pending. The PUBACK ends only the wait for the message ID.
 * - A delta's state.<key> is a flag set. One that is "" (IoF refused the report), one without
 *   the key and one that carries the set the core last took are dropped: the service may
 *   publish the same delta after each report. A document larger than
 *   CONFIG_IOF_MQTT_SHADOW_DOCUMENT_SIZE is acknowledged and dropped. */
struct iof_mqtt_shadow {
	/* The key under the shadow's state: not empty, with no '"', '\' or control
	 * character. */
	const char *key;
	/* The shadow's update/accepted and update/rejected topics. */
	const char *accepted_topic;
	const char *rejected_topic;
};

/* The start of a thing's shadow topics, as a string literal, for the classic shadow and for
 * a named one: IOF_MQTT_AWS_NAMED_SHADOW("sensor-7", "iof") "update/delta". */
#define IOF_MQTT_AWS_SHADOW(thing) "$aws/things/" thing "/shadow/"
#define IOF_MQTT_AWS_NAMED_SHADOW(thing, shadow) "$aws/things/" thing "/shadow/name/" shadow "/"

/* Twin mode (design/azure-twin.md): the flag set and the report travel in an Azure IoT Hub
 * device twin, under a key the firmware developer chooses, as base64. The topics are IoT
 * Hub's own: the transport subscribes to $iothub/twin/PATCH/properties/desired/# and
 * $iothub/twin/res/#, and the application connects with the device ID as its client ID and
 * <hub host>/<device ID>/?api-version=2021-04-12 as its user name, as IoT Hub requires. The
 * key is IoF's alone: the transport takes every desired patch and answer of the twin, and
 * leaves the application's own properties under other keys. IoF sets no default key.
 *
 * - Once the subscription stands, at each connection, the transport asks for the full twin
 *   ($iothub/twin/GET/?$rid=<r>, at QoS 0) and takes the set at desired.<key> of a 200.
 * - A check-in publishes {"<key>":{"report":"<report>","token":"<r>"}} to
 *   $iothub/twin/PATCH/properties/reported/?$rid=<r>, with "" for nothing to report and a new
 *   $rid each time, which the token repeats so that every check-in changes the twin. It must fit CONFIG_IOF_MQTT_TWIN_DOCUMENT_SIZE, or gives
 *   IOF_ERR_TOO_SMALL.
 * - $iothub/twin/res/2xx/?$rid=<r> with the check-in's $rid delivers the report and is server
 *   contact; a 4xx, 429 or 5xx leaves it pending. The PUBACK ends only the wait for the
 *   message ID.
 * - A desired patch's <key> is a flag set. One that is "", one without the key and one that
 *   carries the set the core last took are dropped. A document larger than
 *   CONFIG_IOF_MQTT_TWIN_DOCUMENT_SIZE is acknowledged and dropped. */
struct iof_mqtt_twin {
	/* The key under the twin's desired and reported properties: not empty, with no '"',
	 * '\', '.', '$', space or control character. */
	const char *key;
};

/* Starts the transport on `config`, which must outlive it. Call it before the client
 * connects; calling it again replaces the configuration and forgets any subscription and
 * any check-in that waits. Returns 0; -EINVAL when a field is missing, a topic empty or a
 * key one it cannot match, when both a shadow and a twin are given, or a twin with topics;
 * or -ENOTSUP for a shadow in a build without CONFIG_IOF_MQTT_SHADOW, or a twin without
 * CONFIG_IOF_MQTT_TWIN. */
int iof_mqtt_init(const struct iof_mqtt_config *config);

/* Pass every event of the application's mqtt_evt_cb_t. Returns true when the event was
 * the transport's alone, which the application then skips: the acknowledgement of its
 * subscription or its check-in, and a message on the flag set topic, or in shadow mode on
 * the accepted or rejected topic, or in twin mode on a desired patch or answer topic, whose
 * payload it has read. Returns false for every other event, CONNACK and DISCONNECT included. */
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
