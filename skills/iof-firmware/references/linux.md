# Linux

Follow the [Linux guide][docs/linux.md], and copy from the [sample][samples/linux/serial], which runs with no hardware.

The shared settings are compile definitions. Serial adds `IOF_SERIAL_REPORT_SIZE`. No others.

**The device:** fill in `struct iof_posix_config`, then `iof_posix_open` and `iof_posix_platform`. Ask for the state folder (it survives a power cut), the file for the read marks (on a RAM file system), the largest record, and what a restart with no known cause counts as (`unknown_reboot`): there is no default, and the person must choose.

**Crash:** nothing to call. Call `iof_posix_shutdown` when the program stops on purpose, or that stop counts as a crash.

**Transports:** [MQTT][agent/ports/posix/include/iof/mqtt.h] is ready (`iof_mqtt_init`), over the program's own client. [Serial][agent/ports/posix/include/iof/posix_serial.h] is ready too (`iof_posix_serial_start`, then `iof_posix_serial_step` in a loop), on a port the program has opened and set to raw bytes; add `IOF_POSIX_SERIAL_SOURCES` to the build and set `IOF_SERIAL_REPORT_SIZE`, which has no default. For BLE or LwM2M the transport is code to write. The platform ticks nothing, so call `iof_core_tick` at intervals; the serial step does it while its port works.

**Signatures:** OpenSSL 3.

**Check:** `cmake -S . -B build && cmake --build build`.

<!-- x-release-please-start-version -->
[agent/ports/posix/include/iof/mqtt.h]: https://github.com/noahdgrant/iof/blob/v0.3.0/agent/ports/posix/include/iof/mqtt.h
[agent/ports/posix/include/iof/posix_serial.h]: https://github.com/noahdgrant/iof/blob/v0.3.0/agent/ports/posix/include/iof/posix_serial.h
[docs/linux.md]: https://github.com/noahdgrant/iof/blob/v0.3.0/docs/linux.md
[samples/linux/serial]: https://github.com/noahdgrant/iof/tree/v0.3.0/samples/linux/serial
<!-- x-release-please-end -->
