<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/logo-dark.svg">
    <img alt="IoF (Internet of Flags)" src="docs/assets/logo-light.svg" width="240">
  </picture>
</h1>

IoF (Internet of Flags) is feature flags for IoT devices: you ship new firmware behaviour switched off, then turn it on for the devices you choose, and off again, with no firmware update. It is made for devices that sleep, connect over metered links, run many firmware versions at once, and can't be fixed by hand when a change goes wrong.

## Try it

The [quickstart](docs/quickstart.md) turns a flag on and shows a simulated device change what it does. Then a device fails the flag's trial and turns it off by itself, and a rollout schedule takes the flag to every device. It needs no hardware, only Docker with Compose and this repository.

To see the web UI, the [try-it guide](docs/try-it.md) runs IoF with sample flags and simulated devices in one `docker run`, signed in through a test identity provider. It is not for production.

[![A terminal recording of the quickstart: `iof flag set new-greeting on` is run, the simulated device's greeting changes, and its report shows the flag confirmed.](docs/assets/quickstart.gif)](docs/quickstart.md)

## What it does

- **A bad flag turns itself off on the device.** A new flag stays on trial until the firmware confirms it works. A crash, a reported failure or lost contact reverts it without waiting for the server.
- **Made for devices that are rarely online.** Devices that sleep, sit on metered links or check in once a day get their flags at the next check-in, and keep running the last good set in between.
- **Roll out step by step.** Turn a flag on for one device, a group or a percentage of the fleet, limited by firmware version and hardware revision, and raise it on a schedule.
- **Turn it off everywhere.** Disable a flag on every device at once, or freeze it so no new device gets it.
- **Fits the firmware and connection you already have.** The agent runs on Zephyr, ESP-IDF, FreeRTOS, ThreadX, NuttX, Linux, bare metal and Rust. It reaches IoF over MQTT, LwM2M, BLE, a serial link or a protocol of your own.
- **Self-hosted and open source**, with nothing to sign up for.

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

[Agent skills](skills/README.md) teach a coding agent the work of each of these three.

**Protocols:** these are the ways a device reaches IoF. Every connector in `connectors/` is an example to copy or adapt, and each guide says how far its protocol is tested.

<!-- sorted:start -->

| Protocol | Start here |
|---|---|
| A protocol of your own | [Guide](docs/custom-protocol.md) |
| BLE, through a Linux or Zephyr gateway or a phone | [Guide](docs/ble.md) |
| LwM2M 1.0 and 1.1 | [Guide](docs/lwm2m.md) |
| MQTT 3.1.1 and 5 | [Guide](docs/mqtt.md) |
| Serial link | [Guide](docs/serial.md) |
| TCP line protocol | [Guide](docs/tcp.md) |

<!-- sorted:end -->

## Licence

[Apache-2.0](LICENSE).
