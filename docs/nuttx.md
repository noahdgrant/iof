# Add IoF to a NuttX firmware

<!-- group: Add to firmware -->

This guide is for the firmware developer who adds the IoF agent to a firmware on Apache NuttX. It says how to build the agent in and what your board gives it. [What every firmware does](firmware.md) says the rest: declaring flags, reading and confirming them, and the settings every build sets. The [POSIX design](../design/posix.md) says why the layer is shaped this way.

[`samples/nuttx/serial`](../samples/nuttx/serial/README.md) is a firmware to copy: on the STM32L476 Discovery kit it checks in with IoF over a serial link and lights an LED while a flag is on.

## 1. Add IoF to your build

Check out IoF at a [release tag](https://github.com/noahdgrant/iof/releases). The agent runs on NuttX's POSIX calls, in a CMake build of NuttX, as an external application. [`agent/ports/nuttx/sources.cmake`](../agent/ports/nuttx/sources.cmake) sets `IOF_NUTTX_SOURCES` and `IOF_NUTTX_INCLUDES`: the agent core, the zcbor release it needs, the POSIX platform layer and the MQTT transport. `IOF_NUTTX_SERIAL_SOURCES` is the serial transport, for a firmware that uses it (step 5). In your application's `CMakeLists.txt`:

```cmake
set(iof_root ${CMAKE_CURRENT_LIST_DIR}/iof) # your checkout
include(${iof_root}/agent/ports/nuttx/sources.cmake)
include(${iof_root}/agent/core/iof_flags.cmake)
set(iof_flags_dir ${CMAKE_CURRENT_BINARY_DIR}/iof_flags)
iof_flags_generate(${CMAKE_CURRENT_LIST_DIR}/flags ${iof_flags_dir}/iof_flags.h)

# Your values: see step 2.
set(iof_settings IOF_POSIX_MBEDTLS "IOF_FLAGS_HEADER=\"iof_flags.h\""
  IOF_RECEIVE_BUFFER_SIZE=... IOF_SET_SLOT_SIZE=... IOF_SET_PIECE_SIZE=...
  IOF_CONTACT_LIMIT_S=... IOF_CONTACT_SAVE_S=...)

nuttx_add_library(iof_agent)
target_sources(iof_agent PRIVATE ${IOF_NUTTX_SOURCES})
target_include_directories(iof_agent PRIVATE ${IOF_NUTTX_INCLUDES} ${iof_flags_dir})
target_compile_definitions(iof_agent PRIVATE ${iof_settings})
target_link_libraries(iof_agent PUBLIC mbedtls)
```

Your application is built with the same include folders and definitions. The [sample's `CMakeLists.txt`](../samples/nuttx/serial/CMakeLists.txt) is the whole of it. NuttX needs `CONFIG_CRYPTO_MBEDTLS`, whose mbedTLS checks signatures, and a RAM file system such as tmpfs.

## 2. Set the agent's settings

`iof_settings` above holds the [settings every build sets](firmware.md#set-the-settings): `IOF_RECEIVE_BUFFER_SIZE`, `IOF_SET_SLOT_SIZE`, `IOF_SET_PIECE_SIZE`, `IOF_CONTACT_LIMIT_S` (or `IOF_CONTACT_LIMIT_NEVER`), `IOF_CONTACT_SAVE_S`, and `IOF_CONFIRM_SAVE_S` when a flag has a condition. It also holds `IOF_POSIX_MBEDTLS` and `IOF_FLAGS_HEADER`.

## 3. Give the agent your board

Fill in a `struct iof_posix_config` from [`iof/posix_port.h`](../agent/ports/posix/include/iof/posix_port.h) and open it with `iof_posix_open`. `iof_posix_platform` then gives the platform that `iof_init` takes.

- **`state_dir`**: a folder for the agent alone, on a file system that survives a power cut, such as littlefs on the chip's flash.
- **`boot_marker_path`**: a file on a RAM file system. NuttX has no boot ID, and this stands in for it.
- **`retained_path` or `retained_memory`**: where the read marks live: a file on the RAM file system, or memory your firmware keeps through a reset.
- **`record_max` and `retained_len`**: the largest record the store takes, and `IOF_RETAINED_BYTES(IOF_FLAG_COUNT)` or more.
- **`unknown_reboot`**: what a restart counts as when nothing names its cause, a power cut or a crash. There is no default.
- **`reset_cause`**: why the board restarted. `iof_nuttx_reset_cause` from [`iof/nuttx.h`](../agent/ports/nuttx/include/iof/nuttx.h) asks NuttX, and needs `CONFIG_BOARDCTL_RESET_CAUSE` and a board that answers. Otherwise give a function of your own, as [the STM32L476 board glue](../agent/ports/nuttx/stm32l476vg-disco) does.

## 4. Record a crash

There is nothing to call: the next start decides from the boot marker and the board's reset cause. Call `iof_posix_shutdown` when the firmware restarts on purpose. Run a watchdog, started before the agent, so a hang ends in a reset the next start counts. An assertion resets the board only when NuttX is built to (`CONFIG_BOARD_RESET_ON_ASSERT`).

## 5. Connect a transport

The POSIX platform layer ticks nothing, so your firmware calls `iof_core_tick` at intervals, shorter than `IOF_CONTACT_SAVE_S` and `IOF_CONFIRM_SAVE_S`, with the link up or down.

**MQTT** is ready: [`iof/mqtt.h`](../agent/ports/posix/include/iof/mqtt.h), for the [MQTT connector](../connectors/mqtt/README.md). It is already in `IOF_NUTTX_SOURCES` and uses your own MQTT client, such as MQTT-C from NuttX's apps: you give `iof_mqtt_init` a function that publishes, subscribe your client to `iof_mqtt_flag_set_topic` and `iof_mqtt_refusal_topic`, pass each message to `iof_mqtt_receive` and each acknowledgement to `iof_mqtt_published`, and call `iof_mqtt_report_send` when your policy says to send a report. It is tested with a fake client, and not yet against a broker.

**Serial** is ready: [`iof/posix_serial.h`](../agent/ports/posix/include/iof/posix_serial.h), for the [serial connector](../connectors/serial/README.md). Add `${IOF_NUTTX_SERIAL_SOURCES}` to your agent library's sources, and `IOF_SERIAL_REPORT_SIZE`, the largest report it sends, to `iof_settings`; it has no default. Open the port and set it to raw bytes at the connector's speed, give the descriptor to `iof_posix_serial_start`, and call `iof_posix_serial_step` over and over from a thread of your choosing. The step calls `iof_core_tick` while the port works; after it returns -1, call `iof_core_tick` yourself. Call `iof_posix_serial_report_send` when your policy says to send a report. The [sample](../samples/nuttx/serial/src/main.c) does all of it. CI builds the sample for its board, and runs the transport on NuttX's simulator in a test firmware, `tests/end-to-end/nuttx-serial-device`.

For LwM2M, BLE or a protocol of your own, the transport is yours to write: see the [custom protocol guide](custom-protocol.md).
