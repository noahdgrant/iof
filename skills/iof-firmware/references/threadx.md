<!-- x-release-please-start-version -->
# ThreadX

Follow the [ThreadX guide](https://github.com/noahdgrant/iof/blob/v0.2.0/docs/threadx.md), and copy from the [sample](https://github.com/noahdgrant/iof/tree/v0.2.0/samples/threadx/serial).

Ask for, beside the shared settings:

- `IOF_THREADX_THREAD_STACK_BYTES`
- `IOF_THREADX_TICK_S`
- `IOF_THREADX_REPORT_SIZE`
- `IOF_SERIAL_THREAD_STACK_BYTES` and `IOF_SERIAL_RX_QUEUE_BYTES`, for the serial link

**The chip:** fill in `struct iof_chip` over the chip's HAL, then `iof_threadx_platform`, from a thread or `tx_application_define`.

**Crash:** call `iof_threadx_record_fatal` from the failed assert, fault and stack error handlers, and run a watchdog.

**Transports:** the [serial link](https://github.com/noahdgrant/iof/blob/v0.2.0/agent/ports/threadx/include/iof/threadx_serial.h), an example, is ready. `iof_threadx_transport_start` takes any other link the firmware supplies. For MQTT, BLE or LwM2M the link is code to write.

**Signatures:** the chip struct's `verify_p256` is the firmware's: a hardware accelerator, or a software library as the sample uses.

**Check:** build for the target.
<!-- x-release-please-end -->
