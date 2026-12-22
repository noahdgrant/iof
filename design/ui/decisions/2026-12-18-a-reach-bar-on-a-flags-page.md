# A bar on a flag's page that shows how far it reaches and offers the next step

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-18 |
| Author | Noah Grant |
| Design | [web UI design](../../ui.md#a-flags-page), [rollout schedules design](../../rollout-schedules.md), [the palette offers what the page's own controls offer](2026-12-14-command-palette.md) |
| Requirements | IOF-59, IOF-319, IOF-230 |

## Decision

A flag's page starts with a bar of how far the flag reaches, built from IoF's own states only: no device, some groups or devices, a percentage of all devices, every device, and closed as kept or dropped. Beside it the bar offers the next step from there, through the dialogs the page has already, and only those the person may take.

The choices approved with the mockup:

- A closed flag gets no primary step. The bar says how many devices still run firmware with the flag's check, and offers Reopen and Disable. A closed flag that is disabled is shown as disabled, with who disabled it, and offers Enable.
- A frozen or disabled flag leaves the marker where its settings reach, with a sentence on the bar that says who froze or disabled it, when, and what that does. It offers Unfreeze or Enable, and no rollout step.
- With a schedule running, the bar says its step and warns that a change by hand pauses it. Pausing it is a secondary step.
- On the stage of groups, a schedule comes first where the rollout schedules plugin is on; a share of all devices by hand otherwise.
- On every device, closing is offered, kept first, once every device the flag is on for has confirmed it. Where something keeps it from ever being rolled out, a group or device set off, a standing exclusion, no device that declares it, or a person who can't read devices, the bar says what and offers closing as it is.
- The bar sits above a closed flag's banner. The header keeps its buttons, so some steps are on both. A step on the bar that the header also offers is named with the flag's name, as the flag list names it, so each control has a name of its own.

## Context

A flag's page showed its rules, not where the flag is on its way to being closed. A person had to know which dialog came next.

## Alternatives

**A team's own stages on the bar, such as testers, then field test, then approved.** They belong to the team, not to IoF, and differ from one team to the next. A plugin could add them to a flag later.

**Take the steps out of the header.** The header is where a person finds them on every flag today, and the bar offers only the next step, not every one.

**A primary step on a closed flag.** Nothing is left to do on the flag until its devices update; any step offered would only undo the close.

## Consequences

- Some changes are on the page twice. As [the palette decision](2026-12-14-command-palette.md) has it, a control that asks for a change offers it to the palette; a change the header offers is offered from there alone, and the step only the bar has, creating a schedule, is offered from the bar. Pausing and resuming a schedule are offered from the page's Schedules section ([decision](2026-12-21-no-generic-forms-beside-a-plugins-own-controls.md)).
- The bar reads the flag's schedules where the plugin is on, so a flag's page asks the plugin once more.
