+++
title = "A feature flag in a Zephyr application"
date = 2026-12-08
description = "Add IoF from west.yml, declare, read and confirm a flag, turn it on with iof, and see what the agent costs in flash and RAM."
draft = true
+++

IoF (Internet of Flags) lets you ship new firmware behaviour switched off, then turn it on for the devices you choose. This post puts one flag into a Zephyr application. It follows the [Zephyr guide](../../docs/zephyr.md) and the [LwM2M sample](../../samples/zephyr/lwm2m/src/main.c), which runs a new greeting while the flag `new-greeting` is on.

Flag sets reach the device through the LwM2M client your application already has. The agent opens no connection of its own.

## Add IoF from `west.yml`

IoF needs Zephyr 4.3, with the `mbedtls` and `zcbor` modules. This is the sample's [`west.yml`](../../samples/zephyr/lwm2m/west.yml):

```yaml
manifest:
  projects:
    - name: zephyr
      url: https://github.com/zephyrproject-rtos/zephyr
      revision: v4.3.0
      import:
        name-allowlist:
          - mbedtls
          - zcbor
    - name: iof
      url: https://github.com/noahdgrant/iof
      revision: v0.1.0
      path: modules/lib/iof
```

Add your board's modules, such as its HAL, to the allowlist. Then run `west update`. IoF is a Zephyr module, so your `CMakeLists.txt` needs no module path.

**On v0.1.0, lost contact needs one call from you.** The agent is meant to revert a flag on trial when a device goes too long without server contact. In v0.1.0 the Zephyr package never counts that time by itself. Call `iof_core_tick`, from [`iof/core.h`](../../agent/core/include/iof/core.h), at intervals, for example from your main loop. On the repository's main branch the package makes this call itself, as the [guide](../../docs/zephyr.md#4-declare-flags-start-the-agent-and-read-a-flag) describes, but v0.1.0 came before that.

## Set the sizes and limits

Turn the agent on in `prj.conf`. These are the sample's [values](../../samples/zephyr/lwm2m/prj.conf), which show the shape and are not advice:

```
CONFIG_FLASH=y
CONFIG_FLASH_MAP=y
CONFIG_IOF=y
CONFIG_IOF_RETAINED_SIZE=32
CONFIG_IOF_RECEIVE_BUFFER_SIZE=1024
CONFIG_IOF_SET_SLOT_SIZE=1024
CONFIG_IOF_SET_PIECE_SIZE=256
CONFIG_IOF_CONTACT_LIMIT_S=86400
CONFIG_IOF_CONTACT_SAVE_S=3600
CONFIG_IOF_LWM2M_OBJECT_ID=32769
CONFIG_IOF_LWM2M_REPORT_SIZE=512
```

None of the `CONFIG_IOF_` numbers has a default, because the right value depends on your product. The build stops and names the one that is missing. The guide's [table](../../docs/zephyr.md#2-set-the-agent-s-settings) says what each decides and what you weigh. If lost contact must never revert a flag, set `CONFIG_IOF_CONTACT_LIMIT_NEVER=y` in place of the two contact settings.

The sample also turns on `CONFIG_REBOOT` for its fatal error handler, and raises the main and system work queue stacks. The agent checks each flag set's signature on that queue.

The agent needs a flash partition of its own, named in a board overlay:

```dts
/ {
	chosen {
		iof,partition = &storage_partition;
	};
};
```

## Declare a flag

Your flags go in one header. The name in quotes is the one the operator gives the flag in IoF:

```c
/* src/app_flags.h */
#include "iof/flags.h"

#define APP_FLAGS(X)                                    \
	X(NEW_GREETING, "new-greeting", IOF_LIVE)       \
	X(NEW_RADIO_PROFILE, "new-radio-profile", IOF_RESTART)
IOF_DEFINE_FLAGS(APP_FLAGS)
```

Name the header to the build, in `CMakeLists.txt`:

```cmake
zephyr_compile_definitions("IOF_FLAGS_HEADER=\"app_flags.h\"")
zephyr_include_directories(src)
```

