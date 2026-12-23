# Flags

<!-- group: Operate a fleet -->

Turn a flag on for devices and groups, roll it out, and follow it through on trial, reverted, retry, freeze, disable and close.

A flag is an on/off switch for one new behaviour in firmware. The firmware developer declares it in the firmware and puts the behaviour behind it; you create it in IoF under the same name and choose which devices get it. A flag carries no other value, and when IoF cannot tell what a device should run, the device runs with it off.

Everything below is in the web UI, on the **Flags** page under Release and on each flag's page. It offers only what your role allows: an editor changes only the flags they own, and some changes, such as turning a flag on for every device, need more than others. Every change opens a confirmation first that says how many devices it turns on and how many it turns off at their next check-in.

## The flag list

**Flags** lists the project's active flags, two lines each: its name and description, a switch for on, who it is on for, the state of its devices as one bar, its owner and its last change. A tag says when a flag is disabled, frozen, rolling out or rolled out. Type in **Search** to keep only the flags whose name holds what you type, and use **Status** to see closed, frozen or disabled flags, or **All flags**, and **Owner** to see one team's.

Choose a flag's name to open its page. Its header holds **Close** (or **Reopen**), **Freeze** (or **Unfreeze**) and **Disable** (or **Enable**). Under the header, a bar shows how far the flag reaches, from no device through some groups or devices and a percentage of all devices to every device, then closed. Beside the bar is the next step you may take. When you may take none, such as a viewer or an editor on another team's flag, it says who can: the flag's owners and the project's admins.

## Make a flag

On **Flags**, press **Create**. Type the flag's **Name**, the one its firmware declares, and a **Description** of what it changes on the device. Give its [flag fields](flag-fields.md) their values where the project has any. Choose a **Template** where the project has [flag templates](flag-templates.md): the dialog shows what the template gives the flag, and where the project requires one you must choose it. Give its limits here, or leave them to the template (see [Limits](#limits-firmware-and-hardware)). Press **Create**.

A new flag with no template has no settings, so it is off for every device until you turn it on. A firmware's CI can create its new flags this way too: [Create a firmware's flags from its CI](ci.md).

## Turn it on for groups and devices

The flag's page lists the **Targeting rules** that decide what a device gets, in the order IoF applies them; the first rule that matches a device decides. Each rule holds its own controls.

- **A group.** Under **Device groups**, or from the bar's **Turn on for a group**, press **Add group**, choose the [group](groups.md) under **Group**, and choose what to **Serve**: on, off or a percentage. The dialog says how many devices it turns the flag on for. Press **Add group**. A device in several groups is off if any of them says off.
- **One device.** Under **Individual devices**, press **Add device** and type its ID. A device's own setting wins over its groups' and the setting for all devices.
- **All devices.** Under **All devices**, press **Turn on** or **Turn off**, or **Clear** to leave all devices with no setting.

A group's or a device's row has its own switch for on and off and **Clear**, and a group's has **Percentage** too. Each device that gets the flag puts it on trial at its next check-in.

## Roll it out by a percentage

Press **Turn on for a percentage** on the bar, or the share under **All devices**. Choose one of the common shares, from 0% to 100%, or type your own, and press **Set to** that share. A group's percentage is set the same way from its row.

The dialog says how many of the devices IoF knows now the share picks, and what share of the devices that check in later get it. Each device's place comes from its ID and the flag's name, so the same devices do not try every new flag first, and a device keeps its place as you raise the share: one that had the flag at 10% still has it at 25%. Lowering the share turns the flag off on the devices that drop out. Group and device settings still override the setting for all devices. A group's percentage turns the flag on for the members it takes in and leaves the rest to their other groups, so 0% for a group is not off.

