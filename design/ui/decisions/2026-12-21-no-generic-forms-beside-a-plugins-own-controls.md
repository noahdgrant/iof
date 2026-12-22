# A flag's page lists its schedules, and gives rollout schedules no generic forms

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-21 |
| Author | Noah Grant |
| Design | [web UI design](../../ui.md#a-flags-page) |
| Requirements | IOF-230, IOF-393, IOF-403 |

## Decision

A plugin whose own pages offer its actions, such as rollout schedules, gets no Plugin actions section on a flag's page, as it gets no generic place in the project. The page's own controls offer what its actions do on a flag. For rollout schedules, those are the reach bar and a new Schedules section below the flag's settings. The section lists each of the flag's running and paused schedules, for all devices and for each group, as the Rollout schedules page does, with Pause or Resume as a button and Stop in the row's menu, for each, and Create for another schedule, such as one for a group. A frozen flag's paused schedule is offered no Resume, which the plugin refuses. The section shows on every active flag while the plugin is on, with or without a schedule, and is what offers creating one to the palette. An active flag's rollout, the plugin's attachment naming the schedule template a new schedule copies, has no section: Create picks the schedule template it names, and a person picks another there.

This reverses "The generic forms of its actions offered on a flag stay on the flag's page" in [A plugin's project actions where the plugin is](2026-12-18-plugin-actions-where-the-plugin-is.md). The bar now offers none of its schedule steps to the palette: the section offers Create, and each schedule's Pause, Resume and Stop, named with whom it is for, so the palette lists each once. This changes what [A reach bar on a flag's page](2026-12-18-a-reach-bar-on-a-flags-page.md) offers from the bar.

## Context

Rollout schedules offers five actions on a flag: create, pause, resume, stop and `schedule-template-for`. Each became a form of its own on every flag's page, taking most of the page below the flag's settings, with raw fields and descriptions written for the API. `schedule-template-for` is what the create dialog asks to pick a schedule template; as a form it answered a question no one reading the page had asked.

The forms also covered what the reach bar does not. The bar shows one schedule and offers Create, Pause and Resume for it. It offers no Stop, and nothing for a second schedule, such as one for a group while another runs for all devices. The Schedules section covers those with the Rollout schedules page's own parts and checks. A viewer loses the `schedule-template-for` form, and, since they may not open Create, which picks by its answer, sees an active flag's rollout nowhere in the web UI.

One thing is lost: the web UI no longer sets an active flag's rollout. A person picks the schedule template in Create for each schedule, and sets the rollout itself, which only Create reads, from `iof` or the MCP server, from the flag template the flag is made from, or on the flag's page once it is closed. [The requirements' decision](../../../requirements/iof/decisions/2026-12-21-a-plugins-own-controls-stand-in-for-its-attachment.md) amends IOF-403 to allow it.

## Alternatives

- **Keep the rollout in its own generic section.** It said "What the plugin rollout-schedules keeps with the flag" and "Not attached.", which tells no one that it is the plan a new schedule copies, and it stood apart from the schedules it plans.
- **Show and change the rollout in the Schedules section.** A line said which schedule template a new schedule copies, with Edit beside it. Noah Grant found it hard to read and its Edit easy to take for editing a running schedule; picking the schedule template in Create is enough.
- **Keep the forms, folded away.** The section would stop crowding the page, but still offer each schedule change twice, one of them without the checks and words the page's own controls give.
- **Add Stop and several schedules to the reach bar.** The bar names one next step for the flag as a whole; a list of schedules, each with its own moves, is not one step.
- **Have the plugin stop placing its actions on a flag.** The place is part of what the plugin declares to every surface, and the MCP server and `iof plugin act` use it; the web UI is the one that has controls of its own for it, so it is the one that leaves the forms out.
