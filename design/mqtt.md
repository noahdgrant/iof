# Carry flag sets and reports over the application's MQTT connection

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all the topics and when a report counts as delivered |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | [`agent/ports/zephyr/include/iof/mqtt.h`](../agent/ports/zephyr/include/iof/mqtt.h), [`agent/ports/zephyr/src/mqtt.c`](../agent/ports/zephyr/src/mqtt.c) |
| Related | [Agent design](agent.md), [protocol design](protocol.md), [MQTT connector](../connectors/mqtt/README.md), [AWS IoT Device Shadow design](aws-shadow.md), [Azure IoT Hub device twin design](azure-twin.md) |

## Summary

The Zephyr package gains an MQTT transport beside the LwM2M one. It rides on the MQTT client the application already runs, publishes a check-in carrying the pending report, and takes flag sets from a topic the connector publishes to. It is built because many fleets already speak MQTT through a broker of their own and run no LwM2M server. It costs the firmware developer three settings to choose and one call to forward the client's events, and it trusts the broker's acknowledgement as the device server's.

## Problem

Until now a device reaches IoF only over LwM2M. A fleet whose devices already hold an MQTT connection would need a second connection and a second server to use IoF. The [MQTT connector](../connectors/mqtt/README.md) shows the server side needs no change (IOF-82); the device side has no transport.

## Requirements

### Goals

- IOF-62: the agent includes an MQTT transport that uses the application's existing Zephyr MQTT client.
- IOF-83: the transport needs no change to the agent's core.
- IOF-137: it works with an application built for MQTT 3.1.1 or MQTT 5.
- IOF-138: the firmware developer sets the topic names; IoF sets no default.
- IOF-19, IOF-101: the firmware decides when the device checks in, and reconnecting to a session the broker kept costs no message while the firmware runs.

### Non-goals

- Opening, securing or keeping the MQTT connection. The application owns it.
- QoS 2, retained messages and MQTT 5 properties.
- A topic for the connector's refusal of a report. The report was already delivered when the connector learns of it, so the device has nothing to do with it.

## Constraints

- Zephyr 4.3's MQTT library: one `struct mqtt_client` with one event callback, which the application owns. The callback runs with the client's lock released, so it may publish, subscribe and read a payload.
- The library sends a QoS 1 publish once. It keeps no copy and resends nothing after a reconnection.
- The topic layout of the MQTT connector: `ROOT/<device ID>/check-in` and `ROOT/<device ID>/flag-set`, QoS 1, not retained.

## Architecture

```
application ── its own mqtt_client ── broker ── connector ── IoF
     │  every event                  ▲
     ▼                               │ check-in (report or empty), flag set
 iof/mqtt.h  ── iof_core_* ──  agent core
```

The application passes each event of its client to `iof_mqtt_event`. The transport answers the events that are its own and tells the application so; the application handles the rest.

## Design

### Interface

```c
struct iof_mqtt_config {
	struct mqtt_client *client;
	const char *check_in_topic;
	const char *flag_set_topic;
	uint16_t message_id;
};

int iof_mqtt_init(const struct iof_mqtt_config *config);
bool iof_mqtt_event(struct mqtt_client *client, const struct mqtt_evt *evt);
int iof_mqtt_check_in(void);
```

- **Topics** are set at run time, because each holds the device ID. Either missing or empty makes `iof_mqtt_init` fail; there is no default.
- **Message ID**: the transport sends its subscription and its check-ins under the one packet identifier the firmware developer gives it, one at a time. The application must not use that identifier. A transport that picked its own could collide with the application's.
- **`iof_mqtt_event`** returns true for an event that was the transport's alone: the acknowledgement of its subscription or its check-in, and a message on the flag set topic. The application skips those. Every other event, CONNACK and DISCONNECT included, is the application's too.

### Subscription

On an accepted CONNACK the transport subscribes to the flag set topic at QoS 1, unless the broker says it kept the session and has granted this subscription since `iof_mqtt_init`, in which case it still stands (IOF-19). A kept session alone proves nothing: it may be older than IoF in the firmware or than a change of topic, or have lost or refused the SUBSCRIBE, and a device that trusted it would count its check-ins as contact while no change reached it, not even a flag being disabled. So each start of the firmware costs one SUBSCRIBE and its SUBACK, even on a kept session. The device checks in only once subscribed, as the connector asks; before then `iof_mqtt_check_in` returns `IOF_ERR_SEND`. A refused subscription leaves the device unable to check in until the next connection.

### Check-in

`iof_mqtt_check_in` takes the pending report and publishes it, QoS 1, to the check-in topic. With nothing pending it publishes an empty check-in, which asks IoF for the device's set. The firmware calls it when its own policy says (IOF-101), such as when the agent says a report is ready and at intervals to collect a change.

