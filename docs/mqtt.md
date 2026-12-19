# Connect devices over MQTT

<!-- group: Firmware -->

A device that talks MQTT 3.1.1 or 5 to a broker, such as Mosquitto, takes its flag sets through that broker. The [MQTT design](../design/mqtt.md) says which topics carry them.

## On the device

The agent has an MQTT transport on [Zephyr](zephyr.md#7-or-connect-it-over-mqtt), [ESP-IDF](esp-idf.md#mqtt), [FreeRTOS](freertos.md#mqtt), [ThreadX](threadx.md#mqtt), [bare metal](bare-metal.md#mqtt), [Rust](../agent/rust/README.md#mqtt), and [Linux and NuttX](../agent/ports/posix/include/iof/mqtt.h). The one for Linux and NuttX is tested with a fake client and not yet against a broker.

## At the device server

The [MQTT connector](../connectors/mqtt/README.md) sits beside your broker.

## How far it's taken

An example to copy or adapt. It has the conformance suite, and end-to-end tests through Mosquitto on `native_sim`, on ESP-IDF on QEMU, on FreeRTOS's POSIX port, on ThreadX's Linux port, from a bare metal main loop on Linux, and of the Rust crate on a computer.

Zephyr has a [board test](hardware-tests.md#4-run-the-mqtt-board-test), with no result recorded. The [ESP-IDF sample](../samples/esp-idf/mqtt/README.md) has run on an ESP32 over Wi-Fi. The FreeRTOS, ThreadX, bare metal and Rust transports have not run on a real board.
