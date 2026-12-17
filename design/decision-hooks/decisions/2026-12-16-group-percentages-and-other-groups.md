# Decision hooks: a group's setting is judged against its devices' other groups

| | |
|---|---|
| Status | Superseded by [an import is judged by what it leaves](2026-12-17-an-import-is-judged-by-what-it-leaves.md) |
| Date | 2026-12-16 |
| Author | Noah Grant |
| Design | [decision hooks design](../../decision-hooks.md#what-is-asked-about) |
| Requirements | IOF-57, IOF-221, IOF-224 |

## Decision

Two changes to a group's setting are asked about that were not:

- **A group's `off` replaced by a percentage, `0%` included.** The other groups that hold one of its devices count toward its share: the highest of their settings, if above the percentage.
- **A first setting for a group.** What its devices get without it is the all-devices setting only when every other group that holds one of them sets the flag `on`. Otherwise it is none, so any share above 0 is asked about.

The import judges a group's setting the same way, and the route and the import share one function for it.

A setting is judged against its group's members as they are stored. A change of members in the same import is not asked about, as no change of members is (IOF-221). So a file that adds a device to a group and sets the group `on` can turn the device on unasked, as setting the group `on` and then adding the device does.

## Context

A group's percentage now leaves a device it does not take in to the device's other groups ([requirements decision](../../../requirements/iof/decisions/2026-12-16-group-percentages-leave-devices-to-other-groups.md)). So `0%` on a group is no longer `off`. Replacing an `off` with `0%` lets another group's `on` reach the device. A device that another group's percentage leaves out is off, though all devices are `on`. A first `on` for a group of its own turns it on. Both can turn a device on, and IOF-221 asks about every change that can.

## Alternatives

**Work out each device's result before and after.** Exact, so a change that turns no device on is never asked about. It costs a read of every member's groups on each change, and the import would need the same for each group it sets. Judging by the shares of the other groups asks about a little more, which IOF-224 allows: only a change that can only move devices toward off must never be asked about.
