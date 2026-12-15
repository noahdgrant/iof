# Ready-made transports for the common cases

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all which client or stack each transport rides on |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | `agent/core`, `agent/ports`, `agent/rust` |
| Related | [Agent design](agent.md); [MQTT design](mqtt.md); [BLE design](ble.md); [Platforms design](platforms.md); [ESP-IDF design](esp-idf.md); [POSIX design](posix.md); [Rust bindings design](rust-bindings.md) |

## Summary

Each port ships the MQTT, BLE and serial transports most firmware on it needs, so a firmware developer wires one up and writes none. The MQTT rules and the BLE framing move beside the serial framing, where every port and the Rust crates build them. It costs a transport, a sample and CI time to keep for each platform and protocol, so the less common ones wait.

## Problem

Every port runs the same agent core, but only the Zephyr package ships all four transports. A firmware developer on another platform writes the transport before the first flag reaches a device. The MQTT rules on POSIX lock with pthread and the BLE framing sits in the Zephyr package, so no other port can use either.

| Platform | MQTT | BLE | Serial | LwM2M |
|---|---|---|---|---|
| Zephyr | has | has | has | has |
| Linux, NuttX | has | later | IOF-331 | later |
| ESP-IDF | IOF-324 | IOF-329 | has | later |
| FreeRTOS | IOF-325 | later | has | later |
| ThreadX | IOF-326 | later | IOF-332 | later |
| Bare metal | IOF-327 | later | has | later |
| Rust on Embassy | IOF-328 | IOF-330 | has | later |

"Later" is IOF-335 for BLE and IOF-336 for LwM2M.

## Requirements

### Goals

- IOF-323 to IOF-332: the transports of the table, each shipped in its port.
- IOF-333: no transport needs a client or stack that is not open source.
- IOF-334: each is tested in CI with no board, has a sample and is in its guide.
- IOF-82, IOF-83: no change to a connector, the server or what the core does.
- IOF-127, IOF-155: the core stays free of every operating system, and each C port is written in C on it.

### Non-goals

