+++
title = "A feature flag in an ESP-IDF application"
date = 2026-12-08
description = "Add the IoF component, keep flag state in NVS, declare, read and confirm a flag, and turn it on with iof."
draft = true
+++

IoF (Internet of Flags) lets you ship new firmware behaviour switched off, then turn it on for the devices you choose. This post puts one flag into an ESP-IDF application. It follows the [ESP-IDF sample](../../samples/esp-idf/serial/README.md), which lights an LED while the flag `status-led` is on.

**Read this first:** the ESP-IDF support has run on QEMU, not on a real board. [What has run where](#what-has-run-where) has the detail.

## Add the component

The agent is one ESP-IDF component, `iof`, for ESP-IDF 5.3 or later. Take it from a checkout of the IoF repository, in your project's `CMakeLists.txt`:

```cmake
cmake_minimum_required(VERSION 3.16)
list(APPEND EXTRA_COMPONENT_DIRS /path/to/iof/agent/ports/esp-idf/iof)
include($ENV{IDF_PATH}/tools/cmake/project.cmake)
project(my_firmware)
```

The release workflow is set up to [upload the component](../../docs/release.md) to the ESP Component Registry as `noahdgrant/iof`. Release 0.1.0 was made before the component existed, so use a checkout until a later release is out.

In your component's `CMakeLists.txt`, require `iof` and tell it where your flag header is:

```cmake
idf_component_register(SRCS main.c INCLUDE_DIRS . PRIV_REQUIRES iof nvs_flash)

if(NOT CMAKE_BUILD_EARLY_EXPANSION)
  idf_component_get_property(iof_lib iof COMPONENT_LIB)
  target_include_directories(${iof_lib} PUBLIC ${CMAKE_CURRENT_LIST_DIR})
endif()
```

With the registry package, `idf_component_get_property` needs the name `noahdgrant__iof`.

## Set the sizes and limits

The component's `Kconfig` ([component README](../../agent/ports/esp-idf/iof/README.md)) gives none of these a default, because the right value depends on your product. A build with one unset fails. These are the sample's values, which show the shape and are not advice:

```
CONFIG_IOF_FLAGS_HEADER="app_flags.h"
CONFIG_IOF_RETAINED_SIZE=64
CONFIG_IOF_STORE_RECORD_MAX=269
CONFIG_IOF_RECEIVE_BUFFER_SIZE=1024
CONFIG_IOF_SET_SLOT_SIZE=1024
CONFIG_IOF_SET_PIECE_SIZE=256
CONFIG_IOF_CONTACT_LIMIT_S=3600
CONFIG_IOF_CONTACT_SAVE_S=600
CONFIG_IOF_TRANSPORT_TASK_STACK=8192
CONFIG_IOF_TRANSPORT_TICK_S=1
CONFIG_IOF_REPORT_SIZE=512
```

`CONFIG_IOF_CONTACT_LIMIT_S` is how long, in powered-on seconds, a device may go without server contact before it reverts trial flags it has read. If that must never happen, set `CONFIG_IOF_CONTACT_LIMIT_NEVER=y` instead.

The sample's [`sdkconfig.defaults`](../../samples/esp-idf/serial/sdkconfig.defaults) also raises the main task's stack, because starting the agent checks a signature there.

## Declare a flag

Your flags go in one header. The name in quotes is the one the operator gives the flag in IoF:

```c
/* app_flags.h */
#include "iof/flags.h"

#define APP_FLAGS(X) X(STATUS_LED, "status-led", IOF_LIVE)
IOF_DEFINE_FLAGS(APP_FLAGS)
```

A mistyped `IOF_FLAG_...` fails the build. `IOF_LIVE` means the flag changes while the firmware runs. An `IOF_RESTART` flag waits for a restart, and your firmware must then also define `iof_app_restart_pending`. The agent never restarts the device itself ([IOF-86](../../requirements/iof/v2.1.md#must-have)). The agent design's [firmware interface](../../design/agent/v1.4.md#firmware-interface) and [`iof/flags.h`](../../agent/core/include/iof/flags.h) say how flags are declared.

## Where the flag state lives

The [ESP-IDF layer](../../agent/ports/esp-idf/iof/include/iof/esp_idf.h) fills in the agent's storage, so you write no flash code ([design](../../design/esp-idf/v1.md)):

- Records go in the namespace `iof` of the default NVS partition, one blob each. A power cut during a write leaves the old record or the new one.
- The partition needs room for two flag set slots and a record for every flag.
- The marks that say which flags were read are kept in RTC memory. On a chip with none, such as the ESP32-C2, they are in RAM that startup does not clear.
- The signature on each flag set is checked with mbedTLS.

Call `nvs_flash_init` before the agent. The layer never erases the partition, and the sample does not erase it when something fails, since it holds the agent's records as well as your own data.

## Start the agent

The agent needs a device ID, your firmware's version and hardware revision, and the operator's public key. A flag set that is not signed with a key in the firmware changes nothing ([IOF-36](../../requirements/iof/v2.1.md#must-have)). [`iof/iof.h`](../../agent/core/include/iof/iof.h) describes the configuration and the callbacks.

```c
#include "esp_task_wdt.h"
#include "nvs_flash.h"
#include "iof/esp_idf.h"
#include "iof/iof.h"

static const uint8_t operator_key[65] = {0x04, /* then the other 64 bytes of the point */};
static const struct iof_key key = {.id = 1, .point = operator_key};

static struct iof_chip chip;
static struct iof_platform platform;
static const struct iof_config config = {
    .platform = &platform,
    .device_id = "my-device",   /* unique to each device */
    .firmware_version = "1.0.0",
    .hardware_revision = "r1",
    .keys = &key,
    .key_count = 1,
};

static void agent_start(void)
{
    if (nvs_flash_init() != ESP_OK || iof_esp_idf_chip(&chip) != 0 ||
        iof_esp_idf_platform(&chip, &platform) != 0 || iof_init(&config) != 0) {
        /* Every flag reads off. */
        return;
    }
    /* Start your link here. */
}
```

You also define two callbacks. `iof_app_report_ready` says a report is waiting, and your firmware decides when to send it. `iof_app_flag_changed` says a live flag turned on or off.

The agent does not open a connection. The component includes a [FreeRTOS transport](../../agent/ports/freertos/include/iof/freertos.h), and you supply the link under it. The sample uses the [serial example](../../agent/examples/serial/README.md) over UART, and a [connector](../../connectors/serial-example/README.md) on the other end passes flag sets and reports between the device and IoF. For a link of your own, see the [custom protocol guide](../../docs/custom-protocol.md).

## Read it, then confirm it

This is the main loop of the sample, cut down to the flag. `show` lights the LED:

```c
bool shown = false;

esp_task_wdt_add(NULL);
for (;;) {
    bool on = iof_flag_is_on(IOF_FLAG_STATUS_LED);

    esp_task_wdt_reset();
    if (on != shown) {
        shown = on;
        show(on);
    }
    /* The new behaviour ran and worked, so it ends its trial. */
    if (on)
        iof_flag_confirm(IOF_FLAG_STATUS_LED);
    vTaskDelay(pdMS_TO_TICKS(100));
}
```

A flag that has just turned on is **on trial**. While it is, the device turns it off by itself if:

- a panic, a watchdog reset or a CPU lockup ends a boot in which the firmware read the flag as on,
- your firmware calls `iof_flag_fail`, or
- the device passes its limit on time without server contact, having read the flag.

After a crash, if the device can't tell which flags were read, it reverts every flag on trial. The agent design covers [crashes and read marks](../../design/agent/v1.4.md#crash-detection-and-read-marks) and [lost contact](../../design/agent/v1.4.md#lost-contact), and the ESP-IDF design says [which resets count as a crash](../../design/esp-idf/v1.md#the-layer).

Confirming ends the trial, and a later crash no longer reverts the flag ([`iof/iof.h`](../../agent/core/include/iof/iof.h); [IOF-27](../../requirements/iof/v2.1.md#must-have)). So confirm only after the new code has done the thing that could go wrong. Lighting an LED is quickly proven. A new modem sequence is not proven until the link has come back up.

Two things to set up in your project:

- Keep `CONFIG_ESP_SYSTEM_PANIC` on a setting that reboots, and run a watchdog that ends a hang with a reset. The sample sets the task watchdog to panic.
- `esp_restart` does not count as a crash. If your error handling restarts on purpose because the new behaviour failed, call `iof_flag_fail` first. The ESP-IDF design explains [how a panic reaches the agent](../../design/esp-idf/v1.md#fatal-error).

## Turn it on with `iof`

The [sample's steps](../../samples/esp-idf/serial/README.md) build the server, make the signing key, build and flash the firmware, and start the connector. Step 2 there also creates the flag with `iof flag new status-led` and sets it off. For a flag of your own, give `iof flag new` the name your header declares.

With those running, turn the flag on for all devices:

```sh
iof flag set status-led on
```

The device gets the change at its [next check-in](../../design/server/v1.2.md#what-happens-at-a-check-in). In the sample that is every 5 seconds. A sleeping device gets it when it wakes.

Then see what the device says:

```sh
iof device list
iof device show <the ID iof device list printed>
```

Once the firmware has confirmed it, `status-led` shows `"state": "confirmed"` and `"pending": false`.

To go further than all devices, `iof flag set` takes `--device` or `--group`. `iof flag kill status-led` turns the flag off everywhere, at each device's next check-in. A device that reverted a flag keeps it off until you run `iof flag retry`. The server design says [how settings, kills and reverts combine](../../design/server/v1.2.md#resolving-a-devices-flags) and lists [each operator action](../../design/server/v1.2.md#operator-api).

## What has run where

**On QEMU for the ESP32**, in the repository's checks:

- The agent on the ESP-IDF layer: its store and signature check, and flag sets delivered through the FreeRTOS transport across several boots, with a panic, a task watchdog reset, `esp_restart` and a power cut. The power cut is QEMU stopped and started again on the same flash (`scripts/check-esp-idf.sh`; [design](../../design/esp-idf/v1.md)).
- The agent core's tests, built against the component, with external RAM.
- The sample, end to end with `iof-server` and the serial connector: the flag turns on and is confirmed, and turns off again (`scripts/test-esp-idf-sample.sh`; [sample](../../samples/esp-idf/serial/README.md)).

On QEMU, the layer's test and the sample are built for one core with no interrupt watchdog. QEMU does not emulate the LED.

**Built but not run:** the test application for the ESP32-C2 and ESP32-C3, and for the ESP32 against the packed registry component. The component's [manifest](../../agent/ports/esp-idf/iof/idf_component.yml) lists more chips than these checks build.

**On a real board:** nothing. The agent's ESP-IDF tests and the sample's steps have not been run on ESP32 hardware, and no test board is chosen yet. So the agent on two cores, and behaviour across a real power cut, are untested.

## What is not there yet

- No flash or RAM figures for ESP32. The repository's measurement, [`scripts/footprint.sh`](../../scripts/footprint.sh), builds the agent with Zephyr only.
- No Wi-Fi, MQTT, BLE or LwM2M transport for ESP-IDF. You write the link. The ESP-IDF design leaves [transports of its own](../../design/esp-idf/v1.md#non-goals) to later work.
- No firmware updates. IoF turns on behaviour that is already in the firmware ([IOF-69](../../requirements/iof/v2.1.md#wont-have)).
- A flag is on or off. There are no other values ([IOF-65](../../requirements/iof/v2.1.md#wont-have)) and no rollout by percentage ([IOF-57](../../requirements/iof/v2.1.md#wont-have)).

## Try it

The [quickstart](../../docs/quickstart.md) turns a flag on and shows a simulated device change what it does, with no hardware and no ESP-IDF.
