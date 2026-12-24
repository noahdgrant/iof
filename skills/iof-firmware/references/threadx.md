# ThreadX

Follow the [ThreadX guide][docs/threadx.md], and copy from the [MQTT sample][samples/threadx/mqtt] or the [serial sample][samples/threadx/serial].

Ask for, beside the shared settings:

- `IOF_THREADX_THREAD_STACK_BYTES`
- `IOF_THREADX_TICK_S`
- `IOF_THREADX_REPORT_SIZE`
- `IOF_SERIAL_THREAD_STACK_BYTES` and `IOF_SERIAL_RX_QUEUE_BYTES`, for the serial link

**The chip:** fill in `struct iof_chip` over the chip's HAL, then `iof_threadx_platform`, from a thread or `tx_application_define`.

**Crash:** call `iof_threadx_record_fatal` from the failed assert, fault and stack error handlers, and run a watchdog.

**Transports:** [MQTT][agent/ports/threadx/include/iof/threadx_mqtt.h] is ready on the application's own MQTT client, whatever library it is. Call `iof_threadx_mqtt_start` after `iof_init`, subscribe to `iof_threadx_mqtt_flag_set_topic` and `iof_threadx_mqtt_refusal_topic` on every connection, pass what arrives to `iof_threadx_mqtt_receive`, call `iof_threadx_mqtt_published` on the PUBACK of the transport's latest publish and `iof_threadx_mqtt_gave_up` when the client gives it up, and call `iof_threadx_mqtt_check_in` when the product's policy says, from threads only. Ask for the topic root and the sizes of the report and topic buffers; they and the device ID have no default. It has not been run on a board. The [serial link][agent/ports/threadx/include/iof/threadx_serial.h], an example, is ready too. `iof_threadx_transport_start` takes any other link the firmware supplies. For BLE or LwM2M the link is code to write.

**Signatures:** the chip struct's `verify_p256` is the firmware's: a hardware accelerator, or a software library as the sample uses.

**Check:** build for the target.

<!-- x-release-please-start-version -->
[agent/ports/threadx/include/iof/threadx_mqtt.h]: https://github.com/noahdgrant/iof/blob/v0.5.0/agent/ports/threadx/include/iof/threadx_mqtt.h
[agent/ports/threadx/include/iof/threadx_serial.h]: https://github.com/noahdgrant/iof/blob/v0.5.0/agent/ports/threadx/include/iof/threadx_serial.h
[docs/threadx.md]: https://github.com/noahdgrant/iof/blob/v0.5.0/docs/threadx.md
[samples/threadx/mqtt]: https://github.com/noahdgrant/iof/tree/v0.5.0/samples/threadx/mqtt
[samples/threadx/serial]: https://github.com/noahdgrant/iof/tree/v0.5.0/samples/threadx/serial
<!-- x-release-please-end -->
