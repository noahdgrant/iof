# AWS IoT Device Shadow: a report is delivered when the service accepts it

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-20 |
| Author | Noah Grant |
| Design | [AWS IoT Device Shadow design](../../aws-shadow.md#the-device-the-mqtt-transports-shadow-mode) |
| Requirements | IOF-62, IOF-139 |

## Decision

A report is delivered, and the device has made server contact, when the shadow's `update/accepted` carries the `clientToken` of the device's last check-in. `update/rejected` carrying it leaves the report pending, as does a PUBACK refused on MQTT 5. The PUBACK ends only the wait for the message ID, so the next check-in can go; it delivers nothing. A token from an earlier check-in is ignored. A reconnection does not end the wait for the accepted document, since the service may answer an update sent before it.

## Context

On the plain topics the broker's PUBACK delivers the report, because the broker hands every check-in to the connector. AWS IoT acknowledges a publish to `update` before the shadow service has checked it, and the service can still reject it, for its size or its version, so the connector would never see a report the device took as delivered.

## Alternatives

- **The PUBACK**, as on the plain topics: it loses every report the service rejects.
- **Waiting for the accepted document before the next check-in.** An accepted document lost, or too large for the device's buffer, would stop the device checking in. Sending the report again costs one more call to IoF, which already ignores a report it has.
