---
name: iof-firmware
description: Add the IoF agent to a Zephyr application and put new behaviour behind IoF flags, as an IoF firmware developer. Use when asked to add IoF to firmware, set the agent's Kconfig settings, declare, read, confirm or fail a flag, handle a restart flag, call iof_record_fatal from the fatal error handler, or choose how the agent checks signatures.
---

# Add the IoF agent to Zephyr firmware

The words used here (flag set, report, firmware developer, device server, check-in, on trial, live flag, restart flag) mean what the [Terms of the requirements](../../requirements/iof.md#terms) say. The steps are in the [Zephyr guide](../../docs/zephyr.md); follow it section by section, and read each header it links for the exact calls. This page says what to get right and what to ask the person.

## 1. Add IoF to the build

Follow [step 1](../../docs/zephyr.md#1-add-iof-to-westyml): add IoF to the application's `west.yml`, pinned to a release tag, and turn it on with `CONFIG_IOF`.

## 2. Ask for the settings IoF gives no default

IoF gives these settings no default, so the build stops until each is set. Do not invent values. Ask the person for each, with what [step 2](../../docs/zephyr.md#2-set-the-agents-settings) says they weigh:

- `CONFIG_IOF_RETAINED_SIZE`
- `CONFIG_IOF_RECEIVE_BUFFER_SIZE`
- `CONFIG_IOF_SET_SLOT_SIZE`
- `CONFIG_IOF_SET_PIECE_SIZE`
- `CONFIG_IOF_CONTACT_LIMIT_S`, or `CONFIG_IOF_CONTACT_LIMIT_NEVER`
- `CONFIG_IOF_CONTACT_SAVE_S`
- `CONFIG_IOF_LWM2M_OBJECT_ID`, which the integrator configures in the connector too
- `CONFIG_IOF_LWM2M_REPORT_SIZE`
- `CONFIG_IOF_BLE_REPORT_SIZE`, when the device reaches IoF over BLE instead of LwM2M
- `CONFIG_IOF_MQTT_REPORT_SIZE`, when the device reaches IoF over MQTT instead of LwM2M

Ask too whether the chip clears RAM on a watchdog reset, for `CONFIG_IOF_READ_MARKS_IN_FLASH`, and which flash partition the agent may have for its own ([step 3](../../docs/zephyr.md#3-give-it-its-devicetree-and-subsystems)).

## 3. Declare and read flags

Follow [step 4](../../docs/zephyr.md#4-declare-flags-start-the-agent-and-read-a-flag):

- Declare each flag in the flags header by the name the operator gives it in IoF, as [`iof/flags.h`](../../agent/core/include/iof/flags.h) shows, and ask the person whether each is a live flag or a restart flag. A firmware with a restart flag defines `iof_app_restart_pending`.
- Define `iof_app_flag_changed` and `iof_app_report_ready`, then call `iof_zephyr_platform` and `iof_init` early in `main`.
- Read a flag with `iof_flag_is_on` where the new behaviour starts, and keep the old behaviour as the path taken when it reads off: off is the safe state.
- A flag with no confirm call yet may state `confirm-after-seconds <n>` or `confirm-after-boots <n>` (or both) in its flag file, with `CONFIG_IOF_CONFIRM_SAVE_S` set, and the agent confirms it once it has run that long with no crash. Ask the developer for the numbers; there is no default.
- Call `iof_flag_confirm` once the new behaviour has run and worked, and `iof_flag_fail` when it fails. Put each call where the firmware actually knows, not just after the read.

## 4. Record a crash

Call `iof_record_fatal` from the application's `k_sys_fatal_error_handler`, before it restarts the device, as step 4 of the guide shows. Without it, a crash reverts nothing. Never make the agent restart the device; restarting stays the firmware's decision.

## 5. Connect the transport

Follow [step 5](../../docs/zephyr.md#5-connect-it-to-the-lwm2m-client): pass the LwM2M client's registration and observe events to `iof_lwm2m_rd_event` and `iof_lwm2m_observe_event`, and call `iof_lwm2m_report_send` when the person's reporting policy calls for one. Ask them for that policy.

Over MQTT instead, follow [step 7](../../docs/zephyr.md#7-or-connect-it-over-mqtt), and ask the person for the topics too: IoF has no default for them.

## 6. Choose how signatures are checked

Signatures are checked through mbedTLS by default. On a chip without hardware crypto, tell the person about the p256-m driver and what it changes, from [the hardware tests guide](../../docs/hardware-tests.md#p256-m-on-a-chip-with-no-crypto-accelerator), and let them choose. It is not the agent's default.

## Check your work

Build for `native_sim` as the guide's [sample](../../samples/zephyr/lwm2m) does. A build that stops names the setting that is missing or wrong.
