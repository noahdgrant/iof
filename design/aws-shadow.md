# Carry flag sets and reports through AWS IoT Device Shadow

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all the document's shape and when a report counts as delivered |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | [`connectors/aws-shadow`](../connectors/aws-shadow), [`agent/ports/zephyr/include/iof/mqtt.h`](../agent/ports/zephyr/include/iof/mqtt.h), [`agent/ports/zephyr/src/mqtt.c`](../agent/ports/zephyr/src/mqtt.c), [`agent/ports/zephyr/src/document.c`](../agent/ports/zephyr/src/document.c) |
| Related | [MQTT design](mqtt.md), [protocol design](protocol.md), [AWS IoT Device Shadow connector](../connectors/aws-shadow/README.md), [MQTT connector](../connectors/mqtt/README.md) |

Decided by Noah Grant on 2026-12-04, split from the Azure IoT Hub device twin connector on 2026-12-20.

## Summary

A fleet whose devices already keep an AWS IoT Device Shadow can carry IoF's messages in it. IoF's connector writes each flag set into the shadow's `desired` state, the device takes it from the shadow's delta topic over the MQTT connection it already holds to AWS IoT, and the device's report comes back in the `reported` state. The device server is the one the fleet already uses (IOF-67), and neither the server nor the agent's core changes (IOF-82, IOF-83). It costs a shadow mode in the Zephyr MQTT transport, a connector of its own beside the MQTT connector, and a third more bytes on the link, since a shadow holds JSON and the messages travel as base64.

## Problem

The [MQTT connector](../connectors/mqtt/README.md) needs topics of IoF's own on a broker the fleet runs. A fleet on AWS IoT reaches its devices through the shadow, and the shadow service answers only on its own topics, with JSON documents. The MQTT transport carries raw bytes, so it cannot read a delta or write a reported state.

## Requirements

### Goals

- IOF-139: IoF includes a connector for AWS IoT Device Shadow, which passes the connector tests against a local stand-in for the service.
- IOF-82: the connector needs no change to the server or the connector interface.
- IOF-62, IOF-83: the device side is a mode of the Zephyr MQTT transport, on the application's own client, with no change to the agent's core.
- IOF-137: the mode works on MQTT 3.1.1 and MQTT 5.
- IOF-138: the firmware developer names the thing, the shadow and the key; IoF sets no default.

### Non-goals

- The AWS IoT Device SDK. The transport reads and writes the documents itself, so the firmware adds no library.
- Reading the rest of the shadow. The application keeps its own state in its own keys, or in another shadow.
- A run against a real AWS account in CI. Tests use a stand-in on Mosquitto; a person runs the connector against a test account of their own.

## Constraints

