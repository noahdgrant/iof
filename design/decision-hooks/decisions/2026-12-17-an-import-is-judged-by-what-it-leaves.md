# Decision hooks: a group's setting is judged against its devices' other groups, and an import by what it leaves

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-17 |
| Author | Noah Grant |
| Design | [decision hooks design](../../decision-hooks.md#what-is-asked-about), [import design](../../import.md#an-import) |
| Requirements | IOF-57, IOF-221, IOF-224, IOF-277 |

This supersedes [the decision of 2026-12-16](2026-12-16-group-percentages-and-other-groups.md). It decides what that one did, but for an import's changes of members, which are now asked about where they turn a flag on.

## Decision

Two changes to a group's setting are asked about that were not:

- **A group's `off` replaced by a percentage, `0%` included.** The other groups that hold one of its devices count toward its share: the highest of their settings, if above the percentage.
- **A first setting for a group.** What its devices get without it is the all-devices setting only when every other group that holds one of them sets the flag `on`. Otherwise it is none, so any share above 0 is asked about.

The import judges each of its changes to a setting the same way, and the route and the import share one function for it.

An import is one change (IOF-277), so it is also judged by what it leaves. Where the project has a decision hook and the file changes who a group holds, by its members, its conditions or the field values that meet them, the server works out each device's answer for each flag with the project as it is and as the file leaves it, as [the counts](../../import.md#the-counts) do. A setting that turns a flag on for a device that had it off, where it is not already asked about, is asked about as a `flag.setting_set` with `regrouped: true`:

- **A setting the file changes** is asked about at its line, with what it sets.
- **A setting the file leaves** is asked about as it stands, at the line that changes who its group holds, or else that device's values, or else the first such line.

A device's answer here is its flag set as if it declared the flag: a firmware that comes to declare it later gets what the file left.

Only a device whose groups or values the file changes can be turned on by that, or one that a field that must be known held off, where the file's conditions no longer ask for that field. So the server reads only the devices the file lists in a group, as the group is and as the file leaves it, and those it gives values, by their IDs. A file that changes a group's conditions, which any device can come to meet, reads the whole fleet. A project with no hook, and a file that changes no group's devices, reads no device for this.

A file that turns no device on asks nothing more (IOF-224). A change of members made alone, through the API, is still never asked about (IOF-221): group membership is access, and only an import, which is one change with its settings, is judged as a whole.

The file is compared again in the transaction that writes it, and the fleet with it. A setting that turns a flag on there and was not asked about refuses the import with 409: a check-in can bring a device into a group's new condition while the hooks decide, and no log entry tells of it.

## Context

A group's percentage leaves a device it does not take in to the device's other groups ([requirements decision](../../../requirements/iof/decisions/2026-12-16-group-percentages-leave-devices-to-other-groups.md)). So `0%` on a group is no longer `off`. Replacing an `off` with `0%` lets another group's `on` reach the device. A device that another group's percentage leaves out is off, though all devices are `on`. A first `on` for a group of its own turns it on. Both can turn a device on, and IOF-221 asks about every change that can.

The decision of 2026-12-16 judged an import's settings against the members as stored, and asked nothing of its changes of members. So a file that added a device to a group set `on`, or gave a device a value that put it in one, turned the device on unasked, though IOF-277 sends an import's changes that can turn a flag on to the hooks.

## Measurement

Measured with a one-off test of the server's routes built for release, its fleet written straight into the database.

- **Machine:** 16 threads, shared with other builds at a load average between 8 and 30, so compare only large differences.
- **Database:** SQLite on disk, and PostgreSQL 17 in a container on the same machine with `fsync` on.
- **Fleet:** 100,000 devices that each declare all 50 flags. Ten groups, each by a value of a field every device has, and one group that lists 100 devices. Each flag at 10% for all devices, `on` for one of the ten groups and `off` for the list. One hook, which allows at once.
- **Files:** one that gives 20,000 devices another value of the field, which turns all 50 flags on for some of them; one that replaces the list's 100 devices with 100 others; one that rewrites a group's condition.

Each import, with no hook and with one, and with one the two reads of the devices: before the hooks are asked, and in the transaction that writes.

| | SQLite | PostgreSQL |
|---|---|---|
| Values of 20,000 devices, no hook | 1.2 to 1.7 s | 1.1 to 1.4 s |
| With a hook | 4.7 to 7.4 s | 5.5 to 6.6 s |
| Its reads, before and in the write | 2.0 to 3.1 s, 1.5 to 2.8 s | 2.3 to 2.8 s, 2.1 to 3.2 s |
| The list's devices, no hook | 0.9 to 1.0 s | 0.3 s |
| With a hook | 1.3 to 1.6 s | 0.4 to 0.7 s |
| Its reads, before and in the write | 0.3 to 0.5 s, under 0.1 s | 0.1 to 0.2 s, under 0.1 s |
| A group's condition, no hook | 0.9 to 1.0 s | 0.3 s |
| With a hook | 4.3 to 5.2 s | 2.8 to 3.2 s |
| Its reads, before and in the write | 2.1 to 2.3 s, 1.4 to 1.9 s | 1.3 to 1.5 s, 1.1 to 1.6 s |

With no hook the import reads no device for this, and takes as long as it did. Reading every device for every file, with each device's work done whatever the file did to it, took 15 to 18 s with a hook on SQLite. On PostgreSQL, a list of devices given as a subquery and not an array made it work out every group's members for each part: 75 s for the 20,000 values.

## Alternatives

**Work out each device's result before and after for every change, outside an import too.** Exact, so a change that turns no device on is never asked about. It costs a read of every member's groups on each change. Judging by the shares of the other groups asks about a little more, which IOF-224 allows: only a change that can only move devices toward off must never be asked about.

**Ask about an import's changes of members themselves.** A hook would be asked about group membership, which IOF-221 keeps from it, and about changes that turn nothing on, which IOF-224 forbids.

**Judge an import only by its devices' answers, and not its settings by their shares.** A setting for a group no device is in yet would turn on unasked the devices that later join it.

**Read every device, whatever the file changes.** Simpler, and as exact. It lost on time: see the measurement.

**Read again, in the write, only the devices that checked in or were given a value since the first read began.** The read that holds the database would shrink to those few. It lost because nothing gives that moment in the database's own time. A check-in is stamped with the clock of the server copy that serves it, and so is a value a connector, a plugin or the field routes give, and there can be several copies, each with its own clock, which can also step back. A bound would need a margin for that, a value that depends on the install, where one too small turns a flag on that no hook was asked about. Stamping those writes with the database's clock would change every check-in's writes, the path that must stay fast, and add an index, to shorten a read that only an import with a hook that changes a group's conditions makes.

**Compare the fleet only when the change log moved while the hooks decided.** The write would hold the database for less time, but a check-in, which makes no entry, could turn on a flag no hook was asked about.
