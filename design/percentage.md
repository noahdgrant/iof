# Percentage rollout: a flag on for a share of a target

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all which devices a percentage takes in |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | [`resolve.rs`](../server/iof-server/src/resolve.rs), [`0007_percentages.sql`](../server/iof-server/migrations/0007_percentages.sql), [`api.rs`](../server/iof-server/src/api.rs) |
| Related | [Server design](server.md); [projects design](projects.md); [roles design](roles.md); [web UI design](ui.md); [protocol design](protocol.md) |

Approved by Noah Grant's decisions of 2026-12-08.

## Summary

The setting of a flag for all devices or for a group can be a percentage, beside on and off. A hash of the device's ID and the flag's name gives each device a place from 0 to 99 for that flag, and a percentage takes in the devices whose place is below it. The server works this out as it builds each device's flag set, so a device sees only on or off, and the protocol and the agent do not change.

## Problem

An operator can turn a flag on for all devices, a group or one device. Trying a behaviour on a few devices first means choosing them by hand and keeping a group of them.

## Requirements

### Goals

- IOF-57: a percentage for all devices or a group. For all devices it comes to on or off for each device. A group's turns the flag on for the members it takes in, and leaves the rest to the device's other groups.
- IOF-180, IOF-181, IOF-182: a stable slice per flag; raising keeps members; lowering turns the flag off on those that drop out.
- IOF-183: no change to the protocol or the agent.
- IOF-184, IOF-185: the permissions and limits of any setting, and the change log.
- IOF-43, IOF-44, IOF-59, IOF-230: through the API, `iof` and the web UI, with how many devices are in.

### Non-goals

- **Schedules** that raise a percentage over time: a plugin (IOF-209).
- **Halting a rollout from health data** (IOF-58).
- **A percentage for one device:** one device is in or out.
- **Shares finer than one percent.**

## Design

### The value

A percentage is written `25%`: a whole number from 0 to 100 and a percent sign, with no sign, space or leading zero. It replaces a target's on or off, and they replace it. `0%` takes in no device, which is not the same as unset: an unset target leaves a lower level to decide, and a group at `0%` keeps the flag off for its members that no other group turns on.

### Which devices are in

For one flag and one device:

```
bytes  = length of the flag name as 4 bytes, big-endian ‖ flag name ‖ device ID    (both UTF-8)
place  = (first 8 bytes of SHA-256(bytes), read as a big-endian number) mod 100
in     = place < percentage
```

The device `d1` has place 29 for the flag `new_ui`, so `30%` takes it in and `29%` does not.

- The place depends on the ID and the name alone, so it is the same after a restart, a restore or an upgrade (IOF-180).
- Each flag has its own places, so one device is not first for every flag (IOF-180).
- A higher percentage takes in every device a lower one does (IOF-181), and a lower one drops those at or above it (IOF-182).
- The length keeps the flag `ab` on the device `c` apart from the flag `a` on the device `bc`.

**This function never changes.** A change would move devices in and out of every rollout under way.

A share is of the hash, not a count: `10%` of 20 devices can take in none or five. The share comes close to the percentage as the target grows.

### Resolution

A percentage is worked out for the device before the steps of "Resolving a device's flags" in the [server design](server.md) run, so whether the flag is disabled, limits, reverts and the order of levels treat it as any setting (IOF-9, IOF-10). For all devices it comes to on or off. For a group it comes to on for a member it takes in, and to **not taken in** for the others ([decision](../requirements/iof/decisions/2026-12-16-group-percentages-leave-devices-to-other-groups.md)). Among a device's groups:

- Any group that sets the flag off turns it off (IOF-11). A group's off is an operator's choice, and IoF has no order of groups to choose between two choices.
- Otherwise any group that sets it on, or whose percentage takes the device in, turns it on. Not being taken in is nobody's choice, so it never outweighs another group's on.
- Otherwise, when any group sets a percentage, the device is off. The group still decides for its members instead of all devices' setting, so a group at `10%` under all devices at `50%` has `10%` of its members on.

So rings work as operators expect. With `employees` on and `beta` at `50%`, every employee device in `beta` has the flag on, and of the other members of `beta`, the half the percentage takes in. Because a device has one place per flag, a device in several groups that set a percentage and none that sets on or off is on below the highest of them.

A set built from a percentage is byte for byte one built from on or off (IOF-183). When a percentage changes, a device whose result is unchanged gets no new set (IOF-19). A device that drops out gets a set without the flag at its next check-in and turns it off (IOF-182). One that comes back in puts it on trial again.

Enabling a flag clears a percentage as it clears any setting, unless `restore_on_enable` is set.

### Access and the change log

