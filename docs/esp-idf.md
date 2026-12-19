# Add IoF to an ESP-IDF firmware

<!-- group: Add to firmware -->

This guide is for the firmware developer who adds the IoF agent to a firmware on ESP-IDF 5.3 or later. It says how to add the component and what your firmware sets. [What every firmware does](firmware.md) says the rest: declaring flags, reading and confirming them, and what each setting weighs. The [ESP-IDF design](../design/esp-idf.md) says why the component is shaped this way.

Three firmwares to copy light an LED on an ESP32 while a flag is on. The MQTT and BLE ones have run on an ESP32-WROOM-32 board; the serial one has not run on a real board yet.

- [`samples/esp-idf/mqtt`](../samples/esp-idf/mqtt/README.md) checks in over MQTT. The checks run it on QEMU.
- [`samples/esp-idf/ble`](../samples/esp-idf/ble/README.md) checks in over BLE, through a gateway. The checks build it; QEMU emulates no radio.
- [`samples/esp-idf/serial`](../samples/esp-idf/serial/README.md) checks in over a serial link. The checks run it on QEMU.

## 1. Add the component

Once [the ESP Component Registry](https://components.espressif.com) has `noahdgrant/iof`, `idf.py add-dependency noahdgrant/iof` adds it. Until then, take it from a checkout. Check out IoF at a [release tag](https://github.com/noahdgrant/iof/releases), and in your project's `CMakeLists.txt`, before `project()`:

```cmake
list(APPEND EXTRA_COMPONENT_DIRS ${CMAKE_CURRENT_LIST_DIR}/iof/agent/ports/esp-idf/iof)
```

Name `iof` in the `REQUIRES` or `PRIV_REQUIRES` of each component that uses the agent. The first build downloads [zcbor](https://github.com/NordicSemiconductor/zcbor).

## 2. Set the agent's settings

Set these in `sdkconfig.defaults` or `idf.py menuconfig`. None has a default, so the build stops while one is missing. [The component's Kconfig](../agent/ports/esp-idf/iof/Kconfig) holds each one's help, and [What every firmware does](firmware.md#set-the-settings) says what you weigh for the shared ones.

| Setting | What it decides |
|---|---|
| `CONFIG_IOF_FLAGS_DIR` | The folder of your flag files, relative to the project. |
| `CONFIG_IOF_RETAINED_SIZE` | The RTC memory kept across a restart for the read marks: a multiple of 4, and room for the flags you will add. |
| `CONFIG_IOF_STORE_RECORD_MAX` | The largest record written to NVS, at least the piece size plus 13 bytes. |
| `CONFIG_IOF_RECEIVE_BUFFER_SIZE` | The largest flag set the device takes. |
| `CONFIG_IOF_SET_SLOT_SIZE` | The flash for each of the two flag set slots. The NVS partition must have room for both and for every flag's record. |
| `CONFIG_IOF_SET_PIECE_SIZE` | The size of the pieces a flag set is stored in. |
| `CONFIG_IOF_CONTACT_LIMIT_S` | The powered-on seconds without contact after which flags on trial revert. Or `CONFIG_IOF_CONTACT_LIMIT_NEVER`. |
| `CONFIG_IOF_CONTACT_SAVE_S` | How often that time is saved. |
| `CONFIG_IOF_CONFIRM_AFTER_S`, `CONFIG_IOF_CONFIRM_AFTER_BOOTS` | Optional: a condition on which the agent confirms any flag whose file states none. |
| `CONFIG_IOF_CONFIRM_SAVE_S` | How often the time a condition counts is saved. Needed only when a flag has a condition. |
| `CONFIG_IOF_TASK_STACK` | The stack of the [FreeRTOS task](#serial-link-and-a-link-of-your-own). Your flag callbacks run on it. |
| `CONFIG_IOF_TICK_S` | The seconds between the task's `iof_core_tick` calls, shorter than the save settings. |
| `CONFIG_IOF_REPORT_SIZE` | The largest report `iof_freertos_report_send` sends. |
| `CONFIG_IOF_MQTT` | Optional: builds the [MQTT transport](#mqtt). Off unless set. |
| `CONFIG_IOF_BLE_TASK_STACK` | With `CONFIG_IOF_BLE`: the stack of the [BLE transport](#ble)'s task, in bytes. Your flag callbacks run on it. |
| `CONFIG_IOF_BLE_REPORT_SIZE` | With `CONFIG_IOF_BLE`: the largest report the BLE transport sends. |

## 3. Start the agent

The component fills in the chip from ESP-IDF's own parts: NVS holds the records, mbedTLS checks signatures, and RTC memory holds the read marks. Call `nvs_flash_init`, then, from [`iof/esp_idf.h`](../agent/ports/esp-idf/iof/include/iof/esp_idf.h):

```c
static struct iof_chip chip;
static struct iof_platform platform;

if (nvs_flash_init() != ESP_OK || iof_esp_idf_chip(&chip) != 0 ||
    iof_esp_idf_platform(&chip, &platform) != 0 || iof_init(&config) != 0) {
    /* Every flag reads off. Carry on without the new behaviour. */
}
```

The agent keeps its own namespace, `iof`, in the default NVS partition and never erases the partition. The header says how to replace the crash test or another part of the chip.

## 4. Record a crash

There is nothing to call: a panic, a watchdog reset and a CPU lockup are crashes by the reset reason. Keep `CONFIG_ESP_SYSTEM_PANIC` on a setting that reboots, which the default is, and run a watchdog so a hang ends in a panic. A power-on, a brownout, the reset pin, `esp_restart` and deep sleep revert nothing.

## 5. Connect a transport

Three transports are ready: MQTT, BLE and, as an example, a serial link.

### MQTT

Set `CONFIG_IOF_MQTT=y` to build [`iof/esp_idf_mqtt.h`](../agent/ports/esp-idf/iof/include/iof/esp_idf_mqtt.h), for the [MQTT connector](../connectors/mqtt/README.md). It rides on your application's own esp-mqtt client, which you configure, secure and start. After `iof_init`, and before `esp_mqtt_client_start`:

```c
const struct iof_esp_idf_mqtt_config transport = {
    .client = client,
    .root = "iof",          /* the connector's --topic-root */
    .device_id = device_id, /* the one in struct iof_config */
};
if (iof_esp_idf_mqtt_start(&transport, priority) == 0)
    esp_mqtt_client_register_event(client, ESP_EVENT_ANY_ID, mqtt_event, NULL);
```

Pass each event to the transport from your handler. It returns true for an event that was its alone, so handle your own topics when it returns false:

```c
static void mqtt_event(void *arg, esp_event_base_t base, int32_t id, void *data)
{
    if (iof_esp_idf_mqtt_event(data))
        return;
    /* Your application's events. */
}
```

Call `iof_esp_idf_mqtt_check_in` when your policy says, such as from `iof_app_report_ready` and at intervals to collect a change. A report is delivered when the broker acknowledges it. The topic root and the device ID have no default.

- The transport starts the FreeRTOS task itself, at the priority you give, so don't call `iof_freertos_task_start`.
- It calls the agent on the client's task, where some calls write flash, so give that task the stack for them.
- A flag set is collected in a buffer of `CONFIG_IOF_RECEIVE_BUFFER_SIZE` bytes of the transport's own, beside those of the FreeRTOS task. A larger set is dropped.
- Keep the client ID stable and set `session.disable_clean_session`, so that a reconnection subscribes to nothing.
- `CONFIG_IOF_MQTT` also sets `CONFIG_MQTT_REPORT_DELETED_MESSAGES`, so your handler may get `MQTT_EVENT_DELETED` for your own messages too.
- ESP-IDF 5 includes esp-mqtt. From ESP-IDF 6 the component takes `espressif/mqtt` from the registry. The checks run ESP-IDF 5; the transport has not been built or run on ESP-IDF 6.

### BLE

A device with no IP connection reaches IoF through a gateway in radio range. The BLE transport, in [`iof/esp_idf_ble.h`](../agent/ports/esp-idf/iof/include/iof/esp_idf_ble.h), adds the one GATT service of the [BLE design](../design/ble.md) to your application's own NimBLE host, so it works with every gateway of that design. Bluedroid is not supported.

Set `CONFIG_BT_ENABLED=y`, `CONFIG_BT_NIMBLE_ENABLED=y` and `CONFIG_IOF_BLE=y`, with `CONFIG_IOF_BLE_TASK_STACK` and `CONFIG_IOF_BLE_REPORT_SIZE`. Your application:

1. Calls `iof_ble_init` with the device ID and the priority of the transport's task, after `iof_init`, `nimble_port_init` and your GAP and GATT services, and before `nimble_port_freertos_init`: NimBLE takes no service once its host runs.
2. Calls `iof_ble_advertise`, once the host has synced, when your own policy says the device should reach IoF. You pass it your address type, your advertising parameters, connectable, and your GAP event callback.
3. Passes each event of that callback to `iof_ble_gap_event`.
4. Calls `iof_ble_report_send` when your policy says, such as from `iof_app_report_ready`.

The transport's task checks each flag set, so your flag callbacks run on it. They, `iof_app_report_ready` among them, can also run on NimBLE's host task as a write to Control is handled, with the transport's lock held: call `iof_ble_report_send` there if you like, but don't wait for anything another task holds while it calls the transport. The transport's task also calls `iof_core_tick`, so don't call `iof_freertos_task_start`. The component still needs `CONFIG_IOF_TASK_STACK` and `CONFIG_IOF_REPORT_SIZE` set; the build leaves out what you do not start. NimBLE's host task makes some of the agent's calls, which read and write NVS, so give `CONFIG_BT_NIMBLE_HOST_TASK_STACK_SIZE` room for them.

The transport serves one gateway at a time and disconnects any other. Set `CONFIG_IOF_BLE_REQUIRE_ENCRYPTION=y` to make a gateway encrypt the link before it can use the service; your application sets NimBLE's security (`ble_hs_cfg`) and stores the bonds. Without it, anyone in radio range can write the service's Control characteristic, which counts as server contact. The flag sets are signed either way.

On the gateway side, the integrator runs the [BLE gateway](../connectors/ble-gateway/README.md) on a Linux computer with BlueZ, the [Zephyr gateway](../connectors/ble-gateway/zephyr-radio/README.md) with the same program on a host, or the [Android library](../connectors/ble-android/README.md) in a phone app.

### Serial link, and a link of your own

The component holds the [FreeRTOS task](freertos.md#5-connect-a-transport), which carries the bytes between the core and a link you supply, through [`iof/freertos_task.h`](../agent/ports/freertos-common/include/iof/freertos_task.h).

The ready link is the serial example transport, [`iof/freertos_serial.h`](../agent/ports/freertos-common/include/iof/freertos_serial.h), for the [serial connector](../connectors/serial/README.md). The component does not build it: your component adds `freertos_serial.c` and `serial_frame.c`, a small include shim and the sizes `IOF_SERIAL_TASK_STACK_WORDS` and `IOF_SERIAL_RX_QUEUE_BYTES`, as [the sample's `main/CMakeLists.txt`](../samples/esp-idf/serial/main/CMakeLists.txt) does.

For LwM2M or a protocol of your own, such as over Wi-Fi, the link is yours to write: see the [custom protocol guide](custom-protocol.md).
