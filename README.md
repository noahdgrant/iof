<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/logo-dark.svg">
    <img alt="IoF (Internet of Flags)" src="docs/assets/logo-light.svg" width="240">
  </picture>
</h1>

IoF (Internet of Flags) is feature flags for IoT devices: you ship new firmware behaviour switched off, then turn it on for the devices you choose, and off again, with no firmware update. It is made for devices that sleep, connect over metered links, run many firmware versions at once, and can't be fixed by hand when a change goes wrong.

## Try it

The [quickstart](docs/quickstart.md) turns a flag on and shows a simulated device change what it does. It needs no hardware, only Docker with Compose and this repository.

[![A terminal recording of the quickstart: `iof flag set new-greeting on` is run, the simulated device's greeting changes, and its report shows the flag confirmed.](docs/assets/quickstart.gif)](docs/quickstart.md)

## What it does

- **On/off flags** for new behaviour, off until you turn them on.
- **Targeting** of all devices, named groups or single devices, with limits by firmware version and hardware revision. A group lists its devices, or holds those whose custom fields match.
- **Percentage rollout:** a flag on for a share of all devices or of a group, raised or lowered as you go.
- **Signed flag sets**, one per device, that the device verifies before it changes anything.
- **Revert on the device.** A new flag is on trial until the firmware confirms it worked. A crash, a failure the firmware reports, or too long without server contact turns it off, with no help from the server. The firmware developer sets how long is too long, or "never".
- **Operator tools:** a kill switch, a change log, an API, the `iof` command-line tool and a web UI.
- **[MCP server](docs/mcp.md):** AI agents read and operate IoF with an API key's role and limits.
- **[Webhooks](docs/webhooks.md):** signed calls that tell your other systems of flag changes, kills and device reports.
- **[Decision hooks](docs/decision-hooks.md):** your own services allow or deny a change that would turn a flag on, before it takes effect.
- **[Plugins](docs/plugins.md):** add to the server with WebAssembly components it runs in a sandbox, with only what you grant them, written in any language that builds to one. One ships with the server, off until you turn it on: [rollout schedules](docs/plugins.md#rollout-schedules), which raise a percentage in steps.
- **Access control:** roles, limits to device groups or owned flags, teams, and single sign-on (OIDC) for the web UI.
- **Your existing connection.** Devices keep talking to their device server, and a connector there passes IoF's messages through. The reference connector is for LwM2M (Eclipse Leshan), and the server depends on no device protocol.
- **Projects:** one server serves several independent products, each with its own flags, devices, access and signing key.
- **Self-hosted** and open source: one server program and one data file.

### What it doesn't do

- **Reach a device before its next check-in.** A change, a kill included, waits until then.
- **Carry values.** A flag is on or off, so there are no strings, numbers or A/B experiments.
- **Halt a rollout** from health data by itself.
- **Update firmware.** It turns on behaviour the firmware already has.
- **Run as a hosted service**, or claim compliance with any regulated industry's standards.
- **Include a connector for AWS IoT or Azure IoT Hub.**

## How the parts fit together

```mermaid
flowchart LR
    O[Operator or CLI] --> S[IoF server]
    S <--> C[Connector in your device server]
    C <--> D[Device: IoF agent]
```

## Where to start

**Operator:** the [install guide](docs/install.md) runs IoF on your own machine and makes your first key.

**Firmware developer:** start with your platform. The samples that need a board use the STM32L476 Discovery kit, except ESP-IDF's, which uses an ESP32.

<!-- sorted:start -->

| Platform | Start here |
|---|---|
| Bare metal, with no operating system | [Guide](docs/bare-metal.md) and [sample](samples/baremetal/serial/README.md) |
| ESP-IDF | [Sample](samples/esp-idf/serial/README.md) |
| FreeRTOS | [Sample](samples/freertos/serial/README.md) |
| Linux | [Sample](samples/linux/serial/README.md), which needs no hardware |
| NuttX | [Sample](samples/nuttx/serial/README.md) |
| Rust | [Guide](agent/rust/README.md) and [Embassy example](agent/rust/examples/stm32l476-disco/README.md) |
| ThreadX | [Sample](samples/threadx/serial/README.md) |
| Zephyr | [Guide](docs/zephyr.md) |

<!-- sorted:end -->

**Integrator:** the [connector guide](docs/connector.md) connects your device server to IoF, and the [conformance suite](connectors/conformance/README.md) tests the result.

If your devices speak a protocol of your own, the [custom protocol guide](docs/custom-protocol.md) covers both the device and the device server. [Agent skills](skills/README.md) teach a coding agent the work of each of these three.

**Protocols:** these are the ways a device reaches IoF. A reference connector is one to run, an example is one to copy, and each end-to-end test here runs a device program against `iof-server`, with no board.

<!-- sorted:start -->

| Protocol | On the device | At the device server | How far it's taken | Start here |
|---|---|---|---|---|
| A protocol of your own | You write the transport. The FreeRTOS and ThreadX ports carry messages to the core, so there you write only the link | You write the connector | Guide only, with the serial link as its worked example. The [conformance suite](connectors/conformance/README.md) tests your connector | [Custom protocol guide](docs/custom-protocol.md) |
| BLE through a Linux or Zephyr gateway | Agent transport on Zephyr only | [BLE gateway](connectors/ble-gateway/README.md), itself the device server, on BlueZ or with a [Zephyr board](gateways/zephyr/README.md) as its radio | Example. Conformance suite, and end-to-end tests on `native_sim` and on Zephyr's simulated radio. No test runs the BlueZ radio, and no run on a real radio is recorded | [Zephyr guide](docs/zephyr.md#6-or-connect-it-over-ble) and [gateway](connectors/ble-gateway/README.md) |
| BLE through a phone | The same Zephyr transport | [Phone gateway library](connectors/phone/README.md) in an Android app, which is the connector. None for iOS | Library with an example app. Conformance suite on emulated devices, but no end-to-end test with the agent. No test runs the Android code, and no run on a phone is recorded | [Phone gateway](connectors/phone/README.md) |
| LwM2M 1.0 and 1.1 | Agent transport on Zephyr only | [Leshan connector](connectors/leshan/README.md) in an Eclipse Leshan server | Reference connector. Its own tests, not the conformance suite, and an end-to-end test on `native_sim`. [Has passed](research/2026-12-04-signing-cost-spike.md) on the STM32L476 Discovery kit with LwM2M 1.1 | [Zephyr guide](docs/zephyr.md#5-connect-it-to-the-lwm2m-client) and [connector](connectors/leshan/README.md) |
| MQTT 3.1.1 and 5 | Agent transport on Zephyr, and [one for Linux and NuttX](agent/ports/posix/include/iof/mqtt.h), tested with a fake client and not yet against a broker | [MQTT connector](connectors/mqtt-example/README.md) with a broker such as Mosquitto | Example. Conformance suite and an end-to-end test on `native_sim`, both through Mosquitto. It has a [board test](docs/hardware-tests.md#4-run-the-mqtt-board-test), with no result recorded | [Zephyr guide](docs/zephyr.md#7-or-connect-it-over-mqtt) and [connector](connectors/mqtt-example/README.md) |
| Serial link | [Example transport](agent/examples/serial/README.md) for Zephyr, FreeRTOS (ESP-IDF too), bare metal and Rust. The Linux, NuttX and ThreadX samples have their own link on the same frames | [Serial connector](connectors/serial-example/README.md), which opens the serial ports itself | Example. Conformance suite, and end-to-end tests on `native_sim`, Linux and ESP-IDF on QEMU. Has run on the STM32L476 Discovery kit with [Zephyr](docs/custom-protocol.md#run-it-on-the-board) and [bare metal](samples/baremetal/serial/README.md). No board run is recorded for the other firmware, and the ESP-IDF sample has not run on a real board | [Custom protocol guide](docs/custom-protocol.md#the-worked-example-a-serial-link) |
| TCP line protocol | No agent transport | [Python connector](connectors/python-example/README.md), itself the device server | Example. Conformance suite and unit tests, but no end-to-end test with the agent, and no run on hardware | [Python connector](connectors/python-example/README.md) |

<!-- sorted:end -->

## What is in this repository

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

## Designs and project documents

- [Requirements](requirements/iof/v2.3.md): what IoF must do.
- Designs, which say how:
  - [Protocol](design/protocol/v1.2.md): the messages and the connector interface.
  - [Server](design/server/v1.10.md): how flags are resolved, signed and delivered.
  - [Agent](design/agent/v1.4.md): the device side, including crash detection and storage.
  - [Roles](design/roles/v1.6.md): permissions, limits, flag owners and teams.
  - [Web UI](design/ui/v1.md): the pages under `/ui` and OIDC sign-in.
  - [Projects](design/projects/v1.md): one install for several independent products.
  - [Percentage rollout](design/percentage/v1.md): which devices a percentage takes in.
  - [Rollout schedules](design/rollout-schedules/v1.md): a plugin that raises a percentage in steps.
  - [Webhooks](design/webhooks/v1.md): telling other systems what IoF did.
  - [Decision hooks](design/decision-hooks/v1.1.md): asking other systems before a change takes effect.
  - [Plugins](design/plugins/v1.2.md): the sandbox, the interface, grants and limits.
  - [MCP server](design/mcp/v1.md): the operator API as tools for AI agents.
  - [Custom fields](design/fields/v1.md): labels on devices and flags, and groups defined by them.
  - [Rust client](design/rust/v1.md): the crate for the operator API, which `iof` uses.
  - [Rust bindings](design/rust/v1.1.md): how Rust firmware uses the C agent core.
  - [BLE](design/ble/v1.1.md): reaching devices with no IP through a gateway.
- [Research](research/) and the [roadmap](research/2026-11-18-iot-feature-flags-roadmap.md): the survey of existing flag systems and the reasoning behind this one.
- [Release guide](docs/release.md): how a release is made.
- [Hardware tests guide](docs/hardware-tests.md): set up the test board and run the board tests.

## Licence

[Apache-2.0](LICENSE).