A mistyped `IOF_FLAG_...` fails the build. A live flag changes while the firmware runs. A restart flag changes at the next start. The agent never restarts the device itself ([IOF-86](../../requirements/iof/v2.1.md#must-have)), so a firmware with a restart flag defines `iof_app_restart_pending` and chooses when ([firmware interface](../../design/agent/v1.4.md#firmware-interface)).

## Start the agent

Start it before the LwM2M client. This is cut down from the sample, which also checks for errors:

```c
static const uint8_t operator_key[] = {
#include "operator_key.inc"
};
static const struct iof_key key = {.id = 1, .point = operator_key};

static struct iof_platform platform;
static const struct iof_config config = {
	.platform = &platform,
	.device_id = device_id,     /* the LwM2M endpoint name */
	.firmware_version = "1.0.0",
	.hardware_revision = "r1",
	.keys = &key,
	.key_count = 1,
};

/* in main */
iof_zephyr_platform(&platform);
iof_init(&config);
```

Three things to get right:

- **The key.** A flag set that isn't signed with a key in your firmware changes nothing ([IOF-36](../../requirements/iof/v2.1.md#must-have)). The sample's `operator_key.inc` holds a test key whose private half is public. Replace it with [your operator's public key](../../docs/install.md#3-make-the-signing-key).
- **The device ID.** With the Leshan connector it must be the LwM2M endpoint name. The sample uses the hardware ID in hex for both.
- **The crash test.** `iof_zephyr_platform` returns `-ENOTSUP` on a chip that reports neither a watchdog nor a lockup reset cause. You then supply `reset_was_crash` and `reset_handled`, or the agent doesn't start and every flag reads off. The sample's stand-in for `native_sim` never finds a crash. Don't copy it to a board.

You also define two callbacks, from [`iof/iof.h`](../../agent/core/include/iof/iof.h): `iof_app_flag_changed`, when a live flag turns on or off, and `iof_app_report_ready`, when a report is waiting.

## Connect the LwM2M client

Pass the client's events to IoF's transport:

```c
static void rd_event(struct lwm2m_ctx *ctx, enum lwm2m_rd_client_event event)
{
	ARG_UNUSED(ctx);
	iof_lwm2m_rd_event(event);
}

static void observe_event(enum lwm2m_observe_event event, struct lwm2m_obj_path *path,
			  void *user_data)
{
	iof_lwm2m_observe_event(event, path, user_data);
}
```

Give both to `lwm2m_rd_client_start`. Then call `iof_lwm2m_report_send` when your own policy says to send a report. A report that isn't delivered stays pending, so call it again later. The transport works with LwM2M 1.0 or 1.1 ([`iof/lwm2m.h`](../../agent/zephyr/include/iof/lwm2m.h)).

## Read it, then confirm it

This is the sample's main loop. `report_ready` is a semaphore that `iof_app_report_ready` gives:

```c
while (true) {
	(void)k_sem_take(&report_ready, K_SECONDS(5));
	(void)iof_lwm2m_report_send();

	if (iof_flag_is_on(IOF_FLAG_NEW_GREETING)) {
		LOG_INF("hello from the new greeting");
		/* It ran and worked, so it ends its trial. */
		iof_flag_confirm(IOF_FLAG_NEW_GREETING);
	}
}
```

On v0.1.0, this loop is a place for the `iof_core_tick` call.

A flag that has just turned on is **on trial**. While it is, the device turns it off by itself if:

- a crash or watchdog reset ends a boot in which the firmware read the flag as on,
- your firmware calls `iof_flag_fail`, or
- the device passes its limit on time without server contact, having read the flag.

After a crash, if the device can't tell which flags were read, it reverts every flag on trial. The agent design covers [crashes](../../design/agent/v1.4.md#crash-detection-and-read-marks) and [lost contact](../../design/agent/v1.4.md#lost-contact). Confirming ends the trial, and a later crash no longer reverts the flag ([IOF-27](../../requirements/iof/v2.1.md#must-have)). So confirm only after the new code has done the thing that could go wrong.

For a crash to count, run your chip's watchdog to catch hangs, and mark a fatal error before you restart:

```c
void k_sys_fatal_error_handler(unsigned int reason, const struct arch_esf *esf)
{
	iof_record_fatal();
	sys_reboot(SYS_REBOOT_COLD);
}
```

A crash test of your own never sees that mark, so it has to find the crash itself.

## Turn it on with `iof`

You need three things on the other side:

1. An IoF server and the `iof` tool, from the [install guide](../../docs/install.md).
2. An Eclipse Leshan server with IoF's [Leshan connector](../../connectors/leshan/README.md) attached, set to the same object ID as the firmware. The connector is a library that you add to your Leshan server.
3. The firmware, pointed at that server. In the sample that is `CONFIG_APP_LWM2M_SERVER`. The sample connects with no LwM2M security, so set up your own for a real link.

Create the flag under the name your header declares, and turn it on for all devices:

```sh
iof flag new new-greeting
iof flag set new-greeting on
```

The device gets the change at its [next check-in](../../design/server/v1.2.md#what-happens-at-a-check-in). A sleeping device gets it when it wakes. Then see what the device says:

```sh
iof device list
iof device show <the ID iof device list printed>
```

Once the firmware has confirmed it, `new-greeting` shows `"state": "confirmed"` and `"pending": false`.

`iof flag set` also takes `--device` or `--group`. `iof flag kill new-greeting` turns the flag off everywhere, at each device's next check-in. A device that reverted a flag keeps it off until you run `iof flag retry`. The server design says [how settings, kills and reverts combine](../../design/server/v1.2.md#resolving-a-devices-flags).

## What it costs in flash and RAM

Measured with [`scripts/footprint.sh`](../../scripts/footprint.sh), which builds a small application with the agent and without it, and takes the difference:

- Board: `mps2/an385`, an **emulated** Cortex-M3. These are the sizes the linker reports, not figures from real hardware.
- Zephyr 4.3.0, `arm-zephyr-eabi-gcc` 12.2.0 from Zephyr SDK 0.17.0.
- Configuration: [`tests/footprint/iof.conf`](../../tests/footprint/iof.conf), with one flag, at commit `a8ed77cf7651`. That is newer than v0.1.0.

| Slot size (example) | Flash | RAM | Flag set storage (flash) |
|---|---|---|---|
| 1024 bytes | 41384 bytes | 5700 bytes | 2152 bytes |
| 4096 bytes | 41384 bytes | 8772 bytes | 8608 bytes |

Each build sets the receive buffer to the slot size, so the core's receive buffer, and RAM with it, grows too. Flag set storage is on top of the flash column. It is only the two slots: your partition also holds a record per flag, other records and NVS's overhead.

**The LwM2M transport is not in these figures.** Nor is your LwM2M client, or any stack you enlarge. [The transport](../../agent/zephyr/src/lwm2m.c) has buffers of its own. Add these to the RAM column:

- `CONFIG_IOF_RECEIVE_BUFFER_SIZE` bytes, once more. The transport collects the flag set in its own buffer, separate from the core's.
- `CONFIG_LWM2M_COAP_BLOCK_SIZE` bytes, for the piece of a flag set being written.
- Twice `CONFIG_IOF_LWM2M_REPORT_SIZE` bytes, for reports.

That list is the buffers only, not the transport's code or its other state. To measure the agent on your own board, run the script for it. The board needs an overlay in `tests/footprint/boards`.

## What has run where

The repository's checks build the LwM2M sample for `native_sim`, from its `west.yml` but with the checkout in place of the pinned tag. They don't run it. A [separate test application](../../tests/end-to-end/device) runs on `native_sim` against a real IoF server and the Leshan connector, on LwM2M 1.0 and 1.1 ([the test](../../scripts/test-end-to-end.sh)).

## What it doesn't do

- **Reach a device before its next check-in.** A kill waits too.
- **Carry values.** A flag is on or off ([IOF-65](../../requirements/iof/v2.1.md#wont-have)), and there is no rollout by percentage ([IOF-57](../../requirements/iof/v2.1.md#wont-have)).
- **Update firmware.** IoF turns on behaviour that is already in it ([IOF-69](../../requirements/iof/v2.1.md#wont-have)).

Not on LwM2M? The guide also covers [BLE](../../docs/zephyr.md#6-or-connect-it-over-ble) and [MQTT](../../docs/zephyr.md#7-or-connect-it-over-mqtt). Both transports are newer than v0.1.0, so that tag has neither.

## Try it

The [quickstart](../../docs/quickstart.md) turns a flag on and shows a simulated device change what it does, with no hardware and no Zephyr.
