---
name: iof-firmware
description: Add the IoF agent to device firmware and put new behaviour behind IoF flags, as an IoF firmware developer, on Zephyr, ESP-IDF, FreeRTOS, ThreadX, bare metal, NuttX, Linux or Rust (Embassy). Use when asked to add IoF to firmware, set the agent's build settings, declare, read, confirm or fail a flag, handle a restart flag, record a crash, connect a transport such as LwM2M, BLE, MQTT or serial, or choose how the agent checks signatures.
---

# Add the IoF agent to firmware

The words used here (flag set, report, firmware developer, device server, check-in, on trial, live flag, restart flag) mean what the [Terms of the requirements][requirements/iof.md#terms] say. [What every firmware does][docs/firmware.md] has the steps every platform shares. This page says what to get right and what to ask the person.

## 1. Find the platform

Read the project to find the platform, and ask when it is not clear. Then read its reference, which says how to build the agent in and what records a crash. Add none of another platform's steps.

| Platform | Reference | Transports that are ready |
|---|---|---|
| Zephyr | [zephyr](references/zephyr.md) | LwM2M, BLE, MQTT; serial as an example |
| ESP-IDF | [esp-idf](references/esp-idf.md) | MQTT, BLE; serial as an example |
| FreeRTOS | [freertos](references/freertos.md) | MQTT; serial as an example |
| ThreadX | [threadx](references/threadx.md) | MQTT; serial as an example |
| Bare metal, with no operating system | [bare-metal](references/bare-metal.md) | MQTT; serial as an example |
| NuttX | [nuttx](references/nuttx.md) | MQTT, serial |
| Linux | [linux](references/linux.md) | MQTT, serial |
| Rust, such as on Embassy | [rust](references/rust.md) | MQTT, BLE; serial as an example |

A platform not listed has no port. The agent core is C99 and needs [the platform interface][agent/core/include/iof/platform.h]: tell the person that writing it is theirs, with the [agent design][design/agent.md] for what the core expects.

## 2. Ask for the settings IoF gives no default

IoF gives these no default, so the build stops until each is set. Do not invent values. Ask the person for each, with what [the settings table][docs/firmware.md#set-the-settings] says they weigh:

- `IOF_RECEIVE_BUFFER_SIZE`
- `IOF_SET_SLOT_SIZE`
- `IOF_SET_PIECE_SIZE`
- `IOF_CONTACT_LIMIT_S`, or `IOF_CONTACT_LIMIT_NEVER`
- `IOF_CONTACT_SAVE_S`
- `IOF_CONFIRM_SAVE_S`, when a flag has a condition

Zephyr and ESP-IDF set them in Kconfig, with `CONFIG_` in front. The platform's reference lists what it adds.

Ask too for the operator's public keys and their key IDs, the device ID (the name the connector gives IoF), the firmware version and the hardware revision. Ask whether the chip clears RAM on a watchdog reset, for `IOF_READ_MARKS_IN_FLASH`.

## 3. Declare and read flags

- Declare each flag as a file in the flags folder, by the name the operator gives it in IoF, and ask whether each is a live flag or a restart flag. A firmware with a restart flag defines `iof_app_restart_pending`.
- Start each flag file with a `#` line that says what the flag turns on, such as `# Uses the new radio profile.`, not when it changes: `iof flag sync` makes it the flag's description.
- To have the firmware's CI create its new flags, off, in IoF, use the GitHub Action or GitLab CI file of [the CI guide][docs/ci.md]. Its key needs a role with only `flags.create`; ask the operator for it.
- Define `iof_app_flag_changed` and `iof_app_report_ready`, and call `iof_init` early.
- Read a flag with `iof_flag_is_on` where the new behaviour starts, and keep the old behaviour as the path taken when it reads off: off is the safe state.
- A flag with no confirm call yet may state `confirm-after-seconds <n>` or `confirm-after-boots <n>` (or both) in its flag file. Ask the developer for the numbers; there is no default.
- Call `iof_flag_confirm` once the new behaviour has run and worked, and `iof_flag_fail` when it fails. Put each call where the firmware actually knows, not just after the read.

## 4. Make a crash revert

Do what the reference says records a crash. Without it, a crash reverts nothing. Never make the agent restart the device; restarting stays the firmware's decision.

## 5. Connect a transport

Ask which the product uses: LwM2M, BLE, MQTT, serial or a protocol of its own. None is the default. When the platform has it ready, use it as the reference says. When it does not, the transport is code to write against [`iof/core.h`][agent/core/include/iof/core.h], following the [custom protocol guide][docs/custom-protocol.md]: give it `iof_core_receive`, `iof_core_contact`, `iof_core_report_take`, `iof_core_report_delivered` and, where nothing else does, `iof_core_tick`. Say so before writing it.

Ask when the device should send a report: that policy is the firmware's.

The server side needs the matching connector, which is the integrator's job: [LwM2M][connectors/lwm2m-leshan], [BLE gateway][connectors/ble-gateway], [Android BLE][connectors/ble-android], [MQTT][connectors/mqtt], [serial][connectors/serial].

## 6. Choose how signatures are checked

Flag sets are signed with ECDSA P-256 over SHA-256. The reference says what checks them on the platform. Never leave a check that accepts everything, as the board's crash test application does.

## Check your work

Build. A build that stops names the setting that is missing or wrong.

<!-- x-release-please-start-version -->
[agent/core/include/iof/core.h]: https://github.com/noahdgrant/iof/blob/v0.3.1/agent/core/include/iof/core.h
[agent/core/include/iof/platform.h]: https://github.com/noahdgrant/iof/blob/v0.3.1/agent/core/include/iof/platform.h
[connectors/ble-android]: https://github.com/noahdgrant/iof/tree/v0.3.1/connectors/ble-android
[connectors/ble-gateway]: https://github.com/noahdgrant/iof/tree/v0.3.1/connectors/ble-gateway
[connectors/lwm2m-leshan]: https://github.com/noahdgrant/iof/tree/v0.3.1/connectors/lwm2m-leshan
[connectors/mqtt]: https://github.com/noahdgrant/iof/tree/v0.3.1/connectors/mqtt
[connectors/serial]: https://github.com/noahdgrant/iof/tree/v0.3.1/connectors/serial
[design/agent.md]: https://github.com/noahdgrant/iof/blob/v0.3.1/design/agent.md
[docs/ci.md]: https://github.com/noahdgrant/iof/blob/v0.3.1/docs/ci.md
[docs/custom-protocol.md]: https://github.com/noahdgrant/iof/blob/v0.3.1/docs/custom-protocol.md
[docs/firmware.md]: https://github.com/noahdgrant/iof/blob/v0.3.1/docs/firmware.md
[docs/firmware.md#set-the-settings]: https://github.com/noahdgrant/iof/blob/v0.3.1/docs/firmware.md#set-the-settings
[requirements/iof.md#terms]: https://github.com/noahdgrant/iof/blob/v0.3.1/requirements/iof.md#terms
<!-- x-release-please-end -->
