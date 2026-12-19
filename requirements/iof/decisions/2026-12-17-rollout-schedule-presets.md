# Requirements: named rollout schedule presets, picked by a flag field

| | |
|---|---|
| Status | Superseded by [plugin attachments, for the flag field that picks the schedule template](2026-12-18-plugin-attachments.md) |
| Date | 2026-12-17 |
| Author | Claude, for Noah Grant |
| Design | [rollout schedules design](../../../design/rollout-schedules.md#presets), [decision](../../../design/rollout-schedules/decisions/2026-12-17-presets.md) |
| Requirements | IOF-387, IOF-388, IOF-210, IOF-236 |

## Decision

A project can keep presets of the rollout schedules plugin: a name for a schedule's steps, the share that must confirm and the revert limit. A start names one, or gives its own steps, or gives neither and takes the preset a flag field names, where an install admin has named that field in the plugin's settings. A schedule copies its preset when it starts. Managing presets needs what setting any flag for all devices needs.

Holding every flag to a schedule is policy, not a rule of the plugin: a decision hook that refuses each setting for all devices the plugin did not make. The decision hooks guide has it as an example.

IOF-387 and IOF-388 are new. IOF-210 and IOF-236 keep their wording: a preset is a way to give a schedule its steps, and a start from one still needs what setting the flag needs.

## Context

Everyone who starts a schedule types their own steps, so no two rollouts follow the same ladder, and a team wants one standard rollout, enforced. The [templates decision](2026-12-14-flag-templates.md) left out templates that start a schedule: schedules belong to the plugin and an operator starts one by hand. A template already sets flag fields, so a field is how a flag carries its preset without the core learning about schedules.

## Alternatives

**Templates that start a schedule.** Rejected by the templates decision, and a schedule started at creation would run before the flag reaches any device.

**A setting of the plugin that refuses all-devices settings itself, as a plugin granted as a decision hook.** It would hold every project the plugin is granted to one policy, and the plugin would be asked about every change. A registered hook is per project and already sees `by` and `by_kind`. It can be added later if the example proves too much to run.