Setting a percentage is setting the flag for that target: the route, the permission (`flags.set`, or `flags.set-all` for all devices) and the limits to groups and owned flags are those of on and off (IOF-184). The log entry is `set_setting` with the percentage as its value, so setting, raising, lowering and removing one each leave an entry with who and when (IOF-185).

### Operator API

| Route | Change |
|---|---|
| `PUT /v1/flags/{name}/settings/all`, `.../groups/{group}` | `value` also takes a percentage. Any other text gets 400 |
| `PUT /v1/flags/{name}/settings/devices/{device}` | A percentage gets 400 |
| `GET /v1/flags`, `GET /v1/flags/{name}` | A target's setting may be a percentage. A flag with one gains `rollouts`, in the list only with `counts=true`, since counting reads the whole fleet: `{"all_devices": {"in", "devices"} or null, "groups": {name: {"in", "devices"}}}` |

`devices` counts the devices the percentage decides for: for all devices, those that have checked in and that no setting of the flag for a group or a device decides for, a [field that must be known](fields.md#a-field-that-must-be-known) included, and for a group, its members, whether or not they have ([decision](percentage/decisions/2026-12-14-count-the-remaining-devices.md)). `in` counts those the percentage takes in, even where a limit, a revert or the flag being disabled decides otherwise; the device routes show what each one runs. A count says how many devices there are, so it needs `devices.read`, and a caller limited to groups counts only the devices it reaches.

A percentage is a string, as on and off are, so a client built before it reads the flag list unchanged.

### In `iof-client`, `iof` and the web UI

`iof-client` has `Setting::Percentage`, and `rollouts` on a listed flag. `iof flag set <name> 25%` takes `--group` as it does for on, and `iof flag show` and `iof flag list --counts` show `rollouts`.

A flag's page sets each of its rules to a percentage, and shows one with how many devices it picks. A percentage is a share of each device's place and not an exact share of the devices: 10% of 80 devices may take in 7. So wherever one is chosen or shown, the page gives the number it picks of the devices IoF knows now, and only the share of devices that check in later, in the same words each time: "Picks 4 of the 60 remaining devices IoF knows now. About 10% of devices that check in later get it." The confirmation also says how many devices the new number turns on and off, so an operator sees what a raise or a lower does before making it.

### Storage

The percentage is the `value` of the target's row in `settings`. Migration `0007` makes the table again with a check that admits a percentage for all devices and groups only. Which devices are in is stored nowhere.

## Alternatives considered

- **Do nothing: groups chosen by hand.** No code. An operator then picks and maintains the devices for each flag and each step.
- **Store which devices are in:** an exact count, chosen at random. It needs a row per device and flag, and a rule for devices that first check in later.
- **The same slice for every flag**, hashing the ID alone. Simpler to predict, and the same devices would try every new behaviour first (IOF-180).
- **Decide on the device:** a device would apply a rollout with no new set. It changes the protocol and the agent, and devices in the field would not understand it (IOF-183).
- **A separate `percentage` field** beside `value`. Two fields that must agree, and every reader of a setting would have to check both.
- **Tenths of a percent:** finer steps for large fleets. Whole numbers are what the requirement asks; a finer share could be added later without moving anyone, as `(first 8 bytes) mod 100` stays the whole part.

## Failure modes and risks

| Failure | Effect | Handling |
|---|---|---|
| A small target | The devices in are far from the percentage, or none | The count is shown before and after the change |
| A percentage replaces `on` | Devices at or above it turn the flag off, unless another of their groups turns it on | The confirmation says how many are in |
| An operator sets a group to `0%` to keep it off | Its members that another group turns on keep the flag on | Set the group to off, which wins over every other group |
| A newer `iof` against an older server | The server refuses the value with 400 | Upgrade the server first |
| Back out of the upgrade | An older server has no migration `0007` | Restore the backup taken before it, which loses later actions |

## Security

No new route. The one new input is the percentage's text, checked by the API and again by the database. The counts add nothing a caller with `devices.read` could not work out from the device list.

## Validation

- Resolution tests with buckets worked out apart from the code, every percentage from 0 to 100 over 500 devices, and two flags (IOF-180, IOF-181).
- Resolution tests of a device in a group at on, at off and at a percentage, with another group at a percentage that does and does not take it in, under all devices unset, on and at a percentage (IOF-57).
- API, `iof` and web UI tests of setting, raising, lowering, counts and each refusal (IOF-57, IOF-184, IOF-185).
- Check-in tests that a set from a percentage is the set from on or off, also after a restart, and an end-to-end test on the Linux sample that lowers one past the device (IOF-180, IOF-182, IOF-183). The protocol's vectors are unchanged.

## Open questions

None.

## References

- [IoF requirements](../requirements/iof.md)
- [Server design](server.md)