The broker's PUBACK is the device server's acknowledgement, as the connector's README says. It delivers the report (`iof_core_report_delivered`) and is server contact (`iof_core_contact`). On MQTT 5 a PUBACK reason code of 0x80 or more is a refusal: the report stays pending. A reconnection or a DISCONNECT ends the wait without delivery, since the library never resends. While a check-in waits, another returns `IOF_ERR_BUSY`.

| Returns | When |
|---|---|
| 0 | The check-in is on its way |
| `IOF_ERR_BUSY` | The last check-in waits for its PUBACK |
| `IOF_ERR_SEND` | Not subscribed, or the client refused the publish |
| A code of `iof_core_report_take` | Other than `IOF_ERR_NO_REPORT`, which sends an empty check-in |

`IOF_ERR_BUSY` and `IOF_ERR_SEND` are those of `iof/transport.h`, which every transport of the package includes.

### Flag sets

A message on the flag set topic is read whole into `CONFIG_IOF_RECEIVE_BUFFER_SIZE` and checked on the system work queue, as the LwM2M transport does. A larger one, or one that arrives while the core still checks the last, is read, acknowledged and dropped, with a warning: IoF offers the set again at the next check-in. Acknowledging it keeps the broker from sending it again and again.

### Settings

`CONFIG_IOF_MQTT` turns the transport on and depends on `CONFIG_MQTT_LIB`. It is off unless set: an application may use MQTT for its own messages and carry IoF another way. `CONFIG_IOF_MQTT_REPORT_SIZE` bounds a report; it has no default and the build fails without it.

### Shadow mode

`CONFIG_IOF_MQTT_SHADOW` and a `shadow` in the configuration carry the same messages inside an AWS IoT Device Shadow document instead of as raw bytes: the check-in on the shadow's `update` topic, the set from its `update/delta` topic, and delivery on `update/accepted` in place of the PUBACK. The [AWS IoT Device Shadow design](aws-shadow.md) says how.

### Twin mode

`CONFIG_IOF_MQTT_TWIN` and a `twin` in the configuration carry them inside an Azure IoT Hub device twin: the check-in as a reported-properties patch, the set from a desired-properties patch or from the full twin the transport asks for at each connection, and delivery on IoT Hub's 2xx answer in place of the PUBACK. The topics are IoT Hub's, so the configuration gives none, and they match by their start. A configuration gives a `shadow` or a `twin`, not both; the two modes share the envelope and its buffers. The [Azure IoT Hub device twin design](azure-twin.md) says how.

## Alternatives considered

- **Saving the granted topic across restarts.** It would spare the SUBSCRIBE at each start, but needs storage of the transport's own, and the saved grant could outlive the session it names.
- **Topics in Kconfig.** A build fails without them, but every device would need its own build, since each topic holds the device ID.
- **A client of the transport's own.** It doubles the connections, the broker sessions and the keep-alive traffic the fleet pays for.
- **Contact on CONNACK.** The broker accepting a connection says nothing of whether a check-in can reach IoF.

## Failure modes and risks

| Failure | Effect | Handling |
|---|---|---|
| Kept session without the flag set subscription | No flag set arrives | The transport subscribes unless it has seen its own subscription granted |
| Connection lost during a check-in | No PUBACK | The report stays pending; the firmware checks in again once reconnected |
| Broker accepts the check-in with no connector subscribed | The report is lost though delivered | The connector keeps a persistent session; see its README |
| Flag set larger than the buffer | Dropped | Size `CONFIG_IOF_RECEIVE_BUFFER_SIZE` for the fleet's sets |
| Application reuses the transport's message ID | An acknowledgement taken for the wrong packet | Documented in `iof/mqtt.h` |

## Privacy

The topics hold the device ID, as the connector's do. Nothing else is added.

## Security

The broker's access control decides who can publish to a device's flag set topic; the agent trusts only a set's signature, as on LwM2M.

## Validation

- `agent/ports/zephyr/tests/mqtt`: the transport against a fake broker on `native_sim`, on MQTT 3.1.1 and 5, with two sets of topic names.
- `scripts/test-end-to-end-mqtt.sh`: the device on `native_sim`, Mosquitto, the MQTT connector and `iof-server`, on MQTT 3.1.1 and 5: a flag change reaches the device and its report returns.
- `scripts/check-zephyr.sh`: a build with no report size fails.
- `scripts/test-board-mqtt.sh`: the same path on the hardware-test board through the rig, with the broker on the Raspberry Pi ([hardware tests guide](../docs/hardware-tests.md)).

## Rollout and back-out

The transport is off unless the application sets `CONFIG_IOF_MQTT`. Turning `CONFIG_IOF_MQTT` off removes it.

## Open questions

None.

## References

- [Zephyr MQTT library](https://docs.zephyrproject.org/4.3.0/connectivity/networking/api/mqtt.html)