- **BLE on Linux, NuttX, FreeRTOS, ThreadX and bare metal** (IOF-335). The shared framing is what a firmware developer on them builds on until then.
- **LwM2M outside Zephyr** (IOF-336). Checked on 2026-12-13: [Anjay](https://github.com/AVSystem/Anjay) and [Anjay Lite](https://github.com/AVSystem/Anjay-lite) are licensed for non-commercial use, [Wakaama's repository](https://github.com/eclipse-wakaama/wakaama) is archived, and [NetX Duo](https://github.com/eclipse-threadx/netxduo) has no LwM2M add-on.
- **Opening, securing or keeping a connection.** The application owns its network, its client and its radio.

## Constraints

| Constraint | Source |
|---|---|
| The core has no operating system | IOF-127 |
| The consumer sets any value that depends on the product | AGENTS.md |
| Many FreeRTOS and bare metal builds have no heap | [Platforms design](platforms.md) |
| ESP-IDF 5 includes the esp-mqtt client; ESP-IDF 6 takes it from the registry as `espressif/mqtt` | [ESP-IDF 6.0 `components/mqtt`](https://github.com/espressif/esp-idf/tree/v6.0/components/mqtt) |
| Each BLE chip needs its maker's radio controller, which is often not open source | The chips |

## Architecture

```mermaid
flowchart TD
    A[Application's client or stack] --> P[Port's transport]
    P --> S[Shared MQTT rules, BLE framing or serial framing in agent/core]
    P --> T[Port's task or main loop]
    S --> C[Agent core]
    T --> C
```

| Part | Folder | May depend on |
|---|---|---|
| Shared MQTT rules, BLE framing and serial framing | `agent/core` | Core and C99 |
| A C transport | its port in `agent/ports` | The shared part, the port and the client or stack of the table below |
| A Rust transport | `agent/rust` | The bindings, the shared part and, for BLE, TrouBLE |

The shared parts are not in `agent/core/sources.cmake`: a firmware builds one only beside a transport that uses it, as with the serial framing. Unlike that framing, the MQTT rules and the BLE framing call the core. Nothing in the core calls them.

## Design

### What each transport rides on

| Transport | Rides on | Licence | The sample uses |
|---|---|---|---|
| ESP-IDF MQTT | The application's esp-mqtt client | Apache-2.0 | The same |
| FreeRTOS, ThreadX and bare metal MQTT | Any client, through functions the firmware supplies | The firmware's choice | [coreMQTT](https://github.com/FreeRTOS/coreMQTT), MIT |
| Rust MQTT | Any client, through calls the firmware makes | The firmware's choice | [rust-mqtt](https://github.com/obabec/rust-mqtt), Apache-2.0 |
| ESP-IDF BLE | [NimBLE](https://github.com/apache/mynewt-nimble), which ESP-IDF includes | Apache-2.0 | The same |
| Rust BLE | [TrouBLE](https://github.com/embassy-rs/trouble), with any controller it takes | Apache-2.0 or MIT | TrouBLE with Nordic's SoftDevice Controller |
| Linux, NuttX and ThreadX serial | A file descriptor, or functions the firmware supplies | None added | The same |

### Shared MQTT rules

[`iof/mqtt_link.h`](../agent/core/include/iof/mqtt_link.h) and `src/mqtt_link.c` in `agent/core` hold what the [POSIX transport](posix.md#transports) does today: the topics `ROOT/<device ID>/check-in`, `flag-set` and `refusal`, one report in flight, delivery and server contact on the PUBACK, and an empty check-in only when the firmware asks. The caller owns the instance and gives it:

| Given | What it is |
|---|---|
| Publish function | Publishes one message at QoS 1, not retained |
| Root and device ID | As on POSIX. No default |
| Report buffer and topic buffer | Sized by the firmware. The shared part uses no heap |
| Lock and unlock | Both or neither. Neither where one thread makes every call |
| Deliver function | Takes a whole flag set to be checked. With none, the set goes to `iof_core_receive` in the caller's thread |

A call says that the client gave up on a publish, after a lost connection or an MQTT 5 PUBACK of 0x80 or more: the wait ends and the report stays pending. A firmware whose client does not resend makes this call, or the next report is refused as busy.

The POSIX transport is built on these rules, with its interface unchanged. It allocates the topic buffer and supplies a pthread mutex.

### MQTT on FreeRTOS, ThreadX and bare metal

Each port adds a thin layer over the shared rules: `iof/freertos_mqtt.h`, `iof/threadx_mqtt.h` and `iof/baremetal_mqtt.h`. It supplies the lock (none on bare metal) and the port's deliver call, so the port's task or main loop checks each set and calls `iof_core_tick`. The firmware passes its client's publish function, what arrives and each PUBACK. It does not call the port's report send, which would deliver a report the broker has not acknowledged.

The samples run on the computer, on the FreeRTOS POSIX port, the ThreadX Linux port and a bare metal main loop, so they reach a broker with no board and no embedded network stack. Each port's guide says how to wire the same calls to a client on a device.

### MQTT on ESP-IDF

`iof/esp_idf_mqtt.h` behaves as the [Zephyr transport](mqtt.md): the application passes it its client's events, and it subscribes on each connection unless the session is kept and it has seen its subscription granted, collects a flag set that arrives in several events into the receive buffer, and counts delivery on the event that reports the PUBACK. It is built on the shared rules and the FreeRTOS task. It is off unless `CONFIG_IOF_MQTT` is set, so a firmware without it does not take the client. The component depends on the client ESP-IDF 5 includes, or on `espressif/mqtt` from ESP-IDF 6.

### MQTT in Rust

`agent/rust/mqtt-link` wraps the shared rules, built by the target's C compiler as [`serial-link`](../agent/rust/serial-link/src/lib.rs) builds the framing. It knows no client and no executor: the firmware publishes what it hands over and passes it what arrives, each PUBACK and a publish given up on. It is not published to crates.io, as `serial-link` is not. The sample, `samples/embassy/mqtt`, runs on the STM32L476 Discovery kit over Ethernet on its USB port, with rust-mqtt on MQTT 5, the address the computer's DHCP gives it, and the platform of the serial sample. Its build takes the broker's address and the topic root, neither with a default. Its MQTT session, `src/session.rs`, also builds into a program on a computer (`agent/rust/mqtt-link/examples`), which the checks run against Mosquitto, the MQTT connector and `iof-server`.

### Shared BLE framing

[`iof/ble_link.h`](../agent/core/include/iof/ble_link.h) and `src/ble_link.c` in `agent/core` hold the chunks, opcodes and contact rules of the [BLE design](ble.md). The caller owns the instance, gives it the two buffers, and makes one call at a time. The Zephyr transport is built on them. `IOF_ERR_BUSY`, which they share with the ports, is defined in [`iof/busy.h`](../agent/core/include/iof/busy.h).

### BLE on ESP-IDF

`iof/esp_idf_ble.h` registers the service of the [BLE design](ble.md) with NimBLE. The application owns the NimBLE host and passes the transport its connection events. The calls match the Zephyr transport's: start with the device ID, start and stop advertising with the firmware's parameters, and send a report. A flag set is checked off the NimBLE host task, on a task of the transport's own, so a write during the check is answered with an ATT error as the design says. The task's stack size and the report buffer size are settings with no default. Encryption is required only when the firmware sets it, and then, because NimBLE cannot require it of a subscription, the transport notifies nothing until the link is encrypted ([ADR](transports/decisions/2026-12-14-esp-idf-ble-subscription.md)). The task also calls `iof_core_tick`, every `CONFIG_IOF_TICK_S` seconds, so a firmware that uses only BLE does not start the [FreeRTOS task](platforms.md#freertos-task). It is off unless `CONFIG_IOF_BLE` is set. Bluedroid is not supported.

### BLE in Rust

`agent/rust/ble-link` is the same service on TrouBLE, over the shared framing. The radio controller is the firmware's: the crate is generic over it. The sample, `samples/embassy/ble`, runs on an nRF52833 board. It fills in the platform of the [Rust bindings](rust-bindings.md) for that chip, with flash writes scheduled around the radio, the reset reason as the crash test and RAM a reset keeps for the read marks.

### Serial on Linux, NuttX and ThreadX

The frames and the rules are those of the [serial example transport](agent.md#serial-example-transport).

- **POSIX:** `iof/posix_serial.h`, from the links of the Linux and NuttX samples. The firmware opens and configures the port, passes its file descriptor, and calls one step function from a thread of its choosing, which reads, ticks and sends.
- **ThreadX:** `iof/threadx_serial.h`, from the link of the ThreadX sample, with the interface of the FreeRTOS one. The sample's fixed stack and queue sizes become settings with no default.

The samples use the port's transport and keep no link of their own.

## Alternatives considered

**Every transport on every platform.** A full table is easy to explain. It lost because each cell is code, a sample and CI to keep, IoF has no users yet, and no open-source LwM2M client is there to build on.

**Adapt each popular client by name, such as coreMQTT and NetX Duo.** Less wiring for the developer. It lost because a firmware on these kernels may run any client, and the wiring is a publish function and two calls. ESP-IDF is named because nearly every firmware on it uses the client it comes with.

**The shared parts in a folder of their own that depends on the core.** `agent/core` would keep to flag behaviour. It lost because every build already finds code in `agent/core`, and a second folder is a second path for each.

**A LwM2M adapter for Anjay.** It serves firmware that already runs Anjay. It lost because IoF's samples and CI would depend on a licence that stops covering them when IoF is used commercially.

**Copy the MQTT rules and the BLE framing into each port.** No shared code to design. It lost because the copies would drift in what they send.

**A BLE transport on FreeRTOS over functions the firmware supplies.** It is less than a stack-specific one and more than the framing. It lost for now because the framing already is that: a developer adds a GATT service around it.

## Failure modes and risks

| Failure | Detection | Behaviour | Reach |
|---|---|---|---|
| The client drops a publish and the firmware does not say so | Sends return busy | The report stays pending until the transport starts again | One device |
| A flag set is larger than the receive buffer | The transport | Dropped, and offered again at the next check-in | One device |
| The lock is left out and two threads call | **None** | The calls race | A build |
| A client or stack changes its interface | CI, at the pinned version | The check fails | A change request |
| The radio stops the CPU during a flash write on a BLE chip | The sample's board run | The sample schedules writes with the controller | A build |

## Privacy

The transports carry flag sets and reports and store nothing of their own. MQTT topics and the BLE service show the device ID, as the [MQTT](mqtt.md) and [BLE](ble.md) designs say.

## Security

**New entry points:** bytes from a broker, a BLE central or a serial line on platforms that had none. The core checks a flag set's signature before it trusts any byte. What a stranger can do over BLE is as the [BLE design](ble.md) says. The clients and stacks are the application's, and so is keeping them up to date.

## Validation

| Transport | In CI | On a board, by hand |
|---|---|---|
| Shared MQTT rules | On Linux with no threads library, with a fake client | None |
| Shared BLE framing | On Linux with no Zephyr; the Zephyr BLE tests and end-to-end tests pass unchanged | None |
| FreeRTOS, ThreadX and bare metal MQTT | The sample against Mosquitto, the MQTT connector and `iof-server` | None |
| ESP-IDF MQTT | The sample on QEMU, over its emulated Ethernet, against the same three | An ESP32 over Wi-Fi |
| Rust MQTT | The crate against the same three on the computer; the sample builds | The STM32L476 Discovery kit |
| ESP-IDF BLE | The transport's logic against stand-ins for NimBLE; the sample builds | An ESP32 and a BLE gateway |
| Rust BLE | The transport's logic on the computer; the sample builds | An nRF52833 board and a BLE gateway |
| POSIX serial | The Linux sample, and a test device on NuttX's simulator, against the serial connector | The STM32L476 Discovery kit, on NuttX |
| ThreadX serial | The transport's tests and a test device on ThreadX's Linux port, the device against the serial connector | The STM32L476 Discovery kit |

No radio runs in CI for ESP-IDF or Rust BLE. No document says a board run was made until one was.

## Rollout and back-out

1. The shared MQTT rules and the shared BLE framing.
2. The transports, in any order. The serial ones need neither of the first two.

**Back-out:** each transport is built only by firmware that names it, so removing one changes no other.

## Open questions

None.

## References

- [Protocol design](protocol.md): the messages and the connector interface
- [Custom protocol guide](../docs/custom-protocol.md)
