+++
title = "How a device turns a bad flag off by itself"
date = 2026-12-08
description = "A new flag is on trial until the firmware confirms it. What reverts it, and what the device and the server know at each step."
draft = true
+++

A new behaviour can break the device that runs it. It can crash it in a loop, hang it until the watchdog fires, or take down the very link you would use to turn it off. A switch on a server doesn't help a device that can't hear the server.

So in IoF (Internet of Flags) the device makes that call itself. A flag that has just turned on is **on trial**. The firmware ends the trial by confirming the flag. Until it does, the device can revert it, with no help from the server.

This post follows one flag through its life. The [agent design](../../design/agent.md) and the [protocol design](../../design/protocol.md) are the sources for what the device does, and the [server design](../../design/server.md) for what the server does.

```mermaid
stateDiagram-v2
    off --> on_trial: flag set turns it on
    on_trial --> confirmed: firmware confirms
    on_trial --> reverted: reset, failure or lost contact
    confirmed --> on_trial: firmware update
    on_trial --> off: turned off or disabled
    confirmed --> off: turned off or disabled
    reverted --> on_trial: retried, while set on
```

## The flag in firmware

The firmware declares its flags when it is built, by the names the operator uses. This one has a live flag, which changes while the firmware runs, and a restart flag, which changes at the next restart:

```c
#include "iof/flags.h"

#define APP_FLAGS(X)                          \
    X(NEW_FILTER, "new-filter", IOF_LIVE)     \
    X(NEW_MODEM,  "new-modem",  IOF_RESTART)
IOF_DEFINE_FLAGS(APP_FLAGS)
```

Where the new behaviour would run, the firmware reads the flag, then says how it went:

```c
void filter(struct sample *s)
{
    if (iof_flag_is_on(IOF_FLAG_NEW_FILTER)) {
        if (new_filter(s)) {
            iof_flag_confirm(IOF_FLAG_NEW_FILTER); /* ignored unless on trial */
            return;
        }
        iof_flag_fail(IOF_FLAG_NEW_FILTER); /* ignored unless on trial */
    }
    old_filter(s);
}
```

`new_filter` and `old_filter` stand for your own code. Reading a flag needs no server contact. Code that refers to a flag the list doesn't declare, such as a mistyped `IOF_FLAG_NEW_FLITER`, fails the build. The build can't check a name in the list against the server's, so `"new-filter"` must match the operator's name exactly. The calls are in [`iof/iof.h`](../../agent/core/include/iof/iof.h).

## One flag's life

We follow `new-filter` on one device.

### Before: off

**The device** reads the flag as off. It does so on a new device, before the agent starts, and until a valid flag set turns the flag on.

**The server** learns which flags the firmware declares from the device's report. A flag set only carries flags the device declared.

### You turn it on

```sh
iof flag create new-filter
iof flag set new-filter on
```

**The server** now wants the flag on. `iof device show` marks it `"pending": true`: what the server wants and what the device last reported differ.

**The device** knows nothing yet. Nothing reaches it before its next check-in.

### The check-in: on trial

At the check-in the server signs a flag set for this one device, and the connector in your device server passes it on. The device verifies the signature, the device ID and the set's number, stores the whole set, and only then changes any flag.

**The device** puts `new-filter` on trial and reads it as on. It keeps that state across power cycles. It records which flags on trial the firmware has read.

**The server** still shows the change as pending until a report arrives. The firmware decides when reports are sent. Once one does, the flag shows `"state": "on_trial"`. The server never sees the reads themselves.

A trial has no deadline of its own. If the code behind the flag runs once a month, or not at all, the flag stays on trial until the firmware confirms it or something turns it off.

### The good ending: confirmed

`new_filter` works, and the firmware calls `iof_flag_confirm`.

**The device** ends the trial. A crash or lost contact no longer reverts this flag, so confirm only after the new behaviour has done the thing that could have gone wrong. A firmware update puts confirmed flags back on trial, because the new code is unproven.

**The server** shows `"state": "confirmed"` after the next report.

### The other ending: reverted

While the flag is on trial, three things revert it.

| What happened | Which flags on trial revert | `revert_reason` |
|---|---|---|
| A crash or watchdog reset | Those the firmware read as on in the boot that ended | `reset` |
| The firmware called `iof_flag_fail` | The one it named | `failure` |
| Too long without server contact | Those the firmware has read since they turned on | `lost_contact` |

