# FreeRTOS task

What runs on any FreeRTOS kernel, whoever supplies the platform under it: the [FreeRTOS port](../freertos/README.md), and the [ESP-IDF component](../esp-idf/iof/README.md), whose kernel is ESP-IDF's own. It belongs to neither (IOF-60, IOF-61). The [platforms design](../../../design/platforms.md#freertos-task) describes it.

| File | What it is |
|---|---|
| [`include/iof/freertos_task.h`](include/iof/freertos_task.h), `src/freertos_task.c` | The task that gives flag sets to the core and reports to a link the firmware supplies |
| [`include/iof/freertos_serial.h`](include/iof/freertos_serial.h), `src/freertos_serial.c` | The serial example's transport on it, with one task for the link (IOF-146) |
| `kernel.cmake` | The FreeRTOS kernel every build outside ESP-IDF takes, pinned once |
| `linux/FreeRTOSConfig.h` | The kernel's settings on its POSIX port, which the tests run on |

The header of each says what the firmware developer sets and calls. The serial transport behaves as the [agent design](../../../design/agent.md#serial-example-transport) says, with two differences: the FreeRTOS task, not the link's, gives each set to the core and calls `iof_core_tick()` every `IOF_FREERTOS_TICK_S` seconds, and `iof_serial_report_send()` asks the link task to send the report and returns at once.

A firmware builds `src/freertos_task.c` beside its platform, and for the serial link `src/freertos_serial.c` and the core's `src/serial_frame.c` too. [`samples/freertos/serial`](../../../samples/freertos/serial/README.md) is such a firmware on the STM32L476 Discovery kit, and [`samples/esp-idf/serial`](../../../samples/esp-idf/serial/README.md) is one on the ESP32. The build settings are tested here, in the `core` part of the checks; delivery, reports and the serial link need a platform, so they are tested on each, in its own part.
