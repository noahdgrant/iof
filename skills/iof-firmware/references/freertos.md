# FreeRTOS

Follow the [FreeRTOS guide][docs/freertos.md], and copy from the [MQTT sample][samples/freertos/mqtt] or the [serial sample][samples/freertos/serial].

Ask for, beside the shared settings:

- `IOF_FREERTOS_TASK_STACK_WORDS`
- `IOF_FREERTOS_TICK_S`
- `IOF_FREERTOS_REPORT_SIZE`
- `IOF_SERIAL_TASK_STACK_WORDS` and `IOF_SERIAL_RX_QUEUE_BYTES`, for the serial link

**The chip:** fill in `struct iof_chip` over the chip's HAL, then `iof_freertos_platform`. Ask where the record store goes and what the reset cause reads as after a watchdog reset.

**Crash:** call `iof_freertos_record_fatal` from the failed assert, stack overflow and malloc failure hooks, and run a watchdog.

**Transports:** [MQTT][agent/ports/freertos/include/iof/freertos_mqtt.h] is ready on the application's own MQTT client, whatever library it is. Call `iof_freertos_mqtt_start` after `iof_init`, subscribe to `iof_freertos_mqtt_flag_set_topic` and `iof_freertos_mqtt_refusal_topic` on every connection, pass what arrives to `iof_freertos_mqtt_receive`, call `iof_freertos_mqtt_published` on the PUBACK of the transport's latest publish and `iof_freertos_mqtt_gave_up` when the client gives it up, and call `iof_freertos_mqtt_check_in` when the product's policy says. Ask for the topic root and the sizes of the report and topic buffers; they and the device ID have no default. It has not been run on a board.

The [serial link][agent/ports/freertos-common/include/iof/freertos_serial.h] is ready too. `iof_freertos_task_start` takes any other link the firmware supplies. For BLE or LwM2M the link is code to write.

**Signatures:** the chip struct's `verify_p256` is the firmware's: a hardware accelerator, or a software library as the sample uses.

**Check:** build for the target.

<!-- x-release-please-start-version -->
[agent/ports/freertos-common/include/iof/freertos_serial.h]: https://github.com/noahdgrant/iof/blob/v0.6.0/agent/ports/freertos-common/include/iof/freertos_serial.h
[agent/ports/freertos/include/iof/freertos_mqtt.h]: https://github.com/noahdgrant/iof/blob/v0.6.0/agent/ports/freertos/include/iof/freertos_mqtt.h
[docs/freertos.md]: https://github.com/noahdgrant/iof/blob/v0.6.0/docs/freertos.md
[samples/freertos/mqtt]: https://github.com/noahdgrant/iof/tree/v0.6.0/samples/freertos/mqtt
[samples/freertos/serial]: https://github.com/noahdgrant/iof/tree/v0.6.0/samples/freertos/serial
<!-- x-release-please-end -->
