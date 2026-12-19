# Requirements: a rollout schedule is created, from a schedule template

| | |
|---|---|
| Status | Superseded by [plugin attachments, for the flag field of IOF-388 alone](2026-12-18-plugin-attachments.md) |
| Date | 2026-12-18 |
| Author | Claude, for Noah Grant |
| Design | [rollout schedules design](../../../design/rollout-schedules.md#schedule-templates), [decision](../../../design/rollout-schedules/decisions/2026-12-18-schedule-template-create-edit.md) |
| Requirements | IOF-387, IOF-388, IOF-272, IOF-221 |
| Supersedes, for naming | [rollout schedule presets](2026-12-17-rollout-schedule-presets.md) |

## Decision

IOF-387, IOF-388, IOF-272 and IOF-221 keep their IDs and what they ask for, and are reworded in place to the words the rest of IoF uses: a schedule is created rather than started, what it copies is a schedule template rather than a preset, and a schedule template is edited rather than changed. The word "template" is not used alone for one, so that it is not taken for a flag template.

## Context

The requirements said a schedule is started from a preset, which is changed, where everything else in IoF is created, from a template, and edited. Two words for the same things on one product make an operator learn both.

## Alternatives

**New requirements in place of the reworded ones.** IDs are never reused, and the requirement is the same: only its words change.
