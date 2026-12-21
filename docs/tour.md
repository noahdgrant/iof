# A tour of IoF

<!-- group: Learn IoF -->

Walk the pages of the web UI and learn what a flag, a flag set, a check-in, a report and a revert are.

The tour holds on any IoF server, a real one or the [demo](demo.md), and needs no particular flags or devices. Sign in first. The rail on the left holds every page, under five headings: Release, Fleet, Govern, Help and Install. It shows you only the pages your level lets you use, so some below may be missing for you.

## 1. Flags

Open **Flags**, under Release. A flag is an on/off switch for one new behaviour in firmware. The firmware developer declares it in the firmware, and the operator creates it in IoF and chooses which devices get it. A flag carries no other value.

Each flag has a row of two lines: its name and description, a switch for on, who it is on for, the state of its devices as one bar, its owner and its last change. A tag beside who it is on for says when it is closed, disabled, frozen, rolling out or rolled out. Search, filter and sort the list from above it.

What a device gets is its flag set: the flag states IoF issues to that one device, signed so that the device accepts only your changes. A device gets its flag set at a check-in, when it makes contact with its device server. A connector at the device server passes the flag set on, and carries back the device's report: what the device sends IoF about its firmware and its flags. [Connect your devices](connect.md) says where the connector sits.

## 2. The page of a flag

Choose a flag's name to open its page.

- **How far it reaches.** The bar under its name runs from no device, through some groups or devices and a percentage of all devices, to every device, then closed as kept or dropped. The marker sits where the flag's settings reach, with how many devices they turn it on for. Beside it is the next step you may take, such as a group first, then a share of all devices, then every device, then closing it. When you may take none, the bar says who can.
- **Its state across its devices.** One bar and a count each for confirmed, on trial, not yet reported and reverted. A flag a device has just turned on is on trial: on, and not yet confirmed by the firmware. The firmware confirms it once the new behaviour works. A device reverts a flag on trial by itself, turning it off without your help, when it resets, fails its check or loses contact, so a bad flag does not strand a device you can't reach. The page says why devices reverted it and what they have in common, and you can retry it on one device or on every device that reverted it.
- **The rules that decide it.** Below are the rules that decide what each device gets, in the order IoF applies them: standing exclusions, closed as dropped, disabled, unsupported devices, reverted, closed as kept, frozen, single devices, groups, all devices, and otherwise off. Each rule holds its own controls, so you change a rule where you read it. When IoF cannot tell what a device should run, the device runs with the flag off.

The page also holds the flag's limits, the firmware and hardware it may run on, and its owners, flag fields and changes. Disabling a flag turns it off on every device whatever its settings say. Freezing it keeps it on only for the devices that have it. Closing it records the outcome, kept or dropped.

Every change asks you to confirm it first, and says how many devices it turns on and off at their next check-in.

## 3. Devices

Open **Devices**, under Fleet. Each device that has checked in is a row: its health, firmware, hardware and last check-in. Its health is Healthy, Reverted when it has reverted a flag, or Refused when it refused its latest flag set. Search and filter the list.

A device tells IoF little: its ID, its firmware version and its hardware revision. What else you know about it, such as a customer's tier, comes from device fields.

## 4. The page of a device

Choose a device to open its page. Besides what the list shows, it gives the device's first check-in, the flag set it holds and any it refused and why, its fields, the flags it declares that IoF lacks, and how each flag resolves for it and which rule decides it. Ask for a full report here when you want the device to send everything again at its next check-in.

## 5. Groups

Open **Groups**, under Fleet. A group is a set of devices you set a flag for together, such as your testers. Each group shows how many devices it holds and either its devices or the match that chooses them. Open a group to add or remove devices, set its match or export its IDs. A device can be in a group before it has ever checked in.

## 6. History

Open **History**, under Govern. It lists every change, newest first, in words, with who made it, and the detail on request. Search it, and filter it by flag, person and action. A flag's page leads to that flag's part of it.

## Next

- To build the agent into your firmware and declare flags: [What every firmware does](firmware.md).
- To join IoF to the device server your devices already use: [Connect your devices](connect.md).
- To run an IoF server of your own: [Install IoF](install.md).
- To operate flags day to day, from a first group to every device: [Flags](flags.md).
- To run IoF on your own machine with no hardware: [Try the web UI](demo.md), then the [quickstart](quickstart.md).
