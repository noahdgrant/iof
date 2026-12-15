# Server: a device with no value for a field that must be known stays off

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-15 |
| Author | Noah Grant |
| Design | [server design](../../server.md), [fields design](../../fields.md#a-field-that-must-be-known) |
| Requirements | IOF-343 |

## Decision

A device field can be marked `must_be_known` when it is defined. Step 6a of resolution gives a device with no value for such a field off a flag that a group using the field sets off, or to a percentage under 100%. The device's own setting, a flag closed as kept and a frozen flag's stored set still decide before it. A flag it keeps off has the `level` `missing_field`, and the device names the fields it lacks as `missing_fields`.

## Context

A device with no value for a field is in no group that uses it, so a flag on for all devices and off for `tier=vip` was on for a VIP whose tier IoF did not yet have. Off is the safe state.

## Alternatives

- Treat every missing value as excluded: wrong for a field where no value means "none of these", such as a tag only testers carry. The mark lets the operator choose.
- Report the level as `group`: it would name a group the device may not be in, so `missing_field` is a new level.
- Allow changing the mark later: a change would silently move devices on or off, so it is set at definition only.
