# AWS IoT Device Shadow: a repeated delta is dropped

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-20 |
| Author | Noah Grant |
| Design | [AWS IoT Device Shadow design](../../aws-shadow.md#the-device-the-mqtt-transports-shadow-mode) |
| Requirements | IOF-19, IOF-139 |

## Decision

The transport drops a delta that carries, byte for byte, the set the core last took, and one whose value is `""`. A set the core could not store, with `IOF_ERR_STORE`, is not remembered, so the same set is taken again when it comes again.

## Context

The set in `desired` and the report in `reported` always differ, so the shadow always has a delta. If the service publishes it after an update with only `reported` state, which AWS's documentation leaves open, every report brings the same set back. The core reports every set it receives, even one it already holds, so the device would report and take the set again without end.

## Alternatives

- **The connector removing the set from `desired` once the device holds it.** The connector would have to read reports, which it never does.
- **Comparing the delta's version.** A restart forgets it, and the set's bytes say the same thing.
- **The device writing the set back into `reported`.** It doubles every report's size.
