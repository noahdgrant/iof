<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/logo-dark.svg">
    <img alt="IoF (Internet of Flags)" src="docs/assets/logo-light.svg" width="240">
  </picture>
</h1>

IoF (Internet of Flags) is feature flags for IoT devices: you ship new firmware behaviour switched off, then turn it on for the devices you choose, and off again, with no firmware update. It is made for devices that sleep, connect over metered links, and can't be fixed by hand when a change goes wrong, in fleets that run many firmware versions at once. If a flag makes a device crash or fail, the device turns the flag off by itself, with no help from the server. AI agents can run IoF through its [MCP server](docs/mcp.md) or [agent skills](skills/README.md), which teach them everything needed to integrate and work with IoF in your project.

## Try it

The [quickstart](docs/quickstart.md) turns a flag on for a simulated device. It needs no hardware, only Docker with Compose and this repository.

To see the web UI, follow the [demo guide](docs/demo.md).

[![A terminal recording of the quickstart: `iof flag set new-greeting on` is run, the simulated device's greeting changes, and its report shows the flag confirmed.](docs/assets/quickstart.gif)](docs/quickstart.md)

## How the parts fit together

```mermaid
flowchart LR
    O[Operator or CLI] --> S[IoF server]
    S <--> C[Connector in your device server]
    C <--> D[Device: IoF agent]
```

## Where to start

**Operator:** the [install guide](docs/install.md).

**Firmware developer:** [what every firmware does](docs/firmware.md), then your platform's guide.

<!-- sorted:start -->

| Platform | Start here |
|---|---|
| Bare metal, with no operating system | [Guide](docs/bare-metal.md) and [samples](samples/baremetal) |
| ESP-IDF | [Guide](docs/esp-idf.md) and [samples](samples/esp-idf) |
| Embassy, in Rust | [Guide](agent/rust/README.md) and [samples](samples/embassy) |
| FreeRTOS | [Guide](docs/freertos.md) and [samples](samples/freertos) |
| Linux | [Guide](docs/linux.md) and [samples](samples/linux) |
| NuttX | [Guide](docs/nuttx.md) and [samples](samples/nuttx) |
| ThreadX | [Guide](docs/threadx.md) and [samples](samples/threadx) |
| Zephyr | [Guide](docs/zephyr.md) and [samples](samples/zephyr) |

<!-- sorted:end -->

**Integrator:** the [connector guide](docs/connector.md), then your protocol's connector.

<!-- sorted:start -->

| Protocol | Start here |
|---|---|
| A protocol of your own | [Guide](docs/custom-protocol.md) |
| AWS IoT Device Shadow | [Connector](connectors/aws-shadow/README.md) |
| Azure IoT Hub device twins | [Connector](connectors/azure-twin/README.md) |
| BLE | [Gateway](connectors/ble-gateway/README.md) and [Android library](connectors/ble-android/README.md) |
| LwM2M 1.0 and 1.1 | [Connector](connectors/lwm2m-leshan/README.md) |
| MQTT 3.1.1 and 5 | [Connector](connectors/mqtt/README.md) |
| Serial link | [Guide](docs/custom-protocol.md#the-worked-example-a-serial-link) |
| TCP | [Connector](connectors/tcp/README.md) |

<!-- sorted:end -->