**A crash or watchdog reset** is handled at the next start, before any flag reads on. If the device can't tell which flags on trial were read, it reverts all of them. A power cut on its own reverts nothing: losing power says nothing about the new code. Detecting a crash needs your platform's help. On Zephyr, run a watchdog to catch hangs, and mark a fatal error before you restart, as the [Zephyr guide](../../docs/zephyr.md) describes:

```c
void k_sys_fatal_error_handler(unsigned int reason, const struct arch_esf *esf)
{
	iof_record_fatal();
	sys_reboot(SYS_REBOOT_COLD);
}
```

**Lost contact** counts powered-on time since the last successful check-in, added up across restarts. Time powered off doesn't count. You set the limit when you build the firmware, or you state "never". IoF has no default, and a build with neither fails. You also set how often the count is saved. A restart loses what wasn't saved.

**The device** turns a live flag off at once, and a restart flag from its next start. It remembers why, and gives the revert a number. The flag stays off through power cycles, new flag sets and firmware updates until an operator retries it.

**The server** knows nothing until a report gets through. A device that reverted for lost contact is by definition one you aren't hearing from, so `iof device show` keeps showing the last state it reported. When the report arrives, it shows what happened:

```json
"name": "new-filter",
"resolution": "reverted",
"state": "reverted",
"revert_reason": "reset"
```

The server then leaves the flag out of that device's sets. That holds even if the device is factory reset and forgets the revert.

### Retry

Once you have found the cause, you can ask the device to try again:

```sh
iof flag retry new-filter --device sensor-17
```

Leave out `--device` to retry on every device that reverted it. A retry names the revert by its number, so an old retry can't clear a newer revert. It travels in a flag set only while the server wants the flag on for that device, and the device then starts a new trial. If you have turned the flag off or disabled it, the device stays reverted. The retry waits until you turn the flag on again, enabling it first if it is disabled.

## When a change waits for a restart

Some behaviour can't change under running code. Declare it `IOF_RESTART`, and its state changes at once but the value `iof_flag_is_on` returns changes only at the next start. The agent never restarts your device. It tells your handler that a change is waiting, and why:

```c
void iof_app_restart_pending(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag;
    switch (reason) {
    case IOF_REASON_CHANGE: /* a flag set turned it on or off */
        restart_when_idle();
        break;
    case IOF_REASON_DISABLE: /* a flag set disabled it */
    case IOF_REASON_REVERT: /* the device reverted it */
        restart_soon();
        break;
    }
}
```

`restart_when_idle` and `restart_soon` are yours. A build with a restart flag and no handler fails to link. While the flag waits to turn on, it reads off and `iof_flag_confirm` is ignored, because the new behaviour hasn't run. The report marks the flag as waiting for a restart.

`IOF_REASON_REVERT` says that the device reverted the flag, and the report says why. A revert after a crash is settled during startup, so it calls no handler: the flag already reads off.

Live flags have a matching callback, `iof_app_flag_changed`, with the same reasons.

## Why off is the safe state

A flag guards new behaviour. Off is the code path the firmware had before the flag turned on. So when the device can't tell what it should run, it runs with the flag off:

- before the agent has started, or when it fails to start,
- when no valid flag set has turned the flag on,
- when the stored records or the stored set fail their checks,
- when it can't tell which flags were read before a crash,
- when the last startup itself crashed, for that one boot, so that a fault in applying flags can't loop forever.

This is also why a flag is on or off and carries no other value. There is always one thing to fall back to.

## What this doesn't cover

- **A fault nothing notices.** If the new behaviour is wrong but doesn't crash, your firmware doesn't call `iof_flag_fail` and check-ins still work, the flag stays on. Disable it with `iof flag disable`.
- **A confirmed flag that turns out bad.** A crash, lost contact and `iof_flag_fail` no longer revert it. Disable it or turn it off.
- **Speed from the server.** Disabling a flag, like any change, waits for the device's next check-in.
- **Blame.** The device doesn't know what caused a crash. An unrelated crash still reverts the flags on trial that were read, and you retry them. Read a flag where you use it, not all of them at boot.
- **The rest of the fleet.** One device's revert changes nothing on another. IoF doesn't halt a rollout from device reports by itself.
- **Proof of reports.** Flag sets are signed, reports are not. The server trusts the connector that delivers them.

The [requirements](../../requirements/iof.md) list what IoF must do and what it leaves out.

## Try it

The [quickstart](../../docs/quickstart.md) turns a flag on and shows a simulated device change what it does, then report it confirmed. It needs no hardware.
