# Rollout schedules: a running or paused schedule is edited from its current step on

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-21 |
| Author | Claude, for Noah Grant |
| Design | [rollout schedules design](../../rollout-schedules.md#editing-a-schedule) |
| Requirements | IOF-410, IOF-213, IOF-236, IOF-216, IOF-387, IOF-393 |

## Context

A schedule's plan could not change once it was created. The only way was to stop it and create another, which starts again at its first step, sets that step's share at once, which can lower the flag's share part way through a rollout, and loses where the old schedule was.

## Decision

The plugin has the action `edit`, which takes `flag`, optionally `group`, `step`, the step the schedule was at when the edit was made, and either `steps`, `confirmed_percent` and optionally `revert_limit`, as `create` takes them, or `schedule_template` alone.

- **What changes:** the steps not yet taken, the current step's wait, the share that must confirm and the revert limit. `steps` is every step: the steps taken and the current step's percent must be as they are, so an edit sets nothing, and the schedule keeps its state, running or paused.
- **The wait:** the time the current step has waited counts toward its new wait, so a wait shortened below it lets the step move on at the next look.
- **A schedule template:** an edit that names one copies its share, its revert limit and its steps whose percent is above the current step's, which replace the later steps. A schedule template with no such step is refused.
- **The schedule template's name:** a schedule holds the name of its plan's last source. An edit by hand clears it, and an edit that copies a schedule template sets that one's.
- **A stale edit:** an edit whose `step` is not the step the schedule is at is refused, so the person sees the new state before editing again.
- **Refused:** a schedule that is stopped or done, a change to a step taken or to the current step's percent, a stale edit, and a schedule template that is not there or has no step above the current percent. A later step below the current share is allowed, as at create.
- **Access and log:** whoever may create the schedule may edit it: setting the flag at its group or at all devices, as the other schedule actions declare. The change log records it as `plugin_action`, as the other four.
- **Event:** the plugin tells `plugin.rollout-schedules.edited`, with the old and new plan as `old` and `new`, to webhooks that chose `plugin`.

`iof schedule edit <flag> <step>` sends the whole plan: what the command does not give, it keeps from the schedule as `list` answers it. `--step` gives the steps after the current one, `--wait` the current step's, `--no-later-steps` ends the schedule at the current step and `--no-revert-limit` removes the limit.

In the web UI each schedule's row has its common move as a button, Pause for a running schedule and Resume for a paused one, and the others in its menu: Edit schedule, then Stop schedule, marked as a change that ends something. Edit opens a dialog that shows the steps taken and the current step's percent, read only, above what can change. It says when the schedule changed while it was open, and holds Save until the person reloads it.

### The MCP server

The issue that asked for this read the design as offering only `create` and the `schedule-template-*` actions as MCP tools. It offers every action: the MCP server makes a tool of each action a plugin describes (IOF-393), and the design's validation bullet named only the actions a renaming had changed. So `edit` is a tool with no code for it, as `pause`, `resume`, `stop` and `list` already were. The design now says so, and `tests/mcp.rs` calls each of them through its tool.

## Consequences

The plugin's actions are eleven. A schedule kept before has the fields an edit changes, so it is edited with no migration.

## Alternatives

**An edit of the later steps alone, in its own shape.** Shorter to send, and a second shape beside `create`'s for the same plan. Sending every step lets a client send back what `list` answered, changed, and the plugin refuses what it may not change.

**No `step` in the edit.** Simpler, and an edit made on a step the schedule has left would change a plan the person never saw.

**Stop and create again, as before.** No code, and it lowers the share and starts over.
