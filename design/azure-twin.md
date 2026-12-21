# Carry flag sets and reports through Azure IoT Hub device twins

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all the change feed, when a report counts as delivered, and the copied signature |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | [`connectors/azure-twin`](../connectors/azure-twin), [`agent/ports/zephyr/include/iof/mqtt.h`](../agent/ports/zephyr/include/iof/mqtt.h), [`agent/ports/zephyr/src/mqtt.c`](../agent/ports/zephyr/src/mqtt.c), [`agent/ports/zephyr/src/document.c`](../agent/ports/zephyr/src/document.c) |
| Related | [MQTT design](mqtt.md), [AWS IoT Device Shadow design](aws-shadow.md), [protocol design](protocol.md), [Azure IoT Hub device twin connector](../connectors/azure-twin/README.md) |

Decided by Noah Grant on 2026-12-04, split from the AWS IoT Device Shadow connector on 2026-12-20.

## Summary

A fleet whose devices already connect to Azure IoT Hub can carry IoF's messages in each device's twin. The device reports in a reported-properties patch over the MQTT connection it already holds to IoT Hub, and takes its flag set from a desired-properties patch. IoF's connector learns of each report from the hub's twin change events, read from its Event Hubs-compatible endpoint, calls IoF, and writes the answer into the twin's desired properties with the service's REST API. The device server is the one the fleet already uses (IOF-67), and neither the server nor the agent's core changes (IOF-82, IOF-83). It costs a twin mode in the Zephyr MQTT transport beside its shadow mode, a connector of its own, and a third more bytes on the link, since a twin holds JSON and the messages travel as base64.

## Problem

The [MQTT connector](../connectors/mqtt/README.md) needs topics of IoF's own on a broker the fleet runs, and IoT Hub is not a general broker: a device may use only IoT Hub's own topics, and a service never subscribes to a device's. The device side must speak IoT Hub's twin topics, and the connector must reach the twins through the service side of the hub: its REST API and its event stream.

## Requirements

### Goals

- IOF-140: IoF includes a connector for Azure IoT Hub device twins, which passes the connector tests against a local stand-in for the service.
- IOF-141: no test uses a real hub. Tests use stand-ins; a person runs the connector against a test hub of their own.
- IOF-82: the connector needs no change to the server or the connector interface.
- IOF-62, IOF-83: the device side is a mode of the Zephyr MQTT transport, on the application's own client, with no change to the agent's core.
- IOF-137: the mode works on MQTT 3.1.1 and MQTT 5.
- IOF-138: the firmware developer names the key; IoF sets no default.

### Non-goals

- The Azure IoT device SDK on the device. The transport reads and writes the documents itself, so the firmware adds no library.
- Module twins. The connector skips their change events; a device's IoF messages live in its device twin.
- Reading the rest of the twin. The application keeps its own state under its own keys.
- A run against a real hub in CI.

## Constraints

