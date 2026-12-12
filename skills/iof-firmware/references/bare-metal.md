<!-- x-release-please-start-version -->
# Bare metal

Follow the [bare metal guide](https://github.com/noahdgrant/iof/blob/v0.2.0/docs/bare-metal.md), which also says what each call costs and what an interrupt may do, and copy from the [sample](https://github.com/noahdgrant/iof/tree/v0.2.0/samples/baremetal/serial).

Ask for, beside the shared settings:

- `IOF_BAREMETAL_TICK_S`
- `IOF_SERIAL_REPORT_SIZE`, for the serial link

**The chip:** fill in `struct iof_chip` over the chip's HAL, then `iof_baremetal_platform`. Call `iof_baremetal_poll` on every pass of the main loop with a millisecond count that keeps counting through sleep.

**Crash:** call `iof_baremetal_record_fatal` from the HardFault and failed assert handlers, with interrupts off, and run a watchdog longer than the longest pass, which is the one that checks a signature.

**Transports:** hand each flag set to `iof_baremetal_deliver`. The [serial link](https://github.com/noahdgrant/iof/blob/v0.2.0/agent/ports/baremetal/include/iof/baremetal_serial.h) is ready. For MQTT, BLE or LwM2M the link is code to write.

**Signatures:** the chip struct's `verify_p256` is the firmware's: a hardware accelerator, or a software library as the sample uses.

**Check:** build for the target.
<!-- x-release-please-end -->
