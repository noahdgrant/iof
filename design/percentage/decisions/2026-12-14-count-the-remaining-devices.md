# Percentage: the count for all devices is of the devices the percentage decides for

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-14 |
| Author | Noah Grant |
| Design | [percentage design](../../percentage.md) |
| Requirements | IOF-57, IOF-320 |

## Decision

`rollouts.all_devices` counts, in `devices`, the devices that have checked in and that no setting of the flag for a group or a device decides for, and in `in` how many of them the percentage takes in. The preview of a percentage answers the same as `picked`. A group's count stays of its members.

Which devices a percentage takes in does not change: each device's place is the same hash of the flag's name and its ID, and a percentage takes in the places below it.

## Context

The count was of every device that has checked in, and so took in devices whose group or own setting decides first. With 80 devices, 20 of them in groups, 10% said 7 of 80 picked, where the setting for all devices decides for 60 and turns on 4.

## Alternatives

**Count all devices and say which decide first.** Two counts for one row, and the one that matters is the second.
