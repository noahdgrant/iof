# Transports: the MQTT and BLE logic that ports share lives in the core folder

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-13 |
| Author | Noah Grant |
| Design | [transports design](../../transports.md) |
| Requirements | IOF-323, IOF-325, IOF-326, IOF-327, IOF-328, IOF-329, IOF-330 |

## Decision

The MQTT rules and the BLE framing that every port shares are code in `agent/core`. It calls the core: it delivers flag sets, records server contact and marks reports delivered. A port supplies what depends on its system, such as a lock and where a flag set is checked.

The code is not one of the core's sources (`agent/core/sources.cmake`), so a firmware builds it only beside a transport that uses it. Nothing in the core calls it.

## Context

The POSIX MQTT transport locks with pthread, and the BLE framing sits in the Zephyr package, so no other port can use either. Ports and the Rust crates will build against the shared interface, so moving it later changes all of them.

`agent/core` already holds the serial framing, built the same way. That framing only encodes and decodes bytes. The MQTT and BLE code also depends on the core, so the folder now holds more than flag behaviour and framing.

## Alternatives

**A folder of its own that depends on the core, such as `agent/link`.** It would keep `agent/core` to flag behaviour, and the dependency would show in the layout. It lost because every port's build and the Rust crates already find code in `agent/core`, and a second folder is a second path for each.

**A copy in each port.** No shared interface to keep. It lost because copies drift in what they send.