To raise the share step by step without coming back to the page, use a schedule: see [Roll out by a schedule](#roll-out-by-a-schedule).

## On trial, confirmed and reverted

A device that gets a flag puts it **on trial**: on, and not yet confirmed by the firmware. The firmware **confirms** it once the new behaviour works. A device **reverts** a flag on trial by itself, turning it off without your help, when it resets, fails its check or loses contact for longer than its limit. A device that reverted a flag stays off until you retry it.

Below the bar, the flag's page shows its state across its devices: one bar and a count each for confirmed, on trial, not yet reported and reverted, and why devices reverted it. It also says how many devices the rules turn the flag on for and how many last reported it on, since a device goes on running the flag until its next check-in.

The flag is **Rolled out** once its settings turn it on for all devices, nothing turns it off, and every device that has it on has confirmed it. It is then ready to close.

## Retry a revert

The rule **Devices that reverted it stay off** says what those devices have in common: how many gave each reason, run each firmware version and are each hardware revision, the most first. Choose a version or revision to see those devices. The first few devices follow, each with its reason, firmware, hardware and last check-in, and a link to the Devices page has the rest.

Once the fix is in, press the device's retry, such as **Retry on tester-1**, or **Retry all** for every device that reverted it. The dialog says how many devices take the flag on trial again at their next check-in. Press **Retry**. Each device then tries the flag again, and confirms it once it works.

## Ship to testers, then roll it out

The everyday path for a new flag, all on its page:

1. **Create** the flag, from a template where one sets its limits.
2. **Turn on for a group** with your testers' group, serving on. Each tester's device puts the flag on trial at its next check-in.
3. Read the flag's state across its devices. Where a tester's device reverted it, fix the cause and **Retry on** that device.
4. **Turn on for a percentage**, raising the share in steps, or create a schedule that raises it for you.
5. Once the share is 100%, the bar says "On for every device". Its limits leave out each device they do not allow. When every device it can run on has confirmed it, the flag is Rolled out.
6. **Close** it as kept, and ship firmware without its check.

## Roll out by a schedule

Where the rollout schedules plugin is on in the project, the bar offers **Create a schedule**. A schedule is ordered steps, each a percentage and a wait. It moves to the next step once the step's wait is over and the share of the step's devices you give has confirmed the flag. It pauses when more devices than its revert limit have reverted it, and whenever anyone else changes the flag. The bar says which step it is at and offers **Pause the schedule** or **Resume the schedule**. Below the flag's settings, **Schedules** lists each of the flag's running and paused schedules, the one for all devices and one for each group, with its steps and why it waits. Each offers **Pause** or **Resume**, and **Edit schedule** and **Stop schedule** in its **⋯** menu, as each schedule on **Rollout schedules** does. **Create** there starts another, such as one for a group, from a schedule template or with steps of your own, and picks the flag's schedule template if it has one. All the project's schedules are on **Rollout schedules**, under Release.

**Edit schedule** changes a running or paused schedule from the step it is at: the later steps, the current step's wait, the share that must confirm and the revert limit, or in their place a schedule template's later steps, share and limit. The steps taken and the current step's share stay, so an edit changes nothing on devices at once, and a paused schedule stays paused. On a running schedule, the time the current step has waited counts toward its new wait, so a wait shortened below it moves on at the next look. A paused schedule's wait starts again when it resumes, as it always does. If the schedule moves on while the dialog is open, the dialog says so: reload it and edit from where the schedule is now.

A schedule can copy its steps from a schedule template, and a flag made from a template can name one: [Roll out a template's flags by a schedule template](flag-templates.md#roll-out-the-flags-of-a-template-by-a-schedule-template).

## Freeze a flag

Freeze a flag to stop it reaching more devices while the devices that have it keep it, such as when a support case names it. A frozen flag stays on for the devices that had it and goes to no other, whatever its settings say, until you unfreeze or disable it. A running schedule pauses.

1. Find the flag on **Flags**: type its name in **Search** and choose it.
2. Read the bar, which says who the flag is on for, such as "On for 1 group", so you know which devices keep it.
3. Press **Freeze**. The dialog says how many devices keep the flag, and that no other device gets it while it is frozen. Press **Freeze** in the dialog.

The flag shows Frozen beside its name, in the list as well, and the bar says who froze it and when. Its settings can still change while it is frozen, and do nothing until it is unfrozen. Press **Unfreeze** to give the flag again to the devices its settings name: the dialog says how many devices turn on and off. On the flag list, the snowflake beside a frozen flag unfreezes it.

## Disable and enable

Press **Disable** to turn the flag off on every device at once, whatever its settings say. It is the way to stop a behaviour that misbehaves. The bar says who disabled it and when. Press **Enable** to end it. Enabling is not turning it on: it deletes the flag's settings for all devices, groups and single devices, keeping its limits, so the flag stays off until you choose who gets it. It ends a freeze too. A server whose admin set `restore_on_enable` keeps the settings instead, and they decide again who gets the flag ([Install](install.md)).

## Limits: firmware and hardware

A flag's limits are the firmware versions and hardware revisions its code works on. A device outside them runs with the flag off, whatever the rules say, and its own firmware holds to them after an offline update too. With no limits the flag works on every firmware version and hardware revision. A device has to match one of the firmware versions or ranges, when there are any, and also one of the hardware revisions, when there are any.

Under **Supported devices**, press **Edit limits**. Add a row for each firmware version or range with **Add firmware**, and one for each hardware revision with **Add hardware revision**, then press **Save**. Limits given when a flag is made from a template can only narrow the template's.

To narrow the limits of many flags at once, choose them with the boxes on the flag list and press **Narrow limits**. It shows each flag's limits before and after and how many devices it turns off, and refuses where a flag would be left nowhere to run.

## Close a flag

Closing is how a flag is finished with. Press **Close** and choose the outcome:

- **Close as kept**: the behaviour stays in the firmware. The flag is on for every device that declares it, unless it is disabled, the device reverted it or is outside its limits.
- **Close as dropped**: the behaviour comes out of the firmware. The flag is off for every device.

Either way the firmware developer then removes the flag's check, and until every device has the new firmware IoF goes on giving the closed flag's answer. Before you confirm, the dialog says how many devices it turns on and off, what keeps devices off now, how many reverted it or have it on trial, and which firmware versions still declare it. Closing ends a freeze. A flag can't be closed as kept while a [standing exclusion](groups.md#keep-every-flag-off-for-a-group) holds a device that declares it; close it as dropped or leave it active.

A closed flag keeps its settings, unused, and **Reopen** returns it to them. Its name is never given to another flag. **Delete**, at the foot of the flag's page, is only for a flag made by mistake.

## Stale flags

**Stale flags**, under Release, lists the flags that have done their job and should leave the firmware. IoF has no criteria of its own: you give them, such as active for at least a number of days, on for at least a share of the devices that declare it, or not declared by any device on a firmware version or later. A flag that meets any of them is listed with its measurements. The page keeps the criteria you gave last in your browser.

## History

**History**, under Govern, lists every change, newest first, in words, with who made it, and the detail on request. Search it, and filter it by flag, person and action. A flag's page ends with its own history, and a link to its part of the full list.
