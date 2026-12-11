# Zephyr package

The agent's Zephyr package: the platform layer, and the LwM2M, BLE and MQTT transports an application turns on in Kconfig. The [Zephyr guide](../../../docs/zephyr.md) says how to add it to an application, and the [agent design](../../../design/agent.md#zephyr-package) how it works.

## Serial example transport

[`include/iof/serial.h`](include/iof/serial.h) and `src/serial.c` are the serial example's transport on a Zephyr UART, with a thread to receive and one to send (IOF-83, IOF-146). It behaves as the [agent design](../../../design/agent.md#serial-example-transport) says. The header says what the firmware developer sets and what each call returns.

The package does not build it. The application includes `src/serial.c` and the core's `src/serial_frame.c` in its build, sets `IOF_SERIAL_RECEIVE_SIZE` and `IOF_SERIAL_REPORT_SIZE`, calls `iof_serial_start()` once `iof_init()` has succeeded, and calls `iof_serial_report_send()` when its own report policy says (IOF-101). `tests/end-to-end/serial-device` is such an application.

The transport does not call `iof_core_tick()`: the package does, with the link up or down, so a device that loses contact reverts its flags on trial (IOF-32).

### On the STM32L476 Discovery kit

`tests/end-to-end/serial-device` builds for `stm32l476g_disco` with the link on USART2, the ST-Link's serial port, which is `/dev/ttyACM0` on the Raspberry Pi of the [hardware tests](../../../docs/hardware-tests.md). The kit then has no console of its own, so the run is read from IoF. The steps for a person are in the [custom protocol guide](../../../docs/custom-protocol.md#run-it-on-the-board).
