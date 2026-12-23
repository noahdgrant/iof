# Bare metal

Follow the [bare metal guide][docs/bare-metal.md], which also says what each call costs and what an interrupt may do, and copy from the [MQTT sample][samples/baremetal/mqtt] or the [serial sample][samples/baremetal/serial].

Ask for, beside the shared settings:

- `IOF_BAREMETAL_TICK_S`
- `IOF_SERIAL_REPORT_SIZE`, for the serial link

**The chip:** fill in `struct iof_chip` over the chip's HAL, then `iof_baremetal_platform`. Call `iof_baremetal_poll` on every pass of the main loop with a millisecond count that keeps counting through sleep.

**Crash:** call `iof_baremetal_record_fatal` from the HardFault and failed assert handlers, with interrupts off, and run a watchdog longer than the longest pass, which is the one that checks a signature.

**Transports:** [MQTT][agent/ports/baremetal/include/iof/baremetal_mqtt.h] is ready on the application's own MQTT client, whatever library it is. Call `iof_baremetal_mqtt_start` after `iof_init`, subscribe to `iof_baremetal_mqtt_flag_set_topic` and `iof_baremetal_mqtt_refusal_topic` on every connection, pass what arrives to `iof_baremetal_mqtt_receive`, call `iof_baremetal_mqtt_published` on the PUBACK of the transport's latest publish and `iof_baremetal_mqtt_gave_up` when the client gives it up, and call `iof_baremetal_mqtt_check_in` when the product's policy says, all from the main loop. Ask for the topic root and the sizes of the report and topic buffers; they and the device ID have no default. It has not been run on a board. The [serial link][agent/ports/baremetal/include/iof/baremetal_serial.h], an example, is ready too. Any other link hands each flag set to `iof_baremetal_deliver`. For BLE or LwM2M the link is code to write.

**Signatures:** the chip struct's `verify_p256` is the firmware's: a hardware accelerator, or a software library as the sample uses.

**Check:** build for the target.

<!-- x-release-please-start-version -->
[agent/ports/baremetal/include/iof/baremetal_mqtt.h]: https://github.com/noahdgrant/iof/blob/v0.4.0/agent/ports/baremetal/include/iof/baremetal_mqtt.h
[agent/ports/baremetal/include/iof/baremetal_serial.h]: https://github.com/noahdgrant/iof/blob/v0.4.0/agent/ports/baremetal/include/iof/baremetal_serial.h
[docs/bare-metal.md]: https://github.com/noahdgrant/iof/blob/v0.4.0/docs/bare-metal.md
[samples/baremetal/mqtt]: https://github.com/noahdgrant/iof/tree/v0.4.0/samples/baremetal/mqtt
[samples/baremetal/serial]: https://github.com/noahdgrant/iof/tree/v0.4.0/samples/baremetal/serial
<!-- x-release-please-end -->