- **IoT Hub's twin topics are fixed and name no device**: the connection is the device's. A device patches its reported properties on `$iothub/twin/PATCH/properties/reported/?$rid=<rid>`, asks for its full twin on `$iothub/twin/GET/?$rid=<rid>`, and IoT Hub answers each on `$iothub/twin/res/<status>/?$rid=<rid>`, with 204 for a patch taken and 200 with the twin for a GET. Desired-properties patches arrive on `$iothub/twin/PATCH/properties/desired/?$version=<n>` ([Communicate with an IoT hub using MQTT](https://learn.microsoft.com/azure/iot-hub/iot-mqtt-connect-to-iot-hub)).
- **A device's client ID is its device ID**, and its user name is `<hub host>/<device ID>/?api-version=2021-04-12`. The application sets both, with its signature or certificate.
- **A twin holds JSON**, and its sections, its keys and its string values have size limits ([Understand and use device twins in IoT Hub](https://learn.microsoft.com/azure/iot-hub/iot-hub-devguide-device-twins#device-twin-size)): each string value is at most 4 KB, and the desired properties together at most 32 KB. A key may not hold `.`, `$`, a space or a control character. A flag set and a report are bytes, so they travel as base64.
- **A desired patch reaches only a connected device.** One written while the device is away is not sent when it returns; the device must ask for its full twin.
- **The service sees reported changes only through the hub's twin change events**, which IoT Hub sends to an endpoint when a route with the data source *Device Twin Change Events* asks for them. None exists by default ([IoT Hub message routing](https://learn.microsoft.com/azure/iot-hub/iot-hub-devguide-messages-d2c)). Each event carries the application properties `iothub-message-schema` (`twinChangeNotification`), `opType`, `deviceId`, and `moduleId` for a module twin, and its body holds the changed section with the twin's version ([Event formats](https://learn.microsoft.com/azure/iot-hub/iot-hub-non-telemetry-event-schema#device-twin-change-events)).
- **Rates are throttled** ([IoT Hub quotas and throttling](https://learn.microsoft.com/azure/iot-hub/iot-hub-devguide-quotas-throttling)): IoT Hub answers 429 to a twin write over its tier's rate.

## Architecture

```
application ── its own mqtt_client ── IoT Hub ── route: twin change events
     │ every event                     ▲    ▲            │ Event Hubs-compatible endpoint
     ▼                                 │    │            ▼
 iof/mqtt.h, twin mode                 │    └─ REST: PATCH /twins/{id} ── connector ── IoF
     │ iof_core_*                      │                                    ▲
 agent core                            └── desired patch ─── (the hub) ─────┘
```

The device publishes its report as a reported patch. IoT Hub takes it, answers 204, and routes a twin change event. The connector reads the event from the endpoint, takes the report from it and calls IoF's check-in call. It writes IoF's answer with `PATCH /twins/{id}`, and IoT Hub sends the device the desired patch.

## Design

### The document

The firmware developer and the operator choose one key, such as `iof`:

| Where | Written by | Value |
|---|---|---|
| `properties.reported.<key>` | The device, as the patch `{"<key>":{"report":"<report>","token":"<rid>"}}` | Its report in base64, or `""` for a check-in with nothing to report, and the `$rid` of the patch, so that every check-in changes the twin |
| `properties.desired.<key>` | The connector, as the REST body `{"properties":{"desired":{"<key>":"<set>"}}}` | A flag set in base64, exactly as IoF signed it, or `""` when IoF refused the report |
| `<key>` of a desired patch, and `desired.<key>` of the full twin | IoT Hub | The desired value, which the device takes |

The device ID is the twin's device ID.

The token is there because the connector sees a check-in only as a twin change event, and Microsoft's documentation does not say that a patch which changes no value raises one. Without it, every check-in with nothing to report, and every report sent again, would be the same patch as the last, and might never reach IoF. The stand-in raises no event for such a patch, so the tests hold the design to that reading. The design also takes a change event to carry the patch as the device wrote it, with the report beside the token; only a run against a real hub can confirm that.

### The connector

`connectors/azure-twin` is its own Cargo workspace and reuses the MQTT connector's library through a path dependency, for the check-in calls and their rules, as the shadow connector does. It has two seams, each a trait with a stand-in:

- **`ChangeFeed`** gives each twin change event and is told when one is handled. The real one reads every partition of the endpoint with `azure_messaging_eventhubs`, in a consumer group the operator names, and records the last event handled in each partition in a checkpoint file the operator names, so a restart reads on from there. Without a checkpoint it starts at the newest event, since the oldest would replay the endpoint's whole retention as check-ins. One connector reads the feed, so a file does, and Event Hubs' blob checkpoint store, which needs a storage account, is not used.
- **`TwinApi`** writes a desired patch. The real one calls `PATCH https://<host>/twins/{id}?api-version=2021-04-12`, signed with a shared access signature from the hub's connection string.

An event that is not a twin change, or is a module twin's, is skipped. One without `deviceId` is logged and skipped. An event whose body has a string at `properties.reported.<key>.report` is a check-in from that device; one without is not, such as the connector's own desired write and the application's other properties. IoF's answer is written once per answer, in order. A write IoT Hub refuses with a 4xx is logged and not tried again; a 429, a 5xx or no answer is tried again with waits doubling from `--retry-ms` to `--retry-max-ms`, five times in all, then logged. Either way the device keeps the set it holds, and IoF offers the new one at the next check-in.

### Size

The operator sets `--max-desired-bytes` to what the hub takes for one desired patch, within its limits on a string value and on the desired properties, or to less. A set whose patch is over it is not written, and is logged with the device, the patch's size and the limit. IoF sets no maximum of its own, and the option has no default, since IoT Hub's limits may change.

### The device: the MQTT transport's twin mode

`struct iof_mqtt_config` gains `twin`, a pointer that is null in the plain and shadow modes:

```c
struct iof_mqtt_twin {
	const char *key;
};
```

In twin mode the topics are IoT Hub's, so `check_in_topic` and `flag_set_topic` must be null: they are the same for every device, so a topic the developer could set would only be a way to get it wrong. The key is required, and may not hold `"`, `\`, `.`, `$`, a space or a control character; there is no default (IOF-138). `iof_mqtt_init` gives `-EINVAL` for a configuration with both a shadow and a twin, and `-ENOTSUP` for a twin in a build without `CONFIG_IOF_MQTT_TWIN`. `CONFIG_IOF_MQTT_TWIN_DOCUMENT_SIZE`, which has no default, bounds a document the mode sends or takes, the full twin included, twice in RAM; a build with both modes sizes the shared buffers to the larger.

- **Subscription**: one SUBSCRIBE of `$iothub/twin/PATCH/properties/desired/#` and `$iothub/twin/res/#`, under the transport's message ID. Twin topics match by their start, as their query part varies; the plain and shadow modes keep exact matching.
- **The full twin**: on each connection where the subscription stands, a granted SUBACK or a kept session's CONNACK, the transport asks for the full twin at QoS 0, since a desired patch written while the device was away is not sent again. A 200 answer carrying that request's `$rid` gives `desired.<key>`, taken as a patch's is.
- **Check-in**: the transport writes `{"<key>":{"report":"<report>","token":"<rid>"}}` and publishes it to the reported topic with a new `$rid` each time, which the token repeats. While it waits, another check-in is busy, as in the other modes. A report whose patch does not fit gives `IOF_ERR_TOO_SMALL` and stays pending.
- **Delivery**: a 2xx answer carrying the check-in's `$rid` delivers the report and is server contact. A 4xx, 429 or 5xx carrying it leaves the report pending, and so does a PUBACK refused on MQTT 5. The PUBACK alone delivers nothing. An answer whose body is larger than the buffer still counts, as its status and `$rid` are in the topic.
- **Flag sets**: the transport reads `<key>` from each desired patch, decodes it into `CONFIG_IOF_RECEIVE_BUFFER_SIZE` and hands it to the core on the system work queue. It drops a patch without the key, one whose value is `""`, and one carrying the set the core last took, as the shadow mode does. An answer topic that is not `res/<three digits>/?…$rid=…` is dropped.

The envelope is `src/document.c`'s, which both modes share. The core does not change.

## Alternatives considered

- **IoT Hub's own SDKs on the device.** They need a second MQTT layer or glue to the application's Zephyr client, and add code for a document of one key.
- **Polling the twins from the connector.** A query per device per interval costs the hub's query quota and delays each report by the interval; the change events come at once and cost one route.
- **Device-to-cloud messages for the report.** A report would bypass the twin, so the fleet would keep two channels, and IoT Hub would not hold the last report for the device or the operator to see.
- **Sharing the signature code with `iof convert azure-twin`.** The connectors share no code with `server/`, and `iof-cli` is published on its own, so sharing would pull the CLI into the connector or add a published package for forty lines. `src/hub.rs` is a copy instead. Both copies' tests check the same two signatures, which pin the signing for those inputs only, so a change to one copy's signing belongs in both.
- **Delivery on the PUBACK.** IoT Hub acknowledges a publish whose patch it may still refuse, for its size or its keys, and the connector would never see the report.
- **One document mode set by topic patterns, for shadows and twins.** IoT Hub's answers carry their status and `$rid` in the topic, which no pattern of the shadow mode's kind expresses.

## Failure modes and risks

| Failure | Effect | Handling |
|---|---|---|
| No route sends twin change events to the endpoint | The connector sees no report | The [connector guide](../docs/connector.md#azure-iot-hub-device-twins) says to add one; a route of any kind also stops the built-in endpoint taking messages that match no route, so a fleet that reads its telemetry there adds a route for it too |
| A set's patch larger than `--max-desired-bytes` | The device does not get it | The connector logs the device and both sizes |
| IoT Hub throttles or fails a write | The device gets the set later | Tried again with doubling waits, five times; then the next check-in fetches it |
| IoT Hub refuses a write, such as for a value over its limit | The device does not get the set | Logged, not tried again; IoF offers it at the next check-in |
| The device was away when the set was written | No desired patch reaches it | The device asks for its full twin at each connection |
| IoT Hub refuses the device's reported patch | The report is not delivered | The report stays pending and goes again at the next check-in |
| The connector is away when a report is routed | Nothing is lost while the endpoint keeps the event | The checkpoint file; an event older than the endpoint's retention is gone, and the device's next check-in reports again |
| The application uses the twin's topics on the same connection | The transport takes every twin answer and desired patch | The twin's topics are the transport's; the application keeps its state in reported properties it never needs answered, or in a module twin on a connection of its own |
| A full twin larger than the device's buffer | The device cannot take the set from it | It takes the next desired patch; size `CONFIG_IOF_MQTT_TWIN_DOCUMENT_SIZE` for the whole twin |

## Privacy

The twin holds the last flag set and the last report, which the hub stores, as do the change events in the endpoint for its retention. A report carries flag states and the device's fields, nothing more than on the plain topics.

## Security

IoT Hub authenticates each device with its own key or certificate, and a device may read and write only its own twin. The connector holds two secrets, both from the environment and never logged or quoted in an error: the hub's connection string, of a shared access policy with ServiceConnect such as `service`, which can write every twin's desired properties and read the built-in endpoint; and, when the route goes to a separate Event Hubs, that namespace's connection string with Listen. A device's connection string is refused. The agent trusts only a set's signature, so a principal that can write the twin can at worst withhold a set or replay an older one, which the agent refuses as it does on every link.

## Validation

- `connectors/azure-twin`: the documents, the signature against literal vectors shared with `iof convert azure-twin`, the change events' mapping and the checkpoint, unit tests; the connector against the stand-in's feed and REST API and a fake IoF, in process, with a 401, a refused write not tried again, a throttled one tried again, and a set over the limit.
- `connectors/azure-twin/tests/conformance.rs`: the conformance suite against an unchanged `iof-server`, five passes.
- `connectors/azure-twin/tests/programs.rs`: with Docker, both programs and a device on Mosquitto.
- `agent/ports/zephyr/tests/mqtt`: twin mode against the fake broker on `native_sim`, on MQTT 3.1.1 and 5, and a build with both modes.
- `scripts/test-end-to-end-azure-twin.sh`: the device on `native_sim` in twin mode, Mosquitto, the stand-in, the connector and `iof-server`: a flag change reaches the device and its report returns, on MQTT 3.1.1 and 5.
- `connectors/azure-twin/scripts/try-against-azure.sh`: a person runs the conformance suite against a test hub of their own, one check at a time (`--one-at-a-time`), since the checks share device IDs and IoT Hub takes one connection for each device. Never in CI.

## Rollout and back-out

Twin mode is off unless the application sets `CONFIG_IOF_MQTT_TWIN` and gives `twin`. The connector is a program of its own; stopping it stops the sets, and the devices keep the set they hold. Removing the key from the twins' desired and reported properties removes what IoF wrote, and removing the route stops the events.

## References

- [Understand and use device twins in IoT Hub](https://learn.microsoft.com/azure/iot-hub/iot-hub-devguide-device-twins)
- [Communicate with an IoT hub using MQTT](https://learn.microsoft.com/azure/iot-hub/iot-mqtt-connect-to-iot-hub)
- [IoT Hub message routing](https://learn.microsoft.com/azure/iot-hub/iot-hub-devguide-messages-d2c)
- [Read device-to-cloud messages from the built-in endpoint](https://learn.microsoft.com/azure/iot-hub/iot-hub-devguide-messages-read-builtin)
- [Control access to IoT Hub with shared access signatures](https://learn.microsoft.com/azure/iot-hub/authenticate-authorize-sas)
- [IoT Hub quotas and throttling](https://learn.microsoft.com/azure/iot-hub/iot-hub-devguide-quotas-throttling)
