# Flag lifecycle: a move's preview counts what keeps each device off by the step that decides it

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-17 |
| Author | Noah Grant |
| Design | [flag lifecycle design](../../lifecycle.md#warnings-before-a-move) |
| Requirements | IOF-11, IOF-57, IOF-266, IOF-343 |

## Decision

The preview of a move counts, of the devices it turns on, what keeps each off now (`kept_off_now`), and of those it turns off, what keeps each off after it (`kept_off_after`). An import's counts have the same two lists.

**A device is counted by the first step of resolution that decides it off**, in the order the server resolves: the flag closed as dropped, then a flag the device cannot run, its freeze, the device's own setting, a missing field that must be known, its groups, the setting for all devices, and no setting at all. A device set off on its own and in a group set off counts as `device`, since its own setting decides.

**A device several groups keep off is counted under each of them.** Any group set off decides it off (IOF-11), so each such group is a reason, and an operator reading one group's count learns how many devices the move takes from that group's choice, whatever other groups the devices are in. The counts can then add up to more than the devices turned on, and the web UI says "including". A group whose percentage leaves the device out counts only where no group sets it off, since then the off decides without it (IOF-57).

**The list is sorted by devices, the most first**, and ties in the order of the steps above, then by group name, so the same fleet always reads the same.

## Alternatives

**Count a device under one group only, the first by name.** The counts would add up to the devices turned on. It lost because which group gets a device would depend on names, and a group's count would no longer say what the move does to that group's choice.

**Count each device under every setting that would keep it off,** its own setting and its groups and the setting for all devices. It lost because only one step decides, and an operator who changes a setting that does not decide changes nothing.

**Say only the devices' groups, not the other steps.** It lost because closing as kept undoes the setting for all devices, or turns on devices nothing set, as much as it undoes a group's off.

## Consequences

The counts are worked out only for devices the move turns on or off, so a preview costs no more where nothing changes. Clients that list a preview's counts get two more members.
