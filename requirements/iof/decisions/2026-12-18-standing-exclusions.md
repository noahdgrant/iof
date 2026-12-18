# Requirements: standing exclusions

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-18 |
| Author | Noah Grant |
| Requirements | IOF-9, IOF-265, IOF-400 |

## Decision

A project's admin can make any of its groups a **standing exclusion**, with a short note of why. Every flag of the project is off on each device a standing exclusion holds, those made later included, before its freeze, its closing as kept, the device's own setting, its groups' settings and percentages. Only removing the exclusion turns the flag on there. Nothing is applied flag by flag: an exclusion is a rule of the project, not a setting of each flag.

While a standing exclusion holds a device that declares a flag, closing that flag as kept is refused, naming the group and how many devices. Closing as dropped is allowed. A group that is a standing exclusion can't be removed.

An operator could otherwise undo an exclusion without removing it, by emptying its group. So a change by an operator that lets a device out of a standing exclusion's group needs the same permission as removing the exclusion, and is put to the decision hooks as a removal is. This covers the devices the group lists, its match, the values an operator sets on a device, and an import of any of them. Adding devices to the group only holds more off, and needs only what changing a group needs. A value a device reports, or the connector sets, is a fact about the device: it moves the device in or out of the group, and nothing refuses it.

Adding one moves devices only toward off, so no decision hook is asked (IOF-224). Removing one is put to the hooks. Both need a permission of their own, which among the built-in roles only the admin role has, and no limit to groups.

IOF-400 and the user story S24 are new. IOF-9 and IOF-265 keep their IDs and say that a standing exclusion comes before them.

## Context

An off group keeps devices off only while the flag is active. Closing a flag as kept turns it on for every device that declares it, the group's devices included (IOF-265), and a device's own on setting is resolved before the groups (IOF-9). The close preview warns, but for a rule a project means to hold for good, such as "never on devices of a regulated kind", a warning is not enough.

## Why closing as kept is refused, not overridden

A flag closed as kept is one whose check the next firmware removes. Once that firmware ships, the behaviour runs whatever IoF says, so the server can't keep a device off after it. An exclusion that held only until then would promise more than it keeps. Refusing the closing keeps the promise: the flag stays active, or is closed as dropped, while an excluded device declares it. A flag already closed as kept when the exclusion is added is held off only while the devices' firmware still has its check, and the preview of the addition says so for each such flag.

## Why removing is asked flag by flag

A decision hook already answers about one flag at a time, as for an import and setting many flags. The removal is put to it as a question of its own type, one for each flag it turns on for some device, carrying the group and how many devices. A hook that holds one flag to a rule holds it here too, and a removal that turns nothing on asks nothing.

## Alternatives

**An exclusion set on each flag.** A flag made later would not have it, and a project's rule would be as many settings as it has flags, each one a chance to miss one.

**Keeping a device off after the flag is closed as kept.** The server can't: the firmware that follows has no check to turn off.

**Asking a hook about an addition too.** It only turns devices off, which IOF-224 never asks about.

**Leaving a group's membership to `groups.manage`.** An operator could then turn every flag back on for the group's devices by emptying it, with no admin and no hook, and the exclusion would hold only as long as nobody did.

**Refusing a reported value that moves a device out.** The value is what the device is; refusing it would only leave the server wrong about the device.

**One question for the whole removal.** Every other question is of one flag, and a hook would have to learn a second shape for this one.
