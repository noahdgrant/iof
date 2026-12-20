# AWS IoT Device Shadow: a crate on the MQTT connector's library

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-20 |
| Author | Noah Grant |
| Design | [AWS IoT Device Shadow design](../../aws-shadow.md#the-connector) |
| Requirements | IOF-82, IOF-139 |

## Decision

The connector is a new Cargo workspace, `connectors/aws-shadow`, with the package `iof-aws-shadow-connector`. It depends on `iof-mqtt-connector` through a path dependency and reuses its library for everything about IoF: `Connector`, `Settings`, `Answer`, `DeviceFields`, `DeviceId`, `ConnectorKey` and `IofUrl`. Its own code is the shadow's topics, the documents, its side of the broker, the stand-in and the conformance adapter.

## Context

The MQTT connector already keeps the connector interface's rules: one device's calls in order, the answer table, the retries and the halts. A second copy of them would drift.

## Alternatives

- **A mode of the MQTT connector.** One program would hold two topic layouts and two payload formats, and every option would need saying which mode it belongs to.
- **A shared crate split out of the MQTT connector.** It moves code no other consumer needs yet; the path dependency gives the same reuse with nothing moved.
