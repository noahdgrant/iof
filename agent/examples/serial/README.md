# Serial example transport

An agent transport that carries flag sets and reports over a UART, with framing and a checksum, for a device that has no IP (IOF-83, IOF-146), on Zephyr, on FreeRTOS, with no operating system and in Rust. It is the agent half of the worked example in the [custom protocol guide](../../../docs/custom-protocol.md); the frames, and the connector on the other end of the link, are in the [serial example connector](../../../connectors/serial-example/README.md).

It changes nothing in the agent core: it calls the core as [the core's header](../../core/include/iof/core.h) says, and is built into the application beside the core and the operating system's package or port, not into them.

| Part | What it is |
|---|---|
| [`include/iof/serial_frame.h`](include/iof/serial_frame.h), `src/serial_frame.c` | The framing: encode a frame, and decode a stream of bytes into frames. Portable C with no operating system, so a port to any platform uses it. `test/frame_test.c` tests it on Linux, in the core's checks |
| [`zephyr/serial.h`](zephyr/serial.h), `zephyr/serial.c` | The transport on a Zephyr UART, with a thread to receive and one to send. The header says what the firmware developer sets and what each call returns |
| [`baremetal/serial.h`](baremetal/serial.h), `baremetal/serial.c` | The transport for a firmware with no operating system, polled from its main loop with the [bare metal layer](../../../docs/bare-metal.md), which ticks the core. Portable C: the firmware writes the UART and hands it each byte. `test/baremetal_test.c` tests it on Linux, in the core's checks |
| [`freertos/serial.h`](freertos/serial.h), `freertos/serial.c` | The transport on FreeRTOS, on the [FreeRTOS port](../../ports/freertos/include/iof/freertos.h)'s transport, with one task for the link. `test/freertos_link_test.c` tests it on Linux, in the core's checks |
| [`agent/rust/serial-link`](../../rust/serial-link/src/lib.rs) | The transport for Rust firmware, on the [Rust bindings](../../rust/README.md) and the C framing above. It knows no chip and no executor: the [Embassy example](../../rust/examples/stm32l476-disco/README.md) runs it in a task. Its tests run in the Rust agent's checks |

On Zephyr, the application includes `serial.c` and `serial_frame.c` in its build, sets `IOF_SERIAL_RECEIVE_SIZE` and `IOF_SERIAL_REPORT_SIZE`, calls `iof_serial_start()` once `iof_init()` has succeeded, and calls `iof_serial_report_send()` when its own report policy says (IOF-101). `tests/end-to-end/serial-device` is such an application.

[`samples/baremetal/serial`](../../../samples/baremetal/serial/README.md) is a whole firmware on the main loop transport, which lights an LED from a flag. [`samples/linux/serial`](../../../samples/linux/serial/README.md) is a Linux program with a link of its own on these frames. [`samples/nuttx/serial`](../../../samples/nuttx/serial/README.md) is one on NuttX, with its own link over a serial device on this framing and the POSIX platform layer.

## What the Zephyr transport does

- It sends HELLO, and each ACK is server contact (`iof_core_contact()`).
- It does not call `iof_core_tick()`: the Zephyr package does, with the link up or down, so a device that loses contact reverts its flags on trial (IOF-32).
- It sends CHECKIN every `checkin_period_s`, so a flag change reaches the device at its next check-in at the latest.
- It sends the report `iof_serial_report_send()` took as REPORT, and calls `iof_core_report_delivered()` when the ACK comes. When it does not come within `ack_timeout_ms`, the report stays pending for the next call.
- It gives each SET to `iof_core_receive()`. A set bigger than `IOF_SERIAL_RECEIVE_SIZE` is dropped like a damaged frame, and the next check-in offers it again.
- After a frame gets no ACK it sends HELLO again before the next one, in case the connector restarted.

The main loop transport does the same, from `iof_serial_poll()` in place of threads, and gives each SET to `iof_baremetal_deliver()`. On bare metal `iof_baremetal_poll()` calls `iof_core_tick()`.

## On FreeRTOS

[`samples/freertos/serial`](../../../samples/freertos/serial/README.md) is such an application, on the STM32L476 Discovery kit, and [`samples/esp-idf/serial`](../../../samples/esp-idf/serial/README.md) is one on the ESP32. The header says what it sets and calls. It behaves as the Zephyr transport does, with two differences: the FreeRTOS port's task, not the link's, gives each set to the core and calls `iof_core_tick()` every `IOF_FREERTOS_TICK_S` seconds, and `iof_serial_report_send()` asks the link task to send the report and returns at once.

## Zephyr on the STM32L476 Discovery kit

`tests/end-to-end/serial-device` builds for `stm32l476g_disco` with the link on USART2, the ST-Link's serial port, which is `/dev/ttyACM0` on the Raspberry Pi of the [hardware tests](../../../docs/hardware-tests.md). The kit then has no console of its own, so the run is read from IoF. The steps for a person are in the [custom protocol guide](../../../docs/custom-protocol.md#run-it-on-the-board).
