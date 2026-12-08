<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/logo-dark.svg">
    <img alt="IoF (Internet of Flags)" src="docs/assets/logo-light.svg" width="240">
  </picture>
</h1>

IoF (Internet of Flags): feature flags for IoT devices.

IoF lets you turn new firmware behaviour on and off on devices you can't easily reach. It was designed for devices that sleep, connect over metered links, run firmware of many versions at once, and can't be fixed by hand when a change goes wrong.

**Try it with no hardware:** the [quickstart](docs/quickstart.md) turns a flag on and shows a simulated device change, with only Docker and this repository.

The requirements and four designs are in this repository, and the work is tracked in [issues](https://github.com/noahdgrant/iof/issues) under the MVP milestone.

## What it does

- **On/off flags** that enable new behaviour, off by default.
- **Targeting** all devices, named groups or single devices, with limits by firmware version and hardware revision.
- **Signed flag sets**, one per device, that a device verifies before it changes anything.
- **Revert on the device.** A new flag is on trial until the firmware confirms it worked. A crash or a long loss of contact turns it off again, with no help from the server.
- **A kill switch**, a change log, and an API and command-line tool for operators.
- **Your existing connection.** Devices keep talking to the device server they already use. A small connector passes IoF's messages through it. LwM2M comes first, and nothing in IoF depends on the protocol.
- **Self-hosted.** One server program and one data file.

## How it fits together

```mermaid
flowchart LR
    O[Operator or CLI] --> S[IoF server]
    S <--> C[Connector in your device server]
    C <--> D[Device: IoF agent]
```

<!-- sorted:start -->

| Part | Language | Folder |
|---|---|---|
| Bare metal layer for the chip struct ([design](design/platforms/v1.md), [guide](docs/bare-metal.md)) | C | `agent/ports/baremetal` |
| Chip struct, filled in per chip ([design](design/platforms/v1.md)) | C | `agent/ports/chip` |
| Connector conformance suite, the tests every connector must pass | Rust | `connectors/conformance` |
| Device agent core, portable | C | `agent/core` |
| ESP-IDF component, on NVS, RTC memory and mbedTLS ([design](design/esp-idf/v1.md)) | C | `agent/ports/esp-idf` |
| ESP-IDF sample that checks in with IoF and lights an LED from a flag ([guide](samples/esp-idf/serial/README.md)) | C | `samples/esp-idf/serial` |
| Example connector for BLE: a gateway with BlueZ, or a Zephyr board as the radio | Rust | `connectors/ble-gateway` |
| Example connector for MQTT | Rust | `connectors/mqtt-example` |
| Example connector for a TCP line protocol | Python | `connectors/python-example` |
| Example transport and connector for a serial link ([guide](docs/custom-protocol.md)) | C, Python | `agent/examples/serial`, `connectors/serial-example` |
| FreeRTOS layer for the chip struct ([design](design/platforms/v1.md)) | C | `agent/ports/freertos` |
| FreeRTOS sample that checks in with IoF and lights an LED from a flag ([guide](samples/freertos/serial/README.md)) | C | `samples/freertos/serial` |
| IoF server and `iof` command-line tool | Rust | `server` |
| Linux sample: a program whose greeting changes with a flag, over the serial link ([guide](samples/linux/serial/README.md)) | C | `samples/linux/serial` |
| NuttX sample: an LED on a flag on the STM32L476 Discovery kit ([guide](samples/nuttx/serial/README.md)) | C | `samples/nuttx/serial` |
| POSIX platform layer for Linux and NuttX ([design](design/posix/v1.md)) | C | `agent/ports/posix` |
| Phone gateway library for Android apps, with an example app ([guide](connectors/phone/README.md)) | Java | `connectors/phone` |
| Reference connector for Eclipse Leshan | Java | `connectors/leshan` |
| Rust bindings to the agent core, with a serial transport and an Embassy example ([guide](agent/rust/examples/stm32l476-disco/README.md)) | Rust | `agent/rust` |
| Sample firmware with no operating system, which lights an LED from a flag ([guide](samples/baremetal/serial/README.md)) | C | `samples/baremetal/serial` |
| ThreadX layer for the chip struct ([design](design/platforms/v1.md)) | C | `agent/ports/threadx` |
| ThreadX sample: an LED on a flag on the STM32L476 Discovery kit ([guide](samples/threadx/serial/README.md)) | C | `samples/threadx/serial` |
| Zephyr gateway's radio, a BLE GATT client that relays to the gateway program | C | `gateways/zephyr` |
| Zephyr package, added from `west.yml` ([guide](docs/zephyr.md)) | C | `agent/zephyr` |

<!-- sorted:end -->

Agents for more platforms, more transports, roles and a web interface are planned for after the MVP ([requirements v2.1](requirements/iof/v2.1.md)).

## Read more

- [Install guide](docs/install.md): run IoF on your own machine.
- [Connector guide](docs/connector.md): connect your device server to IoF.
- [FreeRTOS sample](samples/freertos/serial/README.md): turn on a board's LED with `iof`.
- [ESP-IDF sample](samples/esp-idf/serial/README.md): the same on an ESP32.
- [Embassy example](agent/rust/examples/stm32l476-disco/README.md): the same from Rust firmware.
- [Agent skills](skills/README.md): teach a coding agent to operate IoF, add the agent to firmware or write a connector.
- [Custom protocol guide](docs/custom-protocol.md): carry IoF over a protocol of your own, with a worked example over a serial link.
- [Release guide](docs/release.md): how a release is made, with release-please.
- [Hardware tests guide](docs/hardware-tests.md): set up the board and its Raspberry Pi, and run the board test.
- [Requirements v2.1](requirements/iof/v2.1.md): what IoF must do, the MVP and what follows it.
- [Protocol design](design/protocol/v1.2.md): the messages and the connector interface.
- [Agent design](design/agent/v1.4.md): the device side, including crash detection and storage.
- [ESP-IDF design](design/esp-idf/v1.md): the agent on ESP-IDF, with NVS and the reset reason, tested on QEMU.
- [Rust bindings design](design/rust/v1.1.md): how a Rust firmware uses the C agent core.
- [Rust agent guide](agent/rust/README.md): use the agent in a Rust firmware.
- [Server design](design/server/v1.2.md): how flags are resolved, signed and delivered.
- [Rust design](design/rust/v1.md): the client crate for the operator API, which `iof` uses.
- [BLE design](design/ble/v1.1.md): carrying flag sets and reports to devices with no IP through a gateway.
- [Roles design](design/roles/v1.1.md): roles made of permissions, limits to device groups and owned flags, flag owners and teams.
- [Web UI design](design/ui/v1.md): the pages `iof-server` serves under `/ui`, OIDC sign-in, and changing flags with confirmation.
- [Connector conformance suite](connectors/conformance/README.md): how to test a connector, and the adapter it ships for the tests.
- [Research](research/) and the [roadmap](research/2026-11-18-iot-feature-flags-roadmap.md): the survey of existing flag systems and the reasoning behind this one.

## Licence

[Apache-2.0](LICENSE).
