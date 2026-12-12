<!-- x-release-please-start-version -->
# NuttX

Follow the [NuttX guide](https://github.com/noahdgrant/iof/blob/v0.3.0/docs/nuttx.md), and copy from the [sample](https://github.com/noahdgrant/iof/tree/v0.2.0/samples/nuttx/serial).

The shared settings are compile definitions, with `IOF_POSIX_MBEDTLS`. No others.

**The board:** fill in `struct iof_posix_config`, then `iof_posix_open` and `iof_posix_platform`. Ask for the state folder, the boot marker file, where the read marks live, the largest record, and what a restart with no known cause counts as (`unknown_reboot`): there is no default, and the person must choose.

**Crash:** nothing to call. Call `iof_posix_shutdown` when the firmware restarts on purpose, run a watchdog, and give `reset_cause`, such as `iof_nuttx_reset_cause` when the board answers `boardctl`.

**Transports:** [MQTT](https://github.com/noahdgrant/iof/blob/v0.3.0/agent/ports/posix/include/iof/mqtt.h) is ready (`iof_mqtt_init`), over the firmware's own client. The sample's [serial link](https://github.com/noahdgrant/iof/blob/v0.2.0/samples/nuttx/serial/src/serial_link.h) is one to copy. For BLE or LwM2M the transport is code to write. The platform ticks nothing, so call `iof_core_tick` at intervals.

**Signatures:** mbedTLS.

**Check:** build with NuttX's CMake build.
<!-- x-release-please-end -->
