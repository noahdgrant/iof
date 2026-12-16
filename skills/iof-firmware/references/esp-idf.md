# ESP-IDF

Follow the [ESP-IDF guide][docs/esp-idf.md], and copy from the [MQTT sample][samples/esp-idf/mqtt], the [BLE sample][samples/esp-idf/ble] or the [serial sample][samples/esp-idf/serial].

Use `idf.py add-dependency noahdgrant/iof` only when the ESP Component Registry has the component. When it does not, add it from a checkout with `EXTRA_COMPONENT_DIRS`.

Ask for each Kconfig setting:

- `CONFIG_IOF_RETAINED_SIZE`
- `CONFIG_IOF_STORE_RECORD_MAX`
- `CONFIG_IOF_RECEIVE_BUFFER_SIZE`
- `CONFIG_IOF_SET_SLOT_SIZE`
- `CONFIG_IOF_SET_PIECE_SIZE`
- `CONFIG_IOF_CONTACT_LIMIT_S`, or `CONFIG_IOF_CONTACT_LIMIT_NEVER`
- `CONFIG_IOF_CONTACT_SAVE_S`
- `CONFIG_IOF_CONFIRM_AFTER_S` and `CONFIG_IOF_CONFIRM_AFTER_BOOTS`, only for a condition on every flag
- `CONFIG_IOF_CONFIRM_SAVE_S`, when a flag has a condition
- `CONFIG_IOF_TASK_STACK`
- `CONFIG_IOF_TICK_S`
- `CONFIG_IOF_REPORT_SIZE`
- `CONFIG_IOF_BLE_TASK_STACK` and `CONFIG_IOF_BLE_REPORT_SIZE`, for BLE
- `IOF_SERIAL_TASK_STACK_WORDS` and `IOF_SERIAL_RX_QUEUE_BYTES`, for the serial link

`CONFIG_IOF_FLAGS_DIR` names the flags folder.

**Start:** `nvs_flash_init`, `iof_esp_idf_chip`, `iof_esp_idf_platform`, `iof_init`.

**Crash:** nothing to call. Keep the panic handler on a setting that reboots and run a watchdog.

**Transports:** [MQTT][agent/ports/esp-idf/iof/include/iof/esp_idf_mqtt.h] is ready on the application's esp-mqtt client. Set `CONFIG_IOF_MQTT`, call `iof_esp_idf_mqtt_start` after `iof_init` and before the client starts, pass every client event to `iof_esp_idf_mqtt_event`, and call `iof_esp_idf_mqtt_check_in` when the product's policy says. Ask for the topic root; it and the device ID have no default. It has not been built on ESP-IDF 6 or run on a board.

BLE is ready too, on NimBLE: set `CONFIG_IOF_BLE`, call `iof_ble_init` before the NimBLE host runs, advertise with `iof_ble_advertise`, pass each GAP event to `iof_ble_gap_event`, and send with `iof_ble_report_send`. `CONFIG_IOF_BLE_REQUIRE_ENCRYPTION` makes a gateway encrypt the link first. Bluedroid is not supported, and no board run is recorded.

The [serial link][agent/ports/freertos-common/include/iof/freertos_serial.h] is ready too. The FreeRTOS task carries any other link (`iof_freertos_task_start`, `iof_freertos_deliver`). For LwM2M the link is code to write.

**Signatures:** the component checks them with mbedTLS.

**Check:** `idf.py build`.

<!-- x-release-please-start-version -->
[agent/ports/esp-idf/iof/include/iof/esp_idf_mqtt.h]: https://github.com/noahdgrant/iof/blob/v0.3.1/agent/ports/esp-idf/iof/include/iof/esp_idf_mqtt.h
[agent/ports/freertos-common/include/iof/freertos_serial.h]: https://github.com/noahdgrant/iof/blob/v0.3.1/agent/ports/freertos-common/include/iof/freertos_serial.h
[docs/esp-idf.md]: https://github.com/noahdgrant/iof/blob/v0.3.1/docs/esp-idf.md
[samples/esp-idf/ble]: https://github.com/noahdgrant/iof/tree/v0.3.1/samples/esp-idf/ble
[samples/esp-idf/mqtt]: https://github.com/noahdgrant/iof/tree/v0.3.1/samples/esp-idf/mqtt
[samples/esp-idf/serial]: https://github.com/noahdgrant/iof/tree/v0.3.1/samples/esp-idf/serial
<!-- x-release-please-end -->
