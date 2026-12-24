# Devices

<!-- group: Operate a fleet -->

See what a device reports, and why it runs the flags it runs.

A device is one unit of your fleet that runs firmware with the IoF agent in it. IoF knows it from its check-ins, when it makes contact with its device server and the connector there passes its report on. A device tells IoF little: its ID, its firmware version, its hardware revision and the state of each flag its firmware declares. What else you know about it, such as a customer's tier or a site, stays in your own systems or comes in as [device fields](device-fields.md).

## What a device reports

Each report says, for every flag the firmware declares, the state the device runs it in:

- **Off**: the device runs without the behaviour.
- **On trial**: on, and not yet confirmed by the firmware.
- **Confirmed**: on, and the firmware has said the behaviour works.
- **Reverted**: the device turned it off by itself, from on trial, because it reset, failed its check or lost contact.

A device sends a full report on its first start, after a firmware update and when you ask for one; otherwise it reports only what changed. IoF answers with the device's flag set, the flag states it issues to that one device, signed so the device accepts only your changes.

## The device list

**Devices**, under Fleet, lists each device that has checked in: its ID and fields, its health, its firmware, its hardware and its last check-in, which may show a few seconds late. Its health is Healthy, Reverted when it has reverted a flag, with the flags it reverted, or Refused when it refused its latest flag set, with why. Type in **Search** to find a device by its ID, a version or a field's value, and filter by health, firmware, hardware, last check-in or group. **Firmware** and **Hardware** each take more than one value, for devices on any of them. **Add condition** filters by a field or by a range of firmware versions, with the conditions a [group](groups.md) can have, and a device must meet every one you add. Each shows as a chip that clears it, and the page's address holds them all, so you can share the list. A flag's page links here with a filter for the devices that reverted it, shown as a chip that clears it.

To find devices that have gone quiet, set **Last check-in** to **Silent for** and give a time, such as 7 days. **Seen within** lists the others. On the command line:

```sh
iof device list --silent-for 7d
iof device list --seen-within 1h --group beta
```

Choose a time longer than your devices' check-in interval. A device that has never checked in is not in the list, so it is not among the silent ones: a [group's page](groups.md) shows which of its devices have not checked in.

On the command line too, `--firmware` and `--hardware` can be given more than once, for devices on any of them, and `--where` takes a condition written as [a group's](groups.md) is. Given more than once, a device must meet them all:

```sh
iof device list --firmware 2.1.0 --firmware 2.1.1
iof device list --where 'firmware.version<2.1' --where 'site!=oslo'
```

A device with no value for a field meets no condition on it, `site!=oslo` included. For devices that meet any one of several conditions, make a group with `--any` and give `--group`.

**Delete** removes a device by its ID, which is also how you remove one that has never checked in.

## The page of a device

Choose a device to open its page. Beside what the list shows, it gives its first check-in, the flag set it holds, the signing keys it holds, its protocol version, and whether a full report is asked for. Where it refused its latest flag set, the page says why, such as that no key it holds matches the signature.

Its **Flags** table has a row for each of the project's flags its firmware declares:

- **Should be**: on or off, as the rules decide now, and the rule that decides it.
- **Last reported**: the state the device last reported, and why it reverted the flag, where it did.
- **Waiting**: what the device has yet to apply, such as a change it takes at its next check-in or at its next restart.

Under the table, the page names any flag its firmware declares that IoF does not know, and lists the project's flags its firmware does not have.

Its **Fields** table lists each field's value, who set it, the device, the connector, a plugin or an operator, and when. Press **Edit fields** to set the values operators set ([Device fields](device-fields.md#set-the-values-of-a-device)). Press **Request report** to have the device send a full report at its next check-in. **Delete** removes the device, with its settings, group membership and values.

## Why it runs what it runs

For one device and one flag, IoF takes the first rule that matches, in this order, and the device's page says which one decided:

1. Its firmware does not declare the flag: it is left out.
2. A [standing exclusion](groups.md#keep-every-flag-off-for-a-group) holds the device: off.
3. The flag is closed as dropped: off.
4. The flag is disabled: off.
5. The device is outside the flag's firmware or hardware limits: off.
6. The device reverted the flag and has no retry: off.
7. The flag is closed as kept: on.
8. The flag is frozen: on if the device had it, off if it did not.
9. The device's own setting.
10. A group whose conditions use a field that must be known, which the device has no value for, sets the flag off or to a percentage under 100%: off.
11. Its groups: off if any says off; otherwise on if any turns it on or takes it in by its percentage.
12. The setting for all devices.
13. Otherwise off.

So when a device runs a flag you did not expect, read its row: "The setting of a group it is in", "Its own setting", "The device reverted it" and the others each name the rule. The flag's page shows the same rules from the flag's side, under **Targeting rules**.

A change reaches a device at its next check-in, so a device the rules now turn off goes on running the flag until then, and a restart flag waits for the device's next restart.
