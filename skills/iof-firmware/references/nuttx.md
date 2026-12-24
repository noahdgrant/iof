# NuttX

Follow the [NuttX guide][docs/nuttx.md], and copy from the [sample][samples/nuttx/serial].

The shared settings are compile definitions, with `IOF_POSIX_MBEDTLS`, and `IOF_SERIAL_REPORT_SIZE` for serial. No others.

**The board:** fill in `struct iof_posix_config`, then `iof_posix_open` and `iof_posix_platform`. Ask for the state folder, the boot marker file, where the read marks live, the largest record, and what a restart with no known cause counts as (`unknown_reboot`): there is no default, and the person must choose.

**Crash:** nothing to call. Call `iof_posix_shutdown` when the firmware restarts on purpose, run a watchdog, and give `reset_cause`, such as `iof_nuttx_reset_cause` when the board answers `boardctl`.

**Transports:** [MQTT][agent/ports/posix/include/iof/mqtt.h] is ready (`iof_mqtt_init`), over the firmware's own client. [Serial][agent/ports/posix/include/iof/posix_serial.h] is ready too (`iof_posix_serial_start`, then `iof_posix_serial_step` in a loop), on a port the firmware has opened and set to raw bytes; add `IOF_NUTTX_SERIAL_SOURCES` to the build and set `IOF_SERIAL_REPORT_SIZE`, which has no default. For BLE or LwM2M the transport is code to write. The platform ticks nothing, so call `iof_core_tick` at intervals; the serial step does it while its port works.

**Signatures:** mbedTLS.

**Check:** build with NuttX's CMake build.

<!-- x-release-please-start-version -->
[agent/ports/posix/include/iof/mqtt.h]: https://github.com/noahdgrant/iof/blob/v0.5.0/agent/ports/posix/include/iof/mqtt.h
[agent/ports/posix/include/iof/posix_serial.h]: https://github.com/noahdgrant/iof/blob/v0.5.0/agent/ports/posix/include/iof/posix_serial.h
[docs/nuttx.md]: https://github.com/noahdgrant/iof/blob/v0.5.0/docs/nuttx.md
[samples/nuttx/serial]: https://github.com/noahdgrant/iof/tree/v0.5.0/samples/nuttx/serial
<!-- x-release-please-end -->
