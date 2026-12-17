# Flag templates: apply a change that only turns flags off to the open flags made from one

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-17 |
| Author | Noah Grant |
| Design | [templates design](../../templates.md), [server design](../../server.md#setting-many-flags) |
| Requirements | IOF-391, IOF-392 |

## Decision

Changing a template still changes no flag by itself. Once a change is saved in the web UI, and every setting it changed became `off` and any limits it changed still name something, the web UI offers to apply it to each open flag made from the template. Each setting set off is given to the flags without their own setting for its target, with the bulk setting of [setting many flags](../../server.md#setting-many-flags) and its `skip_set`. The new limits narrow each flag's, with [narrowing many flags](../../server.md#narrowing-limits). The offer shows how many flags change, which are skipped and with what setting, the flags whose limits narrow, and how many devices it turns off, before anyone confirms.

A change that could turn any device on, such as a group set on or to a percentage, a setting removed or the limits removed, is not offered. Nor is anything else of a template, such as its description or owners.

## Context

A team that adds "vip-devices off" to its template wants the flags already made from it off for those devices too. Each flag took its own change. The templates design copies a template into a flag, so that a flag's team can change it without the template, and no template change reaches a flag behind its team's back.

## Only off, and only when a person confirms

Turning devices off is the safe direction (IOF-224): it needs no decision hook, and a mistake in it turns flags off, never on. A change that could turn devices on would need each flag's team, and the hooks, to agree to it, so it stays flag by flag. The offer is made after the template is saved and applied only when the person who saved it confirms, having seen what it does, so the template itself still changes no flag.

## A flag with its own setting is skipped

A flag whose team set the group on, or off, has a setting of its own for it, and the change would replace it. Skipping it keeps that choice, and the offer names the flag and its setting so the person can change it by hand. A flag made from the template with the setting it gave counts as having its own: a template whose group went from on to off is applied to no flag made while it was on, and the offer says so.

## Open flags only

A closed flag takes no setting until it is reopened, so the offer chooses the active flags made from the template.

## Two changes, not one

The settings and the limits are separate changes, made one after another with settings first, and each is logged as its own entry. Putting both in one transaction would need a route for a template's whole change; the two routes already exist and each refuses its part whole. If the second is refused, the first stays made and the dialog shows the refusal.

## Alternatives

**Linking a flag to its template**, so that every template change reaches its flags. A flag's team would lose its say over its own flag, and a template change that turns devices on would reach many flags with one admin's change.

**Applying every part of the template.** Owners and field values are a flag's own, and a description is a flag's words; none changes what devices run.

**Offering a change that also turns devices on, with each flag put to the decision hooks.** The bulk setting allows it, but a template edit is not where a team chooses to turn its flags on. Left flag by flag.
