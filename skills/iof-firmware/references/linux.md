<!-- x-release-please-start-version -->
# Linux

Follow the [Linux guide](https://github.com/noahdgrant/iof/blob/v0.3.0/docs/linux.md), and copy from the [sample](https://github.com/noahdgrant/iof/tree/v0.2.0/samples/linux/serial), which runs with no hardware.

The shared settings are compile definitions. No others.

**The device:** fill in `struct iof_posix_config`, then `iof_posix_open` and `iof_posix_platform`. Ask for the state folder (it survives a power cut), the file for the read marks (on a RAM file system), the largest record, and what a restart with no known cause counts as (`unknown_reboot`): there is no default, and the person must choose.

**Crash:** nothing to call. Call `iof_posix_shutdown` when the program stops on purpose, or that stop counts as a crash.

**Transports:** [MQTT](https://github.com/noahdgrant/iof/blob/v0.3.0/agent/ports/posix/include/iof/mqtt.h) is ready (`iof_mqtt_init`), over the program's own client. The sample's [serial link](https://github.com/noahdgrant/iof/blob/v0.2.0/samples/linux/serial/src/serial_link.h) is one to copy. For BLE or LwM2M the transport is code to write. The platform ticks nothing, so call `iof_core_tick` at intervals.

**Signatures:** OpenSSL 3.

**Check:** `cmake -S . -B build && cmake --build build`.
<!-- x-release-please-end -->
