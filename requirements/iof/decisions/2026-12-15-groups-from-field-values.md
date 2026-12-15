# Requirements: IoF makes and fills groups from the field values a connector gives

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-15 |
| Author | Noah Grant |
| Design | [fields design](../../../design/fields.md#groups-a-field-makes) |
| Requirements | IOF-363 to IOF-367 |

## Decision

A project's admin can mark a device field that a connector or a field source sets as one that makes groups, when it is defined or later, and take the mark off. A check-in that brings a value of it with no group makes the group `field=value`, defined by that one condition. IOF-363 to IOF-367 are new.

- A value that can't be a group's name makes no group, nor does one whose name a group IoF did not make already has. The server logs both. A value with a space at either end can't be a name, since a list of groups would not show it.
- The admin may give how many groups the field may make. With none there is no limit, and IoF sets no default. Past it, a new value makes no group and the server logs it; the groups made stay.
- A made group holds every device with its value, takes settings like any group, keeps them when it is empty, and counts toward the limit until removed. Its condition can't be changed. A removed one is made again at the next check-in with its value. It shows the field that made it.
- Taking the mark off leaves the field's groups as ordinary groups defined by fields.
- The change log records each group made, naming the field.
- Any group can be removed by an operator who may manage groups and is not limited to them, unless a flag's setting or a key's or person's limit names it. IoF had no way to remove a group before.

## Context

Once a connector gives a device's field values at its check-in, a group for each value of a field such as `site` would otherwise be made by hand as each new site's devices appear. Groups defined by fields already fill themselves as values change; what is new is making the groups themselves.

## Alternatives

**Make groups from every value of every field.** Nothing to choose, and a field of serial numbers makes a group for each device.

**Mark fields that devices report too.** A device could then make groups by what it reports.

**A default limit.** A wrong default would be unsafe for some fleet, and the consumer decides.

**Remove a group when it empties.** A device that comes back would lose its group's settings.

**Remove a group with its settings.** Removing a setting can turn a flag on, which goes to the decision hooks; refusing until the settings are unset keeps that one path.

## Consequences

A connector's key can make groups, up to a field's limit. A made group has no setting until an operator gives one, so it turns nothing on by itself.
