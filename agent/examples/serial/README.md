# Serial example transport

An agent transport that carries flag sets and reports over a UART, with framing and a checksum, for a device that has no IP (IOF-83, IOF-146). It is the agent half of the worked example in the [custom protocol guide](../../../docs/custom-protocol.md); the frames, and the connector on the other end of the link, are in the [serial example connector](../../../connectors/serial-example/README.md).

It changes nothing in the agent core: it calls the core as [the core's header](../../core/include/iof/core.h) says, and is built into the application beside the core and the Zephyr package, not into them.

| Part | What it is |
|---|---|
| [`include/iof/serial_frame.h`](include/iof/serial_frame.h), `src/serial_frame.c` | The framing: encode a frame, and decode a stream of bytes into frames. Portable C with no operating system, so a port to any platform uses it. `test/frame_test.c` tests it on Linux, in the core's checks |
| [`zephyr/serial.h`](zephyr/serial.h), `zephyr/serial.c` | The transport on a Zephyr UART, with a thread to receive and one to send. The header says what the firmware developer sets and what each call returns |
| [`baremetal/serial.h`](baremetal/serial.h), `baremetal/serial.c` | The transport for a firmware with no operating system, polled from its main loop with the [bare metal layer](../../../docs/bare-metal.md), which ticks the core. Portable C: the firmware writes the UART and hands it each byte. `test/baremetal_test.c` tests it on Linux, in the core's checks |

The application includes `serial.c` and `serial_frame.c` in its build, sets `IOF_SERIAL_RECEIVE_SIZE` and `IOF_SERIAL_REPORT_SIZE`, calls `iof_serial_start()` once `iof_init()` has succeeded, and calls `iof_serial_report_send()` when its own report policy says (IOF-101). `tests/end-to-end/serial-device` is such an application.

[`samples/baremetal/serial`](../../../samples/baremetal/serial/README.md) is a whole firmware on the main loop transport, which lights an LED from a flag.

## What the Zephyr transport does

- It sends HELLO, and each ACK is server contact (`iof_core_contact()`).
- It does not call `iof_core_tick()`: the Zephyr package does, with the link up or down, so a device that loses contact reverts its flags on trial (IOF-32).
- It sends CHECKIN every `checkin_period_s`, so a flag change reaches the device at its next check-in at the latest.
- It sends the report `iof_serial_report_send()` took as REPORT, and calls `iof_core_report_delivered()` when the ACK comes. When it does not come within `ack_timeout_ms`, the report stays pending for the next call.
- It gives each SET to `iof_core_receive()`. A set bigger than `IOF_SERIAL_RECEIVE_SIZE` is dropped like a damaged frame, and the next check-in offers it again.
- After a frame gets no ACK it sends HELLO again before the next one, in case the connector restarted.

The main loop transport does the same, from `iof_serial_poll()` in place of threads, and gives each SET to `iof_baremetal_deliver()`. On bare metal `iof_baremetal_poll()` calls `iof_core_tick()`.

## On the STM32L476 Discovery kit

`tests/end-to-end/serial-device` builds for `stm32l476g_disco` with the link on USART2, the ST-Link's serial port, which is `/dev/ttyACM0` on the Raspberry Pi of the [hardware tests](../../../docs/hardware-tests.md). The kit then has no console of its own, so the run is read from IoF. The steps for a person are in the [custom protocol guide](../../../docs/custom-protocol.md#run-it-on-the-board).
