# Freezing a flag

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all which devices keep a frozen flag and what enabling a frozen flag does |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md#freezing-a-flag): IOF-269 to IOF-274, and IOF-295 for these |
| Code | [`freezes.rs`](../server/iof-server/src/freezes.rs), [`api/freeze.rs`](../server/iof-server/src/api/freeze.rs), [`0025_freeze_flags.sql`](../server/iof-server/migrations/0025_freeze_flags.sql) |
| Related | [Server design](server.md); [lifecycle design](lifecycle.md); [rollout schedules design](rollout-schedules.md); [decision hooks design](decision-hooks.md); [web UI design](ui.md) |

Its decision is in the [freezing record](freezing/decisions/2026-12-14-keep-the-devices-whose-set-has-it.md).

## Summary

Freezing a flag keeps it on for the devices that have it and gives it to no other, whatever its settings say, until it is unfrozen or disabled. The devices are those whose latest flag set from the server has the flag on. They are stored when the flag is frozen, so nothing done to a setting, a group or a percentage afterwards adds one or takes one away.

## Problem

An operator who sees a possible problem partway through a rollout has two choices. Disabling the flag takes it from every device, the ones that run it well included. Pausing the rollout leaves the percentage where it is, so a device that newly falls within it or joins a group still gets the flag.

## Design

### Which devices keep it

A device keeps the flag when the last flag set the server made for it lists the flag on and the firmware it last reported is within the limits that set gives the flag.

| Device | Kept |
|---|---|
| Was sent the flag and has not reported it yet, or refused that set | Yes: the set may still reach it |
| The settings turn it on, but it has not checked in since | No: no set with the flag on was made for it |
| The settings turn it off, but it has not checked in since | Yes: its last set has the flag on. The confirmation and the dry run say how many devices the settings would turn off |
| Reverted the flag and checked in since | No: its last set leaves the flag out |
| Has checked in and has no set, or one the server cannot read | No: off is the safe state |

Reports decide nothing here. A report says what a device ran at some earlier time, and a flag on its way to a device would be missed.

### What a device gets

