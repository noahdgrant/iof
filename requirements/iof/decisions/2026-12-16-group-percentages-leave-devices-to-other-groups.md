# Requirements: a group's percentage leaves a device it does not take in to its other groups

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-16 |
| Author | Noah Grant |
| Design | [percentage design](../../../design/percentage.md#resolution), [server design](../../../design/server.md#resolving-a-devices-flags) |
| Requirements | IOF-57, IOF-10, IOF-11, IOF-343 |

## Decision

A group's percentage turns a flag on for the members it takes in. For a member it does not take in, it sets nothing beside the device's other groups:

| A device's groups set | The device gets |
|---|---|
| Any off | Off (IOF-11) |
| Otherwise any on, or a percentage that takes it in | On |
| Otherwise a percentage that does not take it in | Off |
| Nothing | All devices' setting (IOF-10) |

So a group's off still wins over every other group, a group still decides for its members before all devices, and only not being taken in changes: it no longer outweighs another group's on. A percentage for all devices comes to on or off, as before.

IOF-57 keeps its ID and changes its words. IOF-11 is unchanged: two groups that set a flag on and off still give off. Step 6a for a field that must be known (IOF-343) is unchanged too: a group at a percentage under 100% can still keep a device off, so a device with no value for its field is still kept off.

## Context

A percentage came to on or off for each member of its group, and any off wins. So with `employees` at on and `beta` at `50%`, the half of `beta` the percentage did not take in was off, employees among them. Rings are built this way: an inner ring wholly on and an outer ring part of the way, with devices in both. The outer ring held back the inner one, though no operator chose off for those devices.

## Not taken in is no choice

A group set to off is an operator's choice, such as keeping a behaviour from devices it breaks. IoF has no order of groups, so it can't tell which of two choices matters more, and gives the safe one, off. A device a percentage does not take in carries no choice: the rollout has not reached it yet. So it should not outweigh a choice of on.

## The group still decides before all devices

A group at `10%` under all devices at `50%` keeps `10%` of its members on, as before. Its members are often those an operator is careful with, and the group's percentage is how they say so. A device a group's percentage does not take in falls through to all devices only if it had no group setting at all, which would make a group's percentage lower than all devices' do nothing.

## Alternatives

**Not taken in is unset, all the way down.** The device falls to all devices' setting as if its groups set nothing. Simple to say, and a group could then never hold its members below the fleet's share, and `0%` would mean the same as unset.

**An order of groups**, where the first group that sets the flag decides, as several flag services order their rules. Conflicts are settled by the operator, at the cost of a new concept, an order someone has to keep right, and a change of order that moves devices. IoF's groups have no order, and this feedback needs none.

**Keep it, and tell operators to set the inner ring on each device.** No change, and a device setting for every member of a ring is a list kept by hand, which groups exist to replace.
