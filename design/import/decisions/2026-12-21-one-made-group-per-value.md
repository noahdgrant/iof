# Import: a field makes one group for each value

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-21 |
| Author | Noah Grant |
| Design | [import design](../../import.md#groups-a-field-makes) |
| Requirements | IOF-366, IOF-407 |

## Decision

An import refuses a new group made by a field for a value the field already made a group for, whether that group is the project's or comes earlier in the file. The refusal names the field, the value and the other group. A new group named `field=value` must also have that value in its condition, since a check-in takes the group of that name as the value's.

## Context

The import design took a new group with `made_by` whose one condition is that the field equals a value, and checked nothing else about it. Two such groups for one value were accepted. A check-in looks for the group a value makes by its name, `field=value`, then by its condition, so it finds one of them and never the other: the second group holds the same devices, can carry settings of its own and is never used as the field's group. Check-ins never make two, so such a pair can only come from a file.

## Alternatives

- **Take both, as before.** It keeps a file that holds a pair importable, but a project can only get such a file from an earlier import of the same mistake.
- **Make the second an ordinary group.** It would hold the same devices under conditions no one asked for, and the file says a field made it.
