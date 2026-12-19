# Requirements: a Standards page for each project

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-18 |
| Author | Noah Grant |
| Requirements | IOF-404, IOF-400 |
| User stories | S18, S24 |

## Decision

IOF-404 is added: the web UI has a Standards page for each project that says how it ships flags, part by part: its standing exclusions, its flag templates and whether one is required, the decision hooks that approve a change, and, where the rollout schedules plugin is on, its schedule templates. Each part links to where it is changed, and an empty one says what to do first.

Standing exclusions (IOF-400) are added and removed on this page, which takes them from the project settings page. Each shows the devices it holds and how many of the project's open flags it keeps from closing as kept, which the server counts, so the page never works them out from what it can read. The plugins granted as a decision hook are listed with the HTTP hooks, since they are asked the same question with the same effect. Which flag templates choose a schedule template is the rollout schedules plugin's own answer, as `schedule-template-for` already is: only the plugin knows its attachment, under whatever name it is installed.

The web UI's design says how the page looks ([decision](../../../design/ui/decisions/2026-12-18-standards-page.md)).

## Context

A project's rules for shipping flags were spread across six pages: flag templates, groups, decision hooks, project settings, plugins and schedule templates. A new team had no one page to read them on.

## Alternatives

**A summary on the project settings page.** That page is for what a project's admins set about the project as a whole, and is in the rail only for them; how a project ships flags is for everyone who works in it.

**Leaving standing exclusions on the project settings page and showing them here too.** Two places to change one thing, with one of them in the rail for fewer people.
