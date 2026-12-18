# Server: standing exclusions

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-18 |
| Author | Noah Grant |
| Design | [server design](../../server.md#standing-exclusions), [lifecycle design](../../lifecycle.md#a-closed-flag), [decision hooks design](../../decision-hooks.md#what-is-asked-about), [roles design](../../roles.md), [requirements decision](../../../requirements/iof/decisions/2026-12-18-standing-exclusions.md) |
| Requirements | IOF-9, IOF-265, IOF-400 |

## Context

IOF-400 has a project's groups keep their devices off every flag, before a freeze, a closing as kept and every setting. The rule must hold in every place that works out what a device runs: the check-in, the device's page, a flag's status, every preview and an import's counts.

## Decision

- **A table of the project's exclusions**, `standing_exclusions`, keyed on the group, with the note of why, who added it and when. Its reference to the group has no cascade, and removing the group is refused before that is reached.
- **One more input and step of resolution.** `Inputs::standing` says a standing exclusion holds the device, and `resolve` turns the flag off with `Level::Standing` right after a flag the device does not declare, before every other step. A device not declaring the flag is still left out as unsupported.
- **Every count reads the exclusions with the groups.** The fleet counts read the members of the exclusions' groups beside those of the groups with settings, and a held device is off. `Moves`, which every preview and an import's counts use, takes the exclusions as a change leaves them, so adding or removing one is previewed by the same code as any other change, over every flag of the project at once. What keeps a device off gains `standing`, with the group, first in the order of the steps.
- **Closing as kept counts the held devices that declare the flag**, from their last full reports, before the hooks are asked and again after, since one may be added meanwhile.
- **Removing one is asked as `standing_exclusion.removed`**, a question type that is no webhook event, for each flag the removal turns on for some device, with the group and the devices it turns on (`turns_on`). Adding and removing are logged as `add_standing_exclusion` and `remove_standing_exclusion`, which send no event.
- **Letting a device out of an exclusion's group is checked after it is written.** The routes that change who a group holds by an operator's hand, its list, its match and a device's operator-set values, write the change in a transaction and compare who the exclusions hold before and after, through `group_members`, so every way the view can change is caught, devices that have not checked in among them. A device let out needs `standing-exclusions.manage`; where hooks exist, `Moves` counts, of the devices let out, each flag the change turns on, and each such flag is asked as `standing_exclusion.left`. The hooks are asked with nothing written, so that transaction is let go and the change is written again once they allow it. An import is checked the same way once its changes are written, and asks the hooks about the settings that turn a flag on for the devices it lets out, as it asks about any change of who its groups hold. The check of closing as kept in an import is also made again then, against the exclusions as the file leaves them.

## Alternatives

**Store the exclusion as an off setting of the group on every flag.** A flag made later would lack it, and the device's own setting and a closing as kept would still decide before it.

**Working out who a group holds from the change before writing it.** Each route would need its own model of the view, and a list, a match and values would each be a chance for the two to disagree. Writing it and asking the database is exact.

**Webhook events for adding and removing.** Nothing asked for them; the change log records both, and an event can be added later.
