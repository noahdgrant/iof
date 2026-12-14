+++
title = "Feature flags on devices are a different problem"
date = 2026-12-08
description = "Devices sleep, pay for their links, run many firmware versions and can't be fixed by hand. A flag system has to be built for that."
draft = true
+++

On the web, a feature flag is a small thing. The code asks a service whether a behaviour is on, the service answers, and if the behaviour turns out to be wrong you switch it off and the next request takes the old path. The server running the code is yours. You can read its logs, restart it and deploy over it.

Firmware on a device in the field gives you none of that, and a flag system that assumes it will let you down.

## What is different

**Devices sleep.** A battery device wakes, does its work, perhaps talks to a server, and goes quiet again. You can't push a change to it. It gets the change the next time it checks in, and that includes the change that turns something off.

**Links are metered.** On a cellular or satellite link every message costs money and energy. A flag client that polls on a timer to ask whether anything changed is spending both to hear "no".

**Many firmware versions run at once.** A fleet is rarely on one version. Some devices missed an update, some were rolled back, and some hardware revisions can't run what the others can. "Turn it on" has to mean "turn it on where the code for it exists and works".

**Nobody can fix a bad change by hand.** If new behaviour makes a device crash in a loop, or breaks the very link it would hear from you on, a kill switch on a server doesn't reach it. The device may be on a pole, in a field or inside someone's wall.

## What IoF does about it

IoF (Internet of Flags) is feature flags for IoT devices. You ship new behaviour in firmware switched off, then turn it on for the devices you choose. A flag is on or off and carries no other value.

It uses the connection the device already has. Devices keep talking to their device server, and a connector there passes IoF's messages through. When nothing about a device's flags has changed, IoF adds no message to its link (on LwM2M 1.0 it subscribes to reports at each registration, and that is the exception).

You can limit a flag to chosen firmware versions and hardware revisions, and the device holds to the version limit by itself, even if its firmware changes while it is offline.

Each device gets its own signed flag set, and verifies it before changing anything.

## Revert on the device

The part that answers the last problem has to live on the device, because the server may never hear from it again.

A flag that has just been turned on is **on trial**. It stays on trial until the firmware says the new behaviour worked. While it is on trial, the device turns it off by itself when:

- the device has a crash or watchdog reset after the firmware read the flag as on,
- the firmware reports that the behaviour failed, or
- the device goes longer without server contact than its limit allows. The firmware developer sets that limit, or says "never". IoF has no default, because a wrong one would be unsafe.

A reverted flag stays off on that device, through power cycles and firmware updates, until an operator retries it. The device reports what happened at its next contact, so you can see which devices reverted and why.

In firmware this is a read and a verdict. Where the new behaviour would run, you ask whether the flag is on. When it has run and worked, you confirm it. When it fails, you say so. Anything the device can't tell, it treats as off.

## What it doesn't solve

Revert on the device is a net with a known shape.

- It covers a flag **on trial**. Once the firmware confirms a flag, a crash no longer reverts it, so confirm only after the behaviour has done the thing that could have gone wrong. A firmware update puts confirmed flags back on trial.
- Disabling a flag from the server waits for the device's next check-in. Nothing reaches a sleeping device sooner.
- A power cut on its own reverts nothing, since a device losing power is not evidence against the new code.
- A fault that doesn't crash, isn't noticed by your firmware and leaves the server link working stays on until you disable the flag.

## Try it

The [quickstart](../../docs/quickstart.md) turns a flag on and shows a simulated device change what it does, with no hardware. IoF is open source and you run it yourself.
