<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/logo-dark.svg">
    <img alt="IoF (Internet of Flags)" src="docs/assets/logo-light.svg" width="240">
  </picture>
</h1>

IoF (Internet of Flags) is feature flags for IoT devices: you ship new firmware behaviour switched off, then turn it on for the devices you choose, and off again, with no firmware update. It is made for devices that sleep, connect over metered links, run many firmware versions at once, and can't be fixed by hand when a change goes wrong.

## Try it

The [quickstart](docs/quickstart.md) turns a flag on and shows a simulated device change what it does. Then a device fails the flag's trial and turns it off by itself, and a rollout schedule takes the flag to every device. It needs no hardware, only Docker with Compose and this repository.

To see the web UI, the [demo guide](docs/demo.md) runs IoF with sample flags and simulated devices in one `docker run`, signed in through a test identity provider. It is not for production.

[![A terminal recording of the quickstart: `iof flag set new-greeting on` is run, the simulated device's greeting changes, and its report shows the flag confirmed.](docs/assets/quickstart.gif)](docs/quickstart.md)

## What it does

- **On/off flags** for new behaviour, off until you turn them on.
- **Targeting** of all devices, named groups or single devices, with limits by firmware version and hardware revision. A group lists its devices, or holds those whose custom fields match.
- **Percentage rollout:** a flag on for a share of all devices or of a group, raised or lowered as you go.
- **Freezing a flag:** it stays on for the devices that have it and no other gets it, whatever its settings say, until you unfreeze it.
- **Signed flag sets**, one per device, that the device verifies before it changes anything.
- **Revert on the device.** A new flag is on trial until the firmware confirms it worked, or until a condition the firmware developer set holds, such as a time running or a number of boots with no crash. A crash, a failure the firmware reports, or too long without server contact turns it off, with no help from the server. The firmware developer sets how long is too long, or "never".
- **Flag lifecycle:** close a flag once its behaviour is proven or given up, as kept, which leaves it on, or dropped, which leaves it off, for firmware that still asks. Reopen it if that was wrong, report the stale ones, and check a firmware's flags in its CI, where [a GitHub Action or GitLab CI file](docs/ci.md) creates its new flags, off.
- **Operator tools:** disabling a flag on every device at once, a change log, an API, the `iof` command-line tool and a web UI.
- **[Import and export](docs/import.md):** a project's flags, groups, settings and field values as one file, with a dry run that says what it would change.
- **[AI agents](docs/mcp.md):** agent skills teach a coding agent to work with IoF, and its MCP server lets an AI agent read and operate IoF with an API key's level.
- **[Webhooks](docs/webhooks.md):** signed calls that tell your other systems of flag changes and device reports.
- **[Decision hooks](docs/decision-hooks.md):** your own services allow or deny a change that would turn a flag on, before it takes effect.
- **[Plugins](docs/plugins.md):** add to the server with WebAssembly components it runs in a sandbox, with only what you grant them, written in any language that builds to one. One ships with the server, off until you turn it on: [rollout schedules](docs/plugins.md#rollout-schedules), which raise a percentage in steps.
- **Access control:** four levels (viewer, member, project admin and system admin), teams that own flags, and single sign-on (OIDC) for the web UI.
- **Your existing connection.** Devices keep talking to their device server, and a connector there passes IoF's messages through. IoF includes connectors to copy or adapt, such as one for LwM2M (Eclipse Leshan), and the server depends on no device protocol.
- **Projects:** one server serves several independent products, each with its own flags, devices, access and signing key.
- **Self-hosted** and open source: one server program and one data file.

### What it doesn't do

- **Reach a device before its next check-in.** A change, disabling a flag included, waits until then.
- **Carry values.** A flag is on or off, so there are no strings, numbers or A/B experiments.
- **Update firmware.** It turns on behaviour the firmware already has.
- **Run as a hosted service**, or claim compliance with any regulated industry's standards.

## How the parts fit together

```mermaid
flowchart LR
    O[Operator or CLI] --> S[IoF server]
    S <--> C[Connector in your device server]
    C <--> D[Device: IoF agent]
```

## Where to start

**Operator:** the [install guide](docs/install.md) runs IoF on your own machine and makes your first key, and the [load harness](docs/load.md) measures your servers with a simulated fleet of your size.

**Firmware developer:** start with your platform. [What every firmware does](docs/firmware.md) is the same on all of them. The samples that need a board use the STM32L476 Discovery kit, except ESP-IDF's, which uses an ESP32, and the Embassy BLE sample's, which uses the Qorvo DWM3001CDK.

<!-- sorted:start -->

| Platform | Start here |
|---|---|
| Bare metal, with no operating system | [Guide](docs/bare-metal.md) and samples: [MQTT](samples/baremetal/mqtt/README.md), [serial](samples/baremetal/serial/README.md) |
| ESP-IDF | [Guide](docs/esp-idf.md) and samples: [MQTT](samples/esp-idf/mqtt/README.md), [BLE](samples/esp-idf/ble/README.md), [serial](samples/esp-idf/serial/README.md) |
| Embassy, in Rust | [Guide](agent/rust/README.md) and samples: [BLE](samples/embassy/ble/README.md), [MQTT](samples/embassy/mqtt/README.md), [serial](samples/embassy/serial/README.md) |
| FreeRTOS | [Guide](docs/freertos.md) and samples: [MQTT](samples/freertos/mqtt/README.md), [serial](samples/freertos/serial/README.md) |
| Linux | [Guide](docs/linux.md) and [sample](samples/linux/serial/README.md), which needs no hardware |
| NuttX | [Guide](docs/nuttx.md) and [sample](samples/nuttx/serial/README.md) |
| ThreadX | [Guide](docs/threadx.md) and samples: [MQTT](samples/threadx/mqtt/README.md), [serial](samples/threadx/serial/README.md) |
| Zephyr | [Guide](docs/zephyr.md) and [sample](samples/zephyr/lwm2m) |

<!-- sorted:end -->

**Integrator:** the [connector guide](docs/connector.md) connects your device server to IoF, and the [conformance suite](tests/conformance/README.md) tests the result.

If your devices speak a protocol of your own, the [custom protocol guide](docs/custom-protocol.md) covers both the device and the device server. [Agent skills](skills/README.md) teach a coding agent the work of each of these three.

**Protocols:** these are the ways a device reaches IoF. Every connector in `connectors/` is an example to copy or adapt, and each end-to-end test here runs a device program against `iof-server`, with no board.

<!-- sorted:start -->

| Protocol | On the device | At the device server | How far it's taken | Start here |
|---|---|---|---|---|
| A protocol of your own | You write the transport. The FreeRTOS and ThreadX ports carry messages to the core, so there you write only the link | You write the connector | Guide only, with the serial link as its worked example. The [conformance suite](tests/conformance/README.md) tests your connector | [Custom protocol guide](docs/custom-protocol.md) |
| BLE through a Linux or Zephyr gateway | Agent transport on Zephyr, ESP-IDF and [Rust](agent/rust/ble-link/src/lib.rs) | [BLE gateway](connectors/ble-gateway/README.md), itself the device server, on BlueZ or with a [Zephyr board](connectors/ble-gateway/zephyr-radio/README.md) as its radio | Example. Conformance suite, and end-to-end tests on `native_sim` and on Zephyr's simulated radio. The ESP-IDF transport has tests with stand-ins for NimBLE and a sample that CI builds, but no end-to-end test, and the Rust transport has tests of its framing and contact on a computer and a sample that CI builds, and no radio test either. No test runs the BlueZ radio. The [ESP-IDF sample](samples/esp-idf/ble/README.md) has run on an ESP32 through the gateway on a laptop's BlueZ adapter | [Zephyr guide](docs/zephyr.md#6-or-connect-it-over-ble), [ESP-IDF guide](docs/esp-idf.md#ble), [Rust guide](agent/rust/README.md#ble) and [gateway](connectors/ble-gateway/README.md) |
| BLE through a phone | The same Zephyr, ESP-IDF and Rust transports | [Android BLE gateway library](connectors/ble-android/README.md) in an Android app, which is the connector. None for iOS | Library with an example app. Conformance suite on emulated devices, but no end-to-end test with the agent. No test runs the Android code, and no run on a phone is recorded | [Android BLE gateway](connectors/ble-android/README.md) |
| LwM2M 1.0 and 1.1 | Agent transport on Zephyr only | [Leshan connector](connectors/lwm2m-leshan/README.md) in an Eclipse Leshan server | Example. Its own tests, not the conformance suite, and an end-to-end test on `native_sim`. [Has passed](research/2026-12-04-signing-cost-spike.md) on the STM32L476 Discovery kit with LwM2M 1.1 | [Zephyr guide](docs/zephyr.md#5-connect-it-to-the-lwm2m-client) and [connector](connectors/lwm2m-leshan/README.md) |
| MQTT 3.1.1 and 5 | Agent transport on Zephyr, [one for ESP-IDF](agent/ports/esp-idf/iof/include/iof/esp_idf_mqtt.h), [one for FreeRTOS](agent/ports/freertos/include/iof/freertos_mqtt.h), [one for ThreadX](agent/ports/threadx/include/iof/threadx_mqtt.h), [one for bare metal](agent/ports/baremetal/include/iof/baremetal_mqtt.h), [one for Rust](agent/rust/mqtt-link/src/lib.rs), and [one for Linux and NuttX](agent/ports/posix/include/iof/mqtt.h), tested with a fake client and not yet against a broker | [MQTT connector](connectors/mqtt/README.md) with a broker such as Mosquitto | Example. Conformance suite, and end-to-end tests on `native_sim`, on ESP-IDF on QEMU, on FreeRTOS's POSIX port, on ThreadX's Linux port and from a bare metal main loop on Linux and of the Rust crate on a computer, all through Mosquitto. Zephyr has a [board test](docs/hardware-tests.md#4-run-the-mqtt-board-test), with no result recorded. The [ESP-IDF sample](samples/esp-idf/mqtt/README.md) has run on an ESP32 over Wi-Fi. The FreeRTOS, ThreadX and bare metal and Rust transports have not run on a real board | [Zephyr guide](docs/zephyr.md#7-or-connect-it-over-mqtt), [ESP-IDF guide](docs/esp-idf.md#mqtt), [FreeRTOS guide](docs/freertos.md#mqtt), [ThreadX guide](docs/threadx.md#mqtt), [bare metal guide](docs/bare-metal.md#mqtt), [Rust guide](agent/rust/README.md#mqtt) and [connector](connectors/mqtt/README.md) |
| Serial link | [Example transport](design/agent.md#serial-example-transport) for Zephyr, FreeRTOS (ESP-IDF too), ThreadX, bare metal, Linux, NuttX and Rust | [Serial connector](connectors/serial/README.md), which opens the serial ports itself | Example. Conformance suite, and end-to-end tests on `native_sim`, Linux, NuttX's simulator, ThreadX's Linux port and ESP-IDF on QEMU. Has run on the STM32L476 Discovery kit with [Zephyr](docs/custom-protocol.md#run-it-on-the-board) and [bare metal](samples/baremetal/serial/README.md). No board run is recorded for the other firmware, and the ESP-IDF sample has not run on a real board | [Custom protocol guide](docs/custom-protocol.md#the-worked-example-a-serial-link) |
| TCP line protocol | No agent transport | [TCP connector](connectors/tcp/README.md), itself the device server | Example. Conformance suite and unit tests, but no end-to-end test with the agent, and no run on hardware | [TCP connector](connectors/tcp/README.md) |

<!-- sorted:end -->

## Designs and project documents

- [Requirements](requirements/iof.md): what IoF must do.
- [Designs](design/): how IoF does it, one living design per area, `design/<area>.md`, with its decisions under `design/<area>/decisions/`.
- [Release guide](docs/release.md): how a release is made.
- [Hardware tests guide](docs/hardware-tests.md): set up the test board and run the board tests.

## Licence

[Apache-2.0](LICENSE).
