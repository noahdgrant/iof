# Task tests: real tasks with only what is on the screen, each within its budget of pages

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-18 |
| Author | Noah Grant |
| Design | [web UI design](../../ui.md#tasks) |
| Requirements | IOF-59, IOF-230 |

## Decision

A browser test for each of a list of real tasks does it from start to finish with only what the pages show, and the list is in the web UI design's Tasks table, beside the page each passes through:

- **The journey.** A task signs in, follows links and presses buttons, and types no URL. It counts each page of the application it reaches after sign-in, the one it lands on included; a change of the query alone is the same page, and a dialog is none.
- **Its own budget and pages.** Each test states its budget of pages, and the pages it passes through, which it fails at its end when it went through others. The budget is set to what the task takes once the units of the web UI before it have landed. It fails past it, naming the pages, so a change that puts a step behind another page fails it until the step is brought back, or the budget raised in the same change and the design with it.
- **Free text only.** A task types only into a box that takes free text and that its test declares, such as a name, a description or a search. Every other value is chosen from what the page offers, by its list or its suggestions, and typing one fails the test, as choosing what the page does not offer does.
- **What a task does not type, it starts with.** A schedule template's steps are numbers, not free text, so the task that needs one starts from a project that has the schedule template standard. A flag's limits are a firmware version or a hardware revision, each a plain text box with nothing offered to choose from, so the task that needs them starts from a flag template that sets them, which the new flag's form offers.
- **Every page says which task it serves.** The Pages table of the design names the tasks of each page, or why no task serves it yet, and a test holds the two tables to the task tests.

The tasks it starts with depart from the unit's first plan where the web UI changed since it was written. Adding a standing exclusion goes through the Standards page, which took the standing exclusions from Project settings, and checks on a flag's page that a flag made before it is kept off for the group. Turning the flags made from a template off for a group, which the plan first gave that name, is a task of its own on the flag templates page. A schedule template is chosen in a flag template's Rollout, the rollout schedules plugin's attachment, and the schedule is created from the flag's page, whose reach bar names the schedule template. Widening a flag to every device is the share of 100% its reach bar offers, and that change is logged as `set_setting`, a setting of one flag.

## Context

The ui-reach check proves the web UI can do every action, and the browser test of each action proves it works. Neither proves a person can find how to do a task: an action can be reachable only from a page no one would think to open, or one step behind another page each time.

## Alternatives

**One budget for every task.** Tasks differ in how many pages they need, so one budget is too loose for a short task to catch an extra page.

**Counting clicks rather than pages.** A click in a dialog is part of a step, and a task needs as many as its form has fields; a page reached is what a person has to find.

**Letting a task type any value.** A test that types a group or a version proves nothing of whether the page offers it, which is what a person needs.
