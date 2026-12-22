# Requirements: a plugin's own controls stand in for its attachment on an active flag's page

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-21 |
| Author | Noah Grant |
| Requirements | IOF-403, IOF-230 |
| User stories | S1, S11 |

## Decision

The web UI sets a flag's attachment under the attachment's title on the flag's page, except where the flag is active and the plugin's own controls on that page stand in for it. For rollout schedules, the flag's Schedules section does: Create picks the schedule template the flag's rollout names, and a person picks another there for each schedule. The rollout itself is set from `iof` or the MCP server, from the flag template a flag is made from, and on the flag's page once the flag is closed.

IOF-403 is amended in place. IOF-230 still holds: setting a flag's attachment is done in the web UI, on a flag template and on a closed flag. What an active flag's rollout does, picking the schedule template a new schedule copies, is done in Create for each schedule. A viewer, who may not create a schedule, sees an active flag's rollout nowhere in the web UI; `iof` and the MCP server show it.

## Context

A flag's rollout names the schedule template that a create with neither steps nor a schedule template uses (IOF-388). On the flag's page it was a section of its own beside the Schedules section, saying "Not attached." or a schedule template's name, and it read as a second place to start a schedule. Noah Grant chose to pick the schedule template in Create and drop the rollout from an active flag's page ([web UI decision](../../../design/ui/decisions/2026-12-21-no-generic-forms-beside-a-plugins-own-controls.md)).

## Alternatives

**Keep the rollout's section on an active flag.** It met IOF-403 as written, but stood apart from the schedules it plans and said nothing of what it does.

**Show and edit the rollout in the Schedules section.** A line said which schedule template a new schedule copies, with Edit beside it. It was hard to read, and its Edit easy to take for editing a running schedule.
