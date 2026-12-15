# Bare metal layer

The agent for a firmware with no operating system, polled from its main loop, on the chip layer. The [bare metal guide](../../../docs/bare-metal.md) says how to build it in, and [`include/iof/baremetal.h`](include/iof/baremetal.h) what the firmware sets and calls.

## Serial example transport

[`include/iof/baremetal_serial.h`](include/iof/baremetal_serial.h) and `src/baremetal_serial.c` are the serial example's transport for such a firmware, polled from its main loop (IOF-146, IOF-148). It is portable C: the firmware writes the UART and hands it each byte. The header says what the firmware developer sets and calls.

It behaves as the [agent design](../../../design/agent.md#serial-example-transport) says, from `iof_serial_poll()` in place of threads, and gives each SET to `iof_baremetal_deliver()`. `iof_baremetal_poll()` calls `iof_core_tick()`.

The firmware builds `src/baremetal_serial.c` and the core's `src/serial_frame.c` beside this layer. [`samples/baremetal/serial`](../../../samples/baremetal/serial/README.md) is a whole firmware on it, which lights an LED from a flag. `test/serial_test.c` tests it on Linux, in the `baremetal` part of the checks.