A freeze is a step in [resolving a device's flags](server.md#resolving-a-devices-flags), after the flag being closed or disabled, its limits and the device's reverts, and before every setting. A device the freeze keeps has the flag on and any other has it off, both at the level `frozen`. So a kept device that reverts the flag, or whose firmware or hardware leaves the limits, has it off. It is still kept, and has the flag again after a retry or once it is back within the limits. A device that reverted the flag before the freeze is not kept, so retrying it does nothing until the flag is unfrozen.

A device that is removed is removed from the freeze. If it comes back it is a new device and gets the flag off.

### With the other changes

| Change to a frozen flag | What happens |
|---|---|
| A setting, a group's devices, a field or a percentage | Accepted, and decides nothing until the flag is unfrozen |
| Limits, a retry | Take effect at once, on the devices it is kept on |
| Disable | Off on every device. The freeze stays |
| Enable | Clears the settings and ends the freeze, so the flag stays off until an operator chooses who gets it. With `restore_on_enable` both stay |
| Close, as kept or dropped | Ends the freeze |
| Unfreeze | Each device gets what the settings say |
| Freeze again | Nothing: the devices stay those of the first freeze |
| Delete | Deletes the freeze |

A flag that is closed or disabled takes no freeze and answers 409. Unfreezing a flag that is not frozen answers 409. Reopening a flag does not bring a freeze back.

Enabling a disabled flag clears what decided who got it, so that a flag is never turned on by lifting a stop. A freeze that stayed would turn it on again for every device it was kept on.

### Routes and permissions

`PUT /v1/flags/{name}/freeze` freezes a flag and answers `{"devices": N}`, how many it is kept on. `DELETE` of the same unfreezes it. Freezing needs `flags.disable` and unfreezing `flags.set-all`. Neither is for a caller limited to groups, and one limited to its own flags must own the flag (IOF-274).

`POST /v1/flags/{name}/preview` takes `{"change": "freeze"}` and `{"change": "unfreeze"}`. It answers `keeps`, the number of devices the freeze keeps or would keep, and `effect`, how many devices turn on and off by it. For a freeze, those that turn on are the kept ones the settings would turn off, and those that turn off are the ones the settings turn on and no set has reached.

A flag's `frozen` says who froze it and when, or is `null`. The flag list is filtered by `frozen`, and the device list by `keeps=<flag>`, the devices a freeze keeps the flag on.

The change log has `freeze_flag` with the number of devices, and `unfreeze_flag`. An enabling or a closing that ends a freeze says so with `unfrozen` in its own entry. Webhooks and plugins are told `flag.frozen` and `flag.unfrozen`.

A freeze gives no device the flag, so it is never put to a [decision hook](decision-hooks.md) and takes effect while one does not answer. Unfreezing is put to them, and a denial leaves the flag frozen (IOF-273).

### Freezing a large fleet

A device's last set is stored as it was signed, so finding who has a flag on means reading every device's set. That is done without holding the database:

1. One transaction checks the caller and begins the freeze with a number, the next flag set number. Nothing sees the freeze yet.
2. The fleet is read a part at a time [beside check-ins](server.md#reads-beside-check-ins), and the kept devices of each part are written in a short transaction of their own.
3. A last transaction checks the caller and the flag again, judges again the devices whose sets were stored meanwhile, and those that reported another firmware version meanwhile, which a full report notes while a freeze is being written, puts the freeze in effect and logs it.

A check-in decides a set in one transaction and stores it in another, with the signing between them. A set decided before a freeze began or took effect, and not yet stored, could carry the flag to a device the freeze left out. So the server remembers the last number given out at those two moments, refuses to store a set that is numbered up to it, and decides that check-in's set again. The device gets the new set in the same answer.

A freeze that is refused in the last step, as when the flag was disabled meanwhile, is given up at once and its rows are cleared. A request that is cut off before the last step leaves the flag as it was. What it wrote counts for nothing, and is cleared once it is a day old and another flag is frozen or unfrozen. The rows of a freeze that has ended are cleared a part at a time too, after the request is answered.

A check-in reads the frozen flags of its project and the device's own rows among the kept devices, by an index, so its cost does not grow with the fleet.

An [import](import.md) that freezes a flag does so in the one transaction that makes the whole file, and check-ins wait for it as they do for the rest of the file.

### Measured

A release build with 20,000 devices that each declare 20 flags, all on, while one connection checks devices in without a pause. PostgreSQL ran on the same machine, not waiting for its disk. The machine was busy with other work, so small differences between rows mean nothing.

| | SQLite | PostgreSQL |
|---|---|---|
| The freeze | 0.45 s | 0.77 s |
| The preview, with its counts | 0.51 s | 0.23 s |
| Slowest check-in during the freeze | 53 ms | 91 ms |
| Median check-in before it | 8.0 ms | 1.7 ms |
| Median check-in with one flag frozen | 12.7 ms | 1.8 ms |
| Median check-in with ten flags frozen | 10.8 ms | 2.0 ms |

With 100,000 devices on SQLite the freeze took 1.9 s, the slowest check-in during it 42 ms, and the median check-in was 7.9 ms before it and with ten flags frozen.

On PostgreSQL two things depend on what the planner knows of the kept devices. A freeze has PostgreSQL sample their table before it takes effect, since the plan of a check-in's reads made when no device was frozen reads the whole table. And the rows of an ended freeze are cleared by a range of their key and not by a join, which without a sample took over 30 s for one part of a large freeze, so that a check-in waiting for its turn was answered with an error.

### `iof`, the web UI and MCP

`iof flag freeze <name>` prints how many devices keep the flag, and `--dry-run` says so without freezing. `iof flag unfreeze <name>` prints how many devices turn on and off and needs `--yes`. `iof flag list --frozen` and `iof device list --keeps <flag>` read what is frozen and on which devices.

The web UI freezes and unfreezes from the flag list and from the flag's page, each after a confirmation with the same numbers. The MCP tools `freezeFlag` and `unfreezeFlag` come from the OpenAPI document. An [import file](import.md) freezes a flag with `"frozen": true`, and an export writes it.

The [rollout schedules plugin](rollout-schedules.md) pauses a frozen flag's schedule and refuses to start or resume one. Unfreezing resumes nothing.

## Rollout and back-out

The migration adds tables and freezes nothing. An older server cannot open a database that has been migrated. To back out of a freeze, unfreeze the flag.

## Alternatives considered

The [decision](freezing/decisions/2026-12-14-keep-the-devices-whose-set-has-it.md) has the other ways to choose and store the devices.

## Open questions

- **A set that never left the server.** A device whose set was made and could not be delivered counts as having it, so a kept device may turn the flag on for the first time after the freeze. Its set was made before the freeze, and the server can't tell whether the device has it.
