# FreeRTOS port

The agent's FreeRTOS layer and transport, on the chip layer, as the [platforms design](../../../design/platforms.md) describes. [`include/iof/freertos.h`](include/iof/freertos.h) says what the firmware developer sets and calls. `examples/stm32l476` fills in the chip struct for the STM32L476 Discovery kit.

## MQTT transport

[`include/iof/freertos_mqtt.h`](include/iof/freertos_mqtt.h) and `src/freertos_mqtt.c` are the MQTT transport, on this port's transport and the [shared MQTT rules](../../../design/transports.md#shared-mqtt-rules) (IOF-325). The firmware builds them and the core's `src/mqtt_link.c` beside the port, and uses its own MQTT client. [`samples/freertos/mqtt`](../../../samples/freertos/mqtt/README.md) is such a firmware, with coreMQTT, on FreeRTOS's POSIX port. `test/mqtt_test.c` tests the transport on Linux, in the core's checks.

## Serial example transport

[`include/iof/freertos_serial.h`](include/iof/freertos_serial.h) and `src/freertos_serial.c` are the serial example's transport on FreeRTOS, on this port's transport, with one task for the link (IOF-60, IOF-146). The header says what the firmware developer sets and calls. It behaves as the [agent design](../../../design/agent.md#serial-example-transport) says, with two differences: the port's task, not the link's, gives each set to the core and calls `iof_core_tick()` every `IOF_FREERTOS_TICK_S` seconds, and `iof_serial_report_send()` asks the link task to send the report and returns at once.

The firmware builds `src/freertos_serial.c` and the core's `src/serial_frame.c` beside the port. [`samples/freertos/serial`](../../../samples/freertos/serial/README.md) is such a firmware, on the STM32L476 Discovery kit, and [`samples/esp-idf/serial`](../../../samples/esp-idf/serial/README.md) is one on the ESP32. `test/serial_test.c` tests the transport on Linux, on FreeRTOS's POSIX port, in the core's checks.