- **The shadow service answers on fixed topics** under `$aws/things/<thing>/shadow/` for the classic shadow and `$aws/things/<thing>/shadow/name/<shadow>/` for a named one: a device publishes to `update`, and the service answers on `update/accepted`, `update/rejected` and, when the desired and reported states differ, `update/delta` ([Device Shadow MQTT topics](https://docs.aws.amazon.com/iot/latest/developerguide/device-shadow-mqtt.html)).
- **A shadow document holds JSON** and its size is capped by AWS's shadow document size quota ([AWS IoT Core quotas](https://docs.aws.amazon.com/general/latest/gr/iot-core.html#device-shadow-limits)). A flag set and a report are bytes, so they travel as base64, which makes them about a third larger.
- **AWS's documentation does not say** whether an update with only `reported` state publishes a delta while the states still differ. With IoF's key the set and the report always differ, so the design must hold either way.
- **Topic filters**: an MQTT filter whose first level is `+` never matches a topic that starts with `$`, so every filter names `$aws/things/` in full.

## Architecture

```
application ── its own mqtt_client ── AWS IoT ── shadow service
     │ every event                     ▲    ▲            │
     ▼                                 │    │ update/accepted (the report)
 iof/mqtt.h, shadow mode               │    ▼
     │ iof_core_*                      │  connector ── IoF
 agent core                            └── update (desired: the set)
```

The device publishes its report to `update`. The shadow service accepts it and publishes the accepted document; the connector, subscribed to every thing's `update/accepted`, takes the report from it and calls IoF's check-in call. It writes IoF's answer to the thing's `update` as desired state, and the service publishes the delta, which the device's transport takes.

## Design

### The document

The firmware developer and the operator choose one key, such as `iof`. Each value under it is a JSON string:

| Where | Written by | Value |
|---|---|---|
| `state.reported.<key>` | The device | Its report in base64, or `""` for a check-in with nothing to report |
| `state.desired.<key>` | The connector | A flag set in base64, exactly as IoF signed it, or `""` when IoF refused the report |
| `state.<key>` of a delta | The service | The desired value, which the device takes |

The device ID is the thing name. Every document is QoS 1 and not retained. A device's update carries a `clientToken` of its own; the connector's carries `iof-connector`. A set is never empty, so `""` cannot be mistaken for one, and a `null` would remove the key from the shadow rather than say something.

### The connector

`connectors/aws-shadow` is its own Cargo workspace and reuses the MQTT connector's library through a path dependency, for the check-in calls and their rules: `Connector`, `Settings`, `Answer`, `DeviceFields` and `DeviceId`. A second copy of those rules would drift. It runs entirely over MQTT:

- It subscribes to `update/accepted` and `update/rejected` of every thing's shadow of the name the operator gives, or of every classic shadow.
- An accepted document with a string at `state.reported.<key>` is a check-in from the thing it names. One without is not, such as the accepted echo of the connector's own write, and is skipped.
- It publishes IoF's answer to the thing's `update` as `state.desired.<key>`.
- A rejected document carrying its own token is logged with the service's code and message.

### Size

The operator sets `--max-document-bytes` to AWS's shadow document size quota, or to less. A document over it is neither published nor taken. A set that does not fit is logged with the device, the document's size and the limit; the device keeps the set it holds, and IoF offers the new one again at the next check-in. IoF sets no maximum of its own, and the option has no default, since AWS can change the quota and it may differ by account. The connector refuses such a set itself, rather than leave it to the service, so that the log can say which device and how large.

### The device: the MQTT transport's shadow mode

`struct iof_mqtt_config` gains `shadow`, a pointer that is null for the plain topics of the [MQTT design](mqtt.md):

```c
struct iof_mqtt_shadow {
	const char *key;
	const char *accepted_topic;
	const char *rejected_topic;
};
```

In shadow mode the check-in topic is the shadow's `update` and the flag set topic its `update/delta`. `IOF_MQTT_AWS_SHADOW(thing)` and `IOF_MQTT_AWS_NAMED_SHADOW(thing, shadow)` give the topics' common start as a string literal. Every field is required, and the key may not hold `"`, `\` or a control character, so `iof_mqtt_init` fails without them; there is no default (IOF-138). `CONFIG_IOF_MQTT_SHADOW` builds the mode, and `CONFIG_IOF_MQTT_SHADOW_DOCUMENT_SIZE`, which has no default, bounds a document it sends or takes, twice in RAM.

- **Subscription**: one SUBSCRIBE of the delta, accepted and rejected topics, under the transport's message ID; the device checks in only once all three are granted. The rules of the plain mode on a kept session hold.
- **Check-in**: the transport writes `{"state":{"reported":{"<key>":"<report>"}},"clientToken":"<token>"}`, a new token each time, and publishes it to `update`. While it waits for its PUBACK, another check-in is busy, as in the plain mode. A report whose document does not fit gives `IOF_ERR_TOO_SMALL` and stays pending.
- **Delivery**: the accepted document carrying the check-in's token delivers the report and is server contact. A rejected one carrying it leaves the report pending, and so does a PUBACK refused on MQTT 5. The PUBACK alone delivers nothing; it only lets the next check-in go, so an accepted document that is lost does not stop the device checking in. A token from an earlier check-in is ignored. A reconnection does not end the wait, since the service may answer an update sent before it.
- **Flag sets**: the transport reads `state.<key>` from each delta, decodes it into `CONFIG_IOF_RECEIVE_BUFFER_SIZE` and hands it to the core on the system work queue. It drops a delta without the key, one whose value is `""`, and one that carries the set the core last took, which the service may publish again after each report. A set the core could not store is not remembered, so it is taken when it comes again. A document larger than its buffer, or one that is not JSON, is read, acknowledged and dropped with a warning.

The JSON and base64 live in `src/document.c`, which takes a path of keys and knows nothing of AWS, so the device twin connector's mode can reuse it with its own paths. It has its own base64 decoder because Zephyr's refuses JSON's `\/` escape, takes spaces, newlines and missing padding, which the service never sends, and needs a second buffer the size of a set. The core does not change.

## Alternatives considered

- **Extending the MQTT connector with a mode.** It would mix two topic layouts and two payload formats in one program. A crate of its own keeps the MQTT connector as it is and reuses only its calls to IoF.
- **The set as a JSON object of flags.** The device would have to trust the shadow service with the content, and IoF's signature covers bytes, so the set travels as the bytes IoF signed.
- **Delivery on the PUBACK**, as the plain mode does. AWS IoT acknowledges a publish the shadow service may still reject, for its size or its version, and the connector never sees a rejected report.
- **The AWS IoT Device SDK's shadow and JSON libraries on the device.** They need a second MQTT layer or glue to the application's Zephyr client, and add code for a document of two keys.
- **A delta compared by version** to drop repeats. A restart forgets the version, and the device would take a stale set again; the set's bytes are what the core compares anyway.

## Failure modes and risks

| Failure | Effect | Handling |
|---|---|---|
| A set larger than `--max-document-bytes` | The device does not get it | The connector logs the device and both sizes; the operator splits the fleet's flags or raises the limit within AWS's quota |
| The service rejects the device's update | The report is not delivered | The report stays pending and goes again at the next check-in |
| The service rejects the connector's write | The device does not get the set | The connector logs the code and message; IoF offers the set again at the next check-in |
| The service publishes the delta again after each report | The core would take the same set again, and report it, forever | The transport drops a delta carrying the set the core last took |
| An accepted document larger than the device's buffer | The device cannot see its token, so the report is not delivered | Size `CONFIG_IOF_MQTT_SHADOW_DOCUMENT_SIZE` for the largest report's document and the service's additions |
| The application uses the same shadow's delta | The transport takes every delta, so the application misses its own | The shadow is IoF's alone: a named shadow, or a classic one the application leaves alone |
| The connector is away when a report is accepted | The report is lost though delivered | The connector keeps a persistent session, as the MQTT connector does |

## Privacy

The topics hold the thing name, which is the device ID. The shadow holds the last flag set and the last report, which the service stores; a report carries flag states and the device's fields, nothing more than on the plain topics.

## Security

AWS IoT authenticates the device and the connector by their certificates, and its IoT policy decides who may publish to a thing's `update` and subscribe to its topics. The device may use only its own shadow's topics; the connector needs every thing's `update/accepted` and `update/rejected` and to publish to every thing's `update`. The [connector guide](../docs/connector.md#aws-iot-device-shadow) gives both policies. The agent trusts only a set's signature, so a principal that can write the shadow can at worst withhold a set or replay an older one, which the agent refuses as it does on every link.

## Validation

- `connectors/aws-shadow`: the document and topics against literal examples, the connector against a fake IoF, and, with Docker, the connector and the stand-in on Mosquitto, for a classic and a named shadow, with a set over the limit and a rejected write.
- `connectors/aws-shadow/tests/conformance.rs`: the conformance suite against an unchanged `iof-server`.
- `agent/ports/zephyr/tests/mqtt`: shadow mode against the fake broker on `native_sim`, on MQTT 3.1.1 and 5.
- `scripts/test-end-to-end-aws-shadow.sh`: the device on `native_sim` in shadow mode, Mosquitto, the stand-in, the connector and `iof-server`: a flag change reaches the device and its report returns.
- `connectors/aws-shadow/tests/tls.rs`: the connector's mutual TLS against Mosquitto with a TLS listener.
- `connectors/aws-shadow/scripts/try-against-aws.sh`: a person runs the conformance suite against a test account of their own. Never in CI.

## Rollout and back-out

Shadow mode is off unless the application sets `CONFIG_IOF_MQTT_SHADOW` and gives `shadow`. The connector is a program of its own; stopping it stops the sets, and the devices keep the set they hold. Removing the key from the shadow's desired and reported states removes what IoF wrote.

## Open questions

- Whether AWS publishes a delta after an update with only `reported` state. The design holds either way, and the stand-in publishes one, the reading that costs most.

## References

- [AWS IoT Device Shadow service](https://docs.aws.amazon.com/iot/latest/developerguide/iot-device-shadows.html)
- [Device Shadow MQTT topics](https://docs.aws.amazon.com/iot/latest/developerguide/device-shadow-mqtt.html)
- [Device Shadow service documents](https://docs.aws.amazon.com/iot/latest/developerguide/device-shadow-document.html)
- [AWS IoT Core quotas](https://docs.aws.amazon.com/general/latest/gr/iot-core.html#device-shadow-limits)
