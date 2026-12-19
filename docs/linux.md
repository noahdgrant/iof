# Add IoF to a Linux program

<!-- group: Add to firmware -->

This guide is for the firmware developer who runs the IoF agent in a program on a Linux device. It says how to build the agent in and what the device gives it. [What every firmware does](firmware.md) says the rest: declaring flags, reading and confirming them, and the settings every build sets. The [POSIX design](../design/posix.md) says why the layer is shaped this way.

[`samples/linux/serial`](../samples/linux/serial/README.md) is a program to copy. It needs no hardware: it checks in with IoF over a pseudo terminal and changes its greeting while a flag is on.

## 1. Add IoF to your build

Check out IoF at a [release tag](https://github.com/noahdgrant/iof/releases). The build takes the agent core and the POSIX platform layer from the checkout, and [zcbor](https://github.com/NordicSemiconductor/zcbor), which `agent/zcbor.cmake` downloads. It needs OpenSSL 3, which checks signatures. In CMake, with `program` as your own target:

```cmake
set(iof_agent ${CMAKE_CURRENT_LIST_DIR}/iof/agent)
include(${iof_agent}/zcbor.cmake)
include(${iof_agent}/core/sources.cmake)
include(${iof_agent}/core/iof_flags.cmake)
find_package(OpenSSL 3 REQUIRED COMPONENTS Crypto)
find_package(Threads REQUIRED)

target_sources(program PRIVATE ${IOF_CORE_SOURCES}
  ${iof_agent}/ports/posix/src/posix_port.c)
target_include_directories(program PRIVATE ${iof_agent}/core/include
  ${iof_agent}/ports/posix/include)
target_link_libraries(program PRIVATE zcbor OpenSSL::Crypto Threads::Threads)
iof_declare_flags(program ${CMAKE_CURRENT_LIST_DIR}/flags)
```

## 2. Set the agent's settings

Define the [settings every build sets](firmware.md#set-the-settings) as compile definitions: `IOF_RECEIVE_BUFFER_SIZE`, `IOF_SET_SLOT_SIZE`, `IOF_SET_PIECE_SIZE`, `IOF_CONTACT_LIMIT_S` (or `IOF_CONTACT_LIMIT_NEVER`), `IOF_CONTACT_SAVE_S`, and `IOF_CONFIRM_SAVE_S` when a flag has a condition.

## 3. Give the agent the device

Fill in a `struct iof_posix_config` from [`iof/posix_port.h`](../agent/ports/posix/include/iof/posix_port.h) and open it with `iof_posix_open`. `iof_posix_platform` then gives the platform that `iof_init` takes. Each choice depends on your product:

- **`state_dir`**: a folder for the agent alone, on storage that survives a power cut.
- **`retained_path`**: a file for the read marks, on a RAM file system such as `/run`, so it outlives the process and not the computer.
- **`record_max` and `retained_len`**: the largest record the store takes, and `IOF_RETAINED_BYTES(IOF_FLAG_COUNT)` or more for the read marks.
- **`unknown_reboot`**: what a restart of the computer counts as when nothing names its cause, a power cut or a crash. There is no default: a power cut must revert nothing and a kernel panic must revert, and a board that can't tell them apart can't have both.
- **`reset_cause`**: optional, asks the board why it restarted. `iof_posix_watchdog_reset_cause` reads the Linux watchdog's answer.

Run one copy of the program on each state folder.

## 4. Record a crash

There is nothing to call when the program crashes: the next start sees that the last run did not end cleanly. So call `iof_posix_shutdown` when the program stops on purpose, such as on SIGINT or SIGTERM from a service manager, or that stop counts as a crash too. Run a watchdog, so a hang ends in a restart.

## 5. Connect a transport

The POSIX platform layer ticks nothing, so your program calls `iof_core_tick` at intervals, shorter than `IOF_CONTACT_SAVE_S` and `IOF_CONFIRM_SAVE_S`, with the link up or down.

**MQTT** is ready: [`iof/mqtt.h`](../agent/ports/posix/include/iof/mqtt.h), for the [MQTT connector](../connectors/mqtt/README.md). Add its files to the build:

```cmake
include(${iof_agent}/ports/posix/sources.cmake)
target_sources(program PRIVATE ${IOF_POSIX_MQTT_SOURCES})
```

It uses your program's own MQTT client: you give `iof_mqtt_init` a function that publishes, subscribe your client to `iof_mqtt_flag_set_topic` and `iof_mqtt_refusal_topic`, pass each message to `iof_mqtt_receive` and each acknowledgement to `iof_mqtt_published`, and call `iof_mqtt_report_send` when your policy says to send a report. It is tested with a fake client, and not yet against a broker.

**Serial** is ready: [`iof/posix_serial.h`](../agent/ports/posix/include/iof/posix_serial.h), for the [serial connector](../connectors/serial/README.md). Add its files to the build, with the largest report it sends, which has no default, such as 512 bytes:

```cmake
include(${iof_agent}/ports/posix/sources.cmake)
target_sources(program PRIVATE ${IOF_POSIX_SERIAL_SOURCES})
target_compile_definitions(program PRIVATE IOF_SERIAL_REPORT_SIZE=512)
```

Open the port and set it to raw bytes at the connector's speed, give the descriptor to `iof_posix_serial_start`, and call `iof_posix_serial_step` over and over from a thread of your choosing. The step calls `iof_core_tick` while the port works; after it returns -1, call `iof_core_tick` yourself. Call `iof_posix_serial_report_send` when your policy says to send a report. The [sample](../samples/linux/serial/src/main.c) does all of it.

For LwM2M, BLE or a protocol of your own, the transport is yours to write: see the [custom protocol guide](custom-protocol.md).
