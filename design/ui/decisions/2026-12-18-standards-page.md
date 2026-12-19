# A Standards page that says how a project ships flags

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-18 |
| Author | Noah Grant |
| Design | [web UI design](../../ui.md), [server design](../../server.md), [decision hooks design](../../decision-hooks.md), [rollout schedules design](../../rollout-schedules.md) |
| Requirements | IOF-404, IOF-400, IOF-206, IOF-388 |

## Decision

The web UI has `/standards`, the first page under Govern in the rail, for anyone with a role in the project. It reads from top to bottom as how the project ships flags, in four numbered parts, each with where it is changed beside its heading:

1. **Standing exclusions**, changed here: each group, who added it and when, the devices it holds, why, and how many of the project's open flags it keeps from closing as kept. Add exclusion and each row's Remove are offered to whoever has `standing-exclusions.manage` and no limit to groups, each confirmed after its preview as before. With no groups, Add exclusion is disabled and the part says to create a group first, linking to Groups.
2. **Flag templates**: whether a template is required, set in Project settings, and a table of each template, what it gives a new flag, and a Rollout column with the schedule template that chooses it, its steps as a ladder, where the rollout schedules plugin is on.
3. **Approval**: each decision hook, plugins granted as one among them, with its timeout and what happens with no answer, and beside them what is asked first and what is never asked, since a change that only moves devices toward off never is. A person who may not read the hooks sees the lists and not who is asked.
4. **Schedule templates**, only where the rollout schedules plugin is on: each with its steps, share and revert limit, and a Chosen in column naming the flag templates whose rollout chooses it.

A strip at the top counts what is set up: the devices no flag reaches, what new flags start from, who approves, and the schedule templates. It is hidden while no part has anything, and the page then says each part says what to do first. An empty part says what the part is for and links to where to start, with a button there for whoever may.

Standing exclusions leave the project settings page, which the rail no longer shows to someone only for them. A flag's rules and a device's page link here to see the exclusions.

The page matches the approved mockup of 2026-12-18. Its Add decision hook button is Register decision hook here, the verb the decision hooks page uses.

## Context

How a project ships flags was spread across six pages. The page puts it in one place to show a new team.

## Counts from the server

The devices an exclusion holds and the flags it keeps open are counts over devices a person may not read in full, and the second needs each device's declared flags. `GET /v1/standing-exclusions` gives both, and the devices they hold in all, to a caller with `devices.read` and no limit to groups; another caller gets the exclusions alone, and the page leaves the columns out.

## Who chooses a schedule template

`schedule-template-list` answers each schedule template with `chosen_in`, the flag templates whose rollout names it. Only the plugin knows its attachment, under whatever name it is installed, so the page never reads it, as the schedule form never reads a flag's rollout. The Rollout column is the same answer turned around. A rollout that names a schedule template deleted since is in the answer's `missing`, and the column says that schedule template is missing.

## Alternatives

**Read the hooks' plugins from `/v1/plugins`.** That route is an install admin's; a project's admins see the plugins that are asked about their changes in `GET /v1/decision-hooks`, as `plugins`.

**Work out a template's rollout from its attachments.** That reads the plugin's attachment, which only the plugin should.
