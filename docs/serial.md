# Connect devices over a serial link

<!-- group: Firmware -->

A device wired to its device server takes its flag sets over a serial port. The link is also the worked example of the [custom protocol guide](custom-protocol.md#the-worked-example-a-serial-link), so start there to carry IoF over a protocol of your own.

## On the device

The agent has an [example serial transport](../design/agent.md#serial-example-transport) for Zephyr, FreeRTOS (ESP-IDF too), ThreadX, bare metal, Linux, NuttX and Rust.

## At the device server

The [serial connector](../connectors/serial/README.md) opens the serial ports itself.

## How far it's taken

An example to copy or adapt. It has the conformance suite, and end-to-end tests on `native_sim`, Linux, NuttX's simulator, ThreadX's Linux port and ESP-IDF on QEMU. It has run on the STM32L476 Discovery kit with [Zephyr](custom-protocol.md#run-it-on-the-board) and [bare metal](../samples/baremetal/serial/README.md). No board run is recorded for the other firmware, and the ESP-IDF sample has not run on a real board.
