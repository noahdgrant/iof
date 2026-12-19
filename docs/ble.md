# Connect devices over BLE

<!-- group: Firmware -->

A device with no network of its own reaches IoF over Bluetooth Low Energy, through a gateway that is its device server: a Linux or Zephyr machine, or a phone. The [BLE design](../design/ble.md) says how the messages are framed.

## On the device

The agent has a BLE transport on [Zephyr](zephyr.md#6-or-connect-it-over-ble), [ESP-IDF](esp-idf.md#ble) and [Rust](../agent/rust/README.md#ble).

## At the device server

- **A Linux or Zephyr gateway**: the [BLE gateway](../connectors/ble-gateway/README.md) runs on BlueZ, or with a [Zephyr board](../connectors/ble-gateway/zephyr-radio/README.md) as its radio.
- **A phone**: the [Android BLE gateway library](../connectors/ble-android/README.md) goes in an Android app, which is the connector. There is none for iOS.

## How far it's taken

Both gateways are examples to copy or adapt.

- **The gateway on Linux or Zephyr**: the conformance suite, and end-to-end tests on `native_sim` and on Zephyr's simulated radio. No test runs the BlueZ radio. The [ESP-IDF sample](../samples/esp-idf/ble/README.md) has run on an ESP32 through the gateway on a laptop's BlueZ adapter.
- **The ESP-IDF transport**: tests with stand-ins for NimBLE, and a sample that CI builds, but no end-to-end test.
- **The Rust transport**: tests of its framing and contact on a computer, and a sample that CI builds, but no radio test.
- **The Android library**: a library with an example app, and the conformance suite on emulated devices. No end-to-end test with the agent, no test runs the Android code, and no run on a phone is recorded.
