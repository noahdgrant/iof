# FreeRTOS port

The agent's FreeRTOS layer, on the chip layer, as the [platforms design](../../../design/platforms.md) describes. [`include/iof/freertos.h`](include/iof/freertos.h) says what the firmware developer sets and calls. The task its transports use, and the serial example's transport, are in [`freertos-common`](../freertos-common/README.md), which ESP-IDF builds too.

`examples/stm32l476` is the crash test application on the STM32L476 Discovery kit, with the [chip struct every such system shares](../chip/README.md). `test/` tests the layer, the task and the serial link on FreeRTOS's POSIX port, in the `freertos` part of the checks.

## MQTT transport

[`include/iof/freertos_mqtt.h`](include/iof/freertos_mqtt.h) and `src/freertos_mqtt.c` are the MQTT transport, on the FreeRTOS task and the [shared MQTT rules](../../../design/transports.md#shared-mqtt-rules) (IOF-325). The firmware builds them and the core's `src/mqtt_link.c` beside the port, and uses its own MQTT client. [`samples/freertos/mqtt`](../../../samples/freertos/mqtt/README.md) is such a firmware, with coreMQTT, on FreeRTOS's POSIX port. `test/mqtt_test.c` tests the transport on Linux.
