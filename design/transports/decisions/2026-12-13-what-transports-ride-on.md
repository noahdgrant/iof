# Transports: shared rules in the core folder, and the application's own client

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-13 |
| Author | Noah Grant |
| Design | [transports design](../../transports.md) |
| Requirements | IOF-323, IOF-324, IOF-325, IOF-326, IOF-327, IOF-328, IOF-329, IOF-330, IOF-331, IOF-332, IOF-333 |

## Decision

The MQTT rules and the BLE framing are shared code in `agent/core`, built only beside a transport that uses them, as the serial framing is.

Every transport rides on what the application already runs. ESP-IDF's use esp-mqtt for MQTT and NimBLE for BLE. MQTT on FreeRTOS, ThreadX, bare metal and Rust takes any client through functions or calls, and the C samples use coreMQTT. Rust BLE uses TrouBLE with any controller.

The serial transports that ship in a port are supported ones, not only an example to copy.

## Context

The POSIX MQTT transport already takes any client through a publish function, and the BLE framing uses no Zephyr API. Firmware on FreeRTOS, ThreadX and bare metal has no one client that most use, while firmware on ESP-IDF mostly uses what ESP-IDF includes.

## Alternatives

**Adapt coreMQTT, NetX Duo and others by name.** Less wiring for the developer. It lost because it is one transport for each client on each kernel, and the wiring left is small.

**A copy of the rules in each port.** It lost because copies drift in what they send.

**Keep the serial transports as examples.** Less to promise. It lost because a developer adopting IoF needs one that works and is kept working.
