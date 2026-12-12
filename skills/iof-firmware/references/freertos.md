<!-- x-release-please-start-version -->
# FreeRTOS

Follow the [FreeRTOS guide](https://github.com/noahdgrant/iof/blob/v0.2.0/docs/freertos.md), and copy from the [sample](https://github.com/noahdgrant/iof/tree/v0.2.0/samples/freertos/serial).

Ask for, beside the shared settings:

- `IOF_FREERTOS_TASK_STACK_WORDS`
- `IOF_FREERTOS_TICK_S`
- `IOF_FREERTOS_REPORT_SIZE`
- `IOF_SERIAL_TASK_STACK_WORDS` and `IOF_SERIAL_RX_QUEUE_BYTES`, for the serial link

**The chip:** fill in `struct iof_chip` over the chip's HAL, then `iof_freertos_platform`. Ask where the record store goes and what the reset cause reads as after a watchdog reset.

**Crash:** call `iof_freertos_record_fatal` from the failed assert, stack overflow and malloc failure hooks, and run a watchdog.

**Transports:** `iof_freertos_transport_start` takes a link the firmware supplies. The [serial link](https://github.com/noahdgrant/iof/blob/v0.2.0/agent/ports/freertos/include/iof/freertos_serial.h) is ready. For MQTT, BLE or LwM2M the link is code to write.

**Signatures:** the chip struct's `verify_p256` is the firmware's: a hardware accelerator, or a software library as the sample uses.

**Check:** build for the target.
<!-- x-release-please-end -->
