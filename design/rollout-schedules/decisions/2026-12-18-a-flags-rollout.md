# Rollout schedules: a flag's rollout names its schedule template, in place of a flag field

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-18 |
| Author | Claude, for Noah Grant |
| Design | [rollout schedules design](../../rollout-schedules.md#schedule-templates) |
| Requirements | IOF-388, IOF-403 |
| Supersedes | [the flag's preset in the web UI](2026-12-17-presets-in-the-web-ui.md) |
| Supersedes, for the flag field | [presets](2026-12-17-presets.md), [schedule templates created and edited](2026-12-18-schedule-template-create-edit.md) |

## Decision

The plugin declares the attachment `rollout`, titled Rollout, whose `schedule_template` names a schedule template and takes its choices from `schedule-template-list`. Its check refuses a name that is no schedule template of the project. A `create` with neither steps nor a schedule template uses the one the flag's rollout names, and is refused, saying why, when the flag has no rollout or its schedule template is gone. `schedule-template-for` answers `schedule_template` and `reason`, and no `field`. The setting `schedule_template_field` is removed, and the plugin has no settings. There are no users, so no setting is moved.

A flag template that has a rollout gives it to each flag made from it, so a team's flags carry their schedule template from the start, and a misspelt name is refused when the template is saved.

The web UI's form to create a schedule asks `schedule-template-for` as before and picks the schedule template it answers, saying "The flag's rollout picks this schedule template", or gives the plugin's reason for none.

## Alternatives

**Keeping the setting beside the attachment.** Two ways to say the same thing, and the field one still takes any text.

**The web UI reading the flag's rollout itself.** It would have to know which plugin's attachment is the rollout, and a plugin can be installed under another name. The plugin answers for its own attachment.
