# Azure IoT Hub device twins: a report is delivered on IoT Hub's answer

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-20 |
| Author | Noah Grant |
| Design | [Azure IoT Hub device twin design](../../azure-twin.md#the-device-the-mqtt-transports-twin-mode) |
| Requirements | IOF-83, IOF-140 |

## Decision

A twin-mode check-in is delivered when IoT Hub answers it with a 2xx on `$iothub/twin/res/<status>/?$rid=<rid>`, carrying the check-in's `$rid`; that answer is also server contact. A 4xx, 429 or 5xx carrying it leaves the report pending for the next check-in. The PUBACK alone delivers nothing, and a PUBACK refused on MQTT 5 leaves the report pending. An answer whose body is larger than the buffer still counts, since its status and `$rid` are in the topic.

## Context

IoT Hub acknowledges a publish and then decides whether to take the patch, for its size, its keys and the rate. Only the taken patch becomes a change event the connector sees. Delivering on the PUBACK would lose any report IoT Hub refused.

## Alternatives

- **Delivery on the PUBACK**, as the plain mode does. See above.
- **Waiting for the desired patch that answers the report.** IoF may answer with the set the device holds, which IoT Hub need not send again, and the report would stay pending forever.
