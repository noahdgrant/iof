# Azure IoT Hub device twins: a crate on the MQTT connector's library

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-20 |
| Author | Noah Grant |
| Design | [Azure IoT Hub device twin design](../../azure-twin.md#the-connector) |
| Requirements | IOF-82, IOF-140 |

## Decision

The connector is a new Cargo workspace, `connectors/azure-twin`, with the package `iof-azure-twin-connector`. It depends on `iof-mqtt-connector` through a path dependency and reuses its library for everything about IoF: `Connector`, `Settings`, `Answer`, `DeviceFields`, `DeviceId`, `ConnectorKey`, `IofUrl` and `Refused`. Its tests use that crate's `test_support` for the fake IoF and Mosquitto. Its own code is the change feed, the twin REST API, the documents, the stand-in and the conformance adapter.

## Context

The MQTT connector already keeps the connector interface's rules: one device's calls in order, the answer table, the retries and the halts. The AWS IoT Device Shadow connector reuses it the same way. A third copy of those rules would drift.

## Alternatives

- **A mode of the MQTT connector or of the shadow connector.** Neither reaches IoT Hub: the hub is no general broker, and a service reads twins through REST and Event Hubs, not MQTT.
- **A shared crate split out of the MQTT connector.** It moves code no other consumer needs; the path dependency gives the same reuse with nothing moved.
