# Add IoF to an ESP-IDF firmware

This guide is for the firmware developer who adds the IoF agent to a firmware on ESP-IDF 5.3 or later. It says how to add the component and what your firmware sets. [What every firmware does](firmware.md) says the rest: declaring flags, reading and confirming them, and what each setting weighs. The [ESP-IDF design](../design/esp-idf.md) says why the component is shaped this way.

[`samples/esp-idf/serial`](../samples/esp-idf/serial/README.md) is a firmware to copy: on an ESP32 it checks in with IoF over a serial link and lights an LED while a flag is on. The checks run it on QEMU; it has not run on a real board yet.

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
| `CONFIG_IOF_TRANSPORT_TASK_STACK` | The stack of the transport's task. Your flag callbacks run on it. |
| `CONFIG_IOF_TRANSPORT_TICK_S` | The seconds between the task's `iof_core_tick` calls, shorter than the save settings. |
| `CONFIG_IOF_REPORT_SIZE` | The largest report the transport sends. |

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

The component holds the [FreeRTOS transport](freertos.md#5-connect-a-transport), which carries the bytes between the core and a link you supply, through [`iof/freertos.h`](../agent/ports/freertos/include/iof/freertos.h).

One link is ready: the serial example transport, [`iof/freertos_serial.h`](../agent/ports/freertos/include/iof/freertos_serial.h), for the [serial connector](../connectors/serial/README.md). The component does not build it: your component adds `freertos_serial.c` and `serial_frame.c`, a small include shim and the sizes `IOF_SERIAL_TASK_STACK_WORDS` and `IOF_SERIAL_RX_QUEUE_BYTES`, as [the sample's `main/CMakeLists.txt`](../samples/esp-idf/serial/main/CMakeLists.txt) does.

For MQTT, BLE, LwM2M or a protocol of your own, such as over Wi-Fi, the link is yours to write: see the [custom protocol guide](custom-protocol.md).
