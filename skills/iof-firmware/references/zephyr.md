# Zephyr

Follow the [Zephyr guide][docs/zephyr.md] section by section, and read each header it links for the exact calls.

1. [Add IoF to `west.yml`][docs/zephyr.md#1-add-iof-to-westyml], pinned to a release tag, and turn it on with `CONFIG_IOF`.
2. [Set the settings][docs/zephyr.md#2-set-the-agents-settings]. Ask for each:
   - `CONFIG_IOF_RETAINED_SIZE`
   - `CONFIG_IOF_RECEIVE_BUFFER_SIZE`
   - `CONFIG_IOF_SET_SLOT_SIZE`
   - `CONFIG_IOF_SET_PIECE_SIZE`
   - `CONFIG_IOF_CONTACT_LIMIT_S`, or `CONFIG_IOF_CONTACT_LIMIT_NEVER`
   - `CONFIG_IOF_CONTACT_SAVE_S`
   - `CONFIG_IOF_LWM2M_OBJECT_ID`, which the integrator configures in the connector too
   - `CONFIG_IOF_LWM2M_REPORT_SIZE`
   - `CONFIG_IOF_BLE_REPORT_SIZE`, for BLE instead of LwM2M
   - `CONFIG_IOF_MQTT_REPORT_SIZE`, for MQTT instead of LwM2M
   - `CONFIG_IOF_MQTT_SHADOW_DOCUMENT_SIZE`, for MQTT in an AWS IoT Device Shadow (`CONFIG_IOF_MQTT_SHADOW`)
   - `CONFIG_IOF_MQTT_TWIN_DOCUMENT_SIZE`, for MQTT in an Azure IoT Hub device twin (`CONFIG_IOF_MQTT_TWIN`)
   - `IOF_SERIAL_RECEIVE_SIZE` and `IOF_SERIAL_REPORT_SIZE`, for the serial link
3. Ask which [flash partition][docs/zephyr.md#3-give-it-its-devicetree-and-subsystems] the agent may have for its own.
4. [Declare flags and start the agent][docs/zephyr.md#4-declare-flags-start-the-agent-and-read-a-flag]: `CONFIG_IOF_FLAGS_DIR` names the folder, and `iof_zephyr_platform` makes the platform.

**Crash:** call `iof_record_fatal` from the application's `k_sys_fatal_error_handler`, before it restarts the device.

**Transports:** [LwM2M][docs/zephyr.md#5-connect-it-to-the-lwm2m-client] (pass the client's events to `iof_lwm2m_rd_event` and `iof_lwm2m_observe_event`, and call `iof_lwm2m_report_send`), [BLE][docs/zephyr.md#6-or-connect-it-over-ble], [MQTT][docs/zephyr.md#7-or-connect-it-over-mqtt] (ask for the topics: IoF has no default; in an AWS IoT Device Shadow, ask for the thing, the shadow and the key too; in an Azure IoT Hub device twin, only for the key), [serial][docs/zephyr.md#8-or-connect-it-over-a-serial-link].

**Signatures:** mbedTLS through PSA Crypto by default. On a chip without hardware crypto, tell the person about the p256-m driver and what it changes, from [the hardware tests guide][docs/hardware-tests.md#p256-m-on-a-chip-with-no-crypto-accelerator], and let them choose. It is not the agent's default.

**Check:** build for `native_sim` as the [sample][samples/zephyr/lwm2m] does.

<!-- x-release-please-start-version -->
[docs/hardware-tests.md#p256-m-on-a-chip-with-no-crypto-accelerator]: https://github.com/noahdgrant/iof/blob/v0.5.0/docs/hardware-tests.md#p256-m-on-a-chip-with-no-crypto-accelerator
[docs/zephyr.md]: https://github.com/noahdgrant/iof/blob/v0.5.0/docs/zephyr.md
[docs/zephyr.md#1-add-iof-to-westyml]: https://github.com/noahdgrant/iof/blob/v0.5.0/docs/zephyr.md#1-add-iof-to-westyml
[docs/zephyr.md#2-set-the-agents-settings]: https://github.com/noahdgrant/iof/blob/v0.5.0/docs/zephyr.md#2-set-the-agents-settings
[docs/zephyr.md#3-give-it-its-devicetree-and-subsystems]: https://github.com/noahdgrant/iof/blob/v0.5.0/docs/zephyr.md#3-give-it-its-devicetree-and-subsystems
[docs/zephyr.md#4-declare-flags-start-the-agent-and-read-a-flag]: https://github.com/noahdgrant/iof/blob/v0.5.0/docs/zephyr.md#4-declare-flags-start-the-agent-and-read-a-flag
[docs/zephyr.md#5-connect-it-to-the-lwm2m-client]: https://github.com/noahdgrant/iof/blob/v0.5.0/docs/zephyr.md#5-connect-it-to-the-lwm2m-client
[docs/zephyr.md#6-or-connect-it-over-ble]: https://github.com/noahdgrant/iof/blob/v0.5.0/docs/zephyr.md#6-or-connect-it-over-ble
[docs/zephyr.md#7-or-connect-it-over-mqtt]: https://github.com/noahdgrant/iof/blob/v0.5.0/docs/zephyr.md#7-or-connect-it-over-mqtt
[docs/zephyr.md#8-or-connect-it-over-a-serial-link]: https://github.com/noahdgrant/iof/blob/v0.5.0/docs/zephyr.md#8-or-connect-it-over-a-serial-link
[samples/zephyr/lwm2m]: https://github.com/noahdgrant/iof/tree/v0.5.0/samples/zephyr/lwm2m
<!-- x-release-please-end -->
