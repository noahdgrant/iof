# Requirements: plugins attach typed data to flags and flag templates

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-18 |
| Author | Claude, for Noah Grant |
| Design | [plugins design](../../../design/plugins.md#attachments), [decision](../../../design/plugins/decisions/2026-12-18-attachments.md); [templates design](../../../design/templates.md), [decision](../../../design/templates/decisions/2026-12-18-templates-carry-attachments.md); [rollout schedules design](../../../design/rollout-schedules.md#schedule-templates), [decision](../../../design/rollout-schedules/decisions/2026-12-18-a-flags-rollout.md) |
| Requirements | IOF-403, IOF-388 |
| Supersedes, for the flag field | [rollout schedule presets](2026-12-17-rollout-schedule-presets.md), [schedule templates created and edited](2026-12-18-schedule-template-create-edit.md) |

## Decision

IOF-403 is new: a plugin declares attachments, each a name, a title and a schema, and a flag or a flag template has a value of each, which the server holds to the schema and the plugin checks when it is saved. A flag made from a template gets a copy. Whoever may set a flag's field values sets its attachments. A plugin that is off keeps its attachments unchecked, and removing a plugin removes them. Decision hooks and webhooks hear them, and every surface sets them from the schema.

IOF-388 keeps its ID and asks for the same outcome, a flag that carries its schedule template, through the flag's rollout, the rollout schedules plugin's attachment, in place of a flag field named in the plugin's settings. There are no users, so nothing moves the old setting's values.

## Context

A plugin that needed a value for each flag read it from a flag field whose name its settings held. The field was untyped, nothing said a plugin read it, a misspelt schedule template was found only when a schedule was created, and it was set up in three places: the field, the plugin's setting and the template.

## Alternatives

**A flag template that calls a plugin's action when a flag is made from it.** The value would not be seen on the flag, and it acts once instead of describing the flag.

**Keeping the field and checking its value.** The core would have to know which plugin reads which field, and the field would still take any text.
