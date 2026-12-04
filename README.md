<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/logo-dark.svg">
    <img alt="IoF (Internet of Flags)" src="docs/assets/logo-light.svg" width="240">
  </picture>
</h1>

IoF (Internet of Flags): feature flags for IoT devices.

IoF lets you turn new firmware behaviour on and off on devices you can't easily reach. It was designed for devices that sleep, connect over metered links, run firmware of many versions at once, and can't be fixed by hand when a change goes wrong.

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

| Part | Language | Folder |
|---|---|---|
| IoF server and `iof` command-line tool | Rust | `server` |
| Device agent core, portable | C | `agent/core` |
| Zephyr package | C | `agent/zephyr` |
| Reference connector for Eclipse Leshan | Java | `connectors/leshan` |
| Example connector for a TCP line protocol | Python | `connectors/python-example` |
| Example connector for MQTT | Rust | `connectors/mqtt-example` |
| Connector conformance suite, the tests every connector must pass | Rust | `connectors/conformance` |

A Rust agent for embedded devices, FreeRTOS and ESP-IDF ports, an MQTT transport for the agent, a web interface and a Rust LwM2M server are planned for after the MVP.

## Read more

- [Install guide](docs/install.md): run IoF on your own machine.
- [Connector guide](docs/connector.md): connect your device server to IoF.
- [Release guide](docs/release.md): how a release is made, with release-please.
- [Requirements v1](requirements/iof/v1.md): what the MVP must do.
- [Protocol design](design/protocol/v1.2.md): the messages and the connector interface.
- [Agent design](design/agent/v1.4.md): the device side, including crash detection and storage.
- [Server design](design/server/v1.1.md): how flags are resolved, signed and delivered.
- [Connector conformance suite](connectors/conformance/README.md): how to test a connector, and the adapter it ships for the tests.
- [Research](research/) and the [roadmap](research/2026-11-18-iot-feature-flags-roadmap.md): the survey of existing flag systems and the reasoning behind this one.

## Licence

[Apache-2.0](LICENSE).
