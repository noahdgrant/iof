# A flag's page gives no generic forms to a plugin whose own controls are there

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-21 |
| Author | Noah Grant |
| Design | [web UI design](../../ui.md#a-plugins-place) |
| Requirements | IOF-230, IOF-393 |

## Decision

A plugin whose own pages offer its actions, such as rollout schedules, gets no Plugin actions section on a flag's page, as it gets no generic place in the project. Its actions on a flag are offered by the page's own controls: for rollout schedules, creating, pausing, resuming and stopping a flag's schedule beside its reach bar.

This reverses the web UI design's "The forms for its actions offered on a flag stay on the flag's page".

## Context

Rollout schedules offers five actions on a flag: create, pause, resume, stop and `schedule-template-for`. Each became a form of its own on every flag's page, taking most of the page below the flag's settings, and each repeated a control the page already had, as raw fields. `schedule-template-for` is what the create dialog asks to pick a schedule template; as a form it answered a question no one reading the page had asked.

The forms were kept because a generic form needs no code for a plugin. For a plugin whose controls the web UI already has, they add nothing a person can't do with those controls, and the CLI and MCP still offer every action.

## Alternatives

- **Keep the forms, folded away.** The section would stop crowding the page, but still offer each schedule change twice, one of them without the checks and words the page's own controls give.
- **Have the plugin stop placing its actions on a flag.** The place is part of what the plugin declares to every surface; the web UI is the one that has controls of its own for it, so it is the one that leaves the forms out.
