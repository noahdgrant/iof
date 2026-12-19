# Rollout schedules: a schedule is created, from a schedule template that is edited

| | |
|---|---|
| Status | Superseded by [a flag's rollout, for the plugin's setting alone](2026-12-18-a-flags-rollout.md) |
| Date | 2026-12-18 |
| Author | Claude, for Noah Grant |
| Design | [rollout schedules design](../../rollout-schedules.md#schedule-templates) |
| Requirements | IOF-387, IOF-388, IOF-272, IOF-221, IOF-213, IOF-59, IOF-230 |
| Supersedes, for naming | [presets](2026-12-17-presets.md), [presets in the web UI](2026-12-17-presets-in-the-web-ui.md) |

## Decision

Rollout schedules use the words the rest of IoF uses. A schedule is **created**, not started. What a new schedule copies its steps, share and revert limit from is a **schedule template**, not a preset, and one is **edited**, not changed. Pause, resume and stop keep their names. The word "template" never stands alone on any surface where a flag template could be meant, so a schedule template is not taken for one.

The plugin's actions are renamed, with no alias for the old names, since IoF has no users yet:

| Was | Is |
|---|---|
| `start` | `create` |
| `preset-new` | `schedule-template-create` |
| `preset-set` | `schedule-template-edit` |
| `preset-remove` | `schedule-template-remove` |
| `preset-list` | `schedule-template-list` |
| `preset-for` | `schedule-template-for` |

What they take and answer follows:

- The body of `create` names a schedule template in `schedule_template`, and a schedule, as kept and answered, holds it in `schedule_template` and who created it in `created_by`.
- `schedule-template-list` answers `schedule_templates`, and `schedule-template-for` answers `schedule_template`. The inputs that name a schedule template take their choices from `schedule-template-list`.
- The plugin's setting is `schedule_template_field`.
- A schedule template is kept under the storage key `schedule-template:` and its name.
- The plugin's event for a new schedule is `plugin.rollout-schedules.created`.

`iof schedule` has `create`, with `--schedule-template`, and `template list|create|edit|remove|for`. There "template" follows "schedule", which says what kind it is. The web UI says Create and "Create a schedule", Edit and "Edit the schedule template", and has a Schedule templates page at `/schedules/templates`. The change log says "created the rollout schedule of …" and "created", "edited" or "removed a rollout schedule template".

The MCP server's tools come from what the plugin describes, so they take the new names with no change of their own.

What the earlier decisions decided stays, under the new words: a schedule copies its schedule template when it is created, a schedule template is all or nothing, managing one needs setting any flag for all devices, and the plugin's setting names the flag field with no default. The [requirements decision](../../../requirements/iof/decisions/2026-12-18-schedule-template-create-edit.md) rewords IOF-387, IOF-388, IOF-272 and IOF-221 in place.

## Consequences

A schedule template kept before this is under the old key, which the plugin no longer reads: each is created again. A schedule kept before it goes on, and shows no schedule template's name or who created it. A webhook or a script that used the old names is changed to the new ones.

## Alternatives

**Keep preset and start.** No change, and two words that IoF uses for nothing else, where an operator who has created a flag from a flag template and edited it already knows the others.

**"Template" alone.** Shorter, and taken for a flag template on any page or command where both could be meant.

**Aliases for the old action names and commands.** They would spare a caller a change, and IoF has no callers yet to spare. Each alias would be kept and tested for no one.
