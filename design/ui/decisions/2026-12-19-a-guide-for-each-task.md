# A guide for each task test, in Get started

| | |
|---|---|
| Status | Rejected |
| Date | 2026-12-19 |
| Author | Noah Grant |
| Design | [web UI design](../../ui.md#tasks) |
| Requirements | IOF-59, IOF-230, IOF-396 |

## Decision

Each task of the web UI design's [Tasks](../../ui.md#tasks) table has a guide, `docs/task-<task>.md`, named and titled after the task, that follows the steps of the task's test in their order and types no URL, as the test types none. The table's Guide column links to it. The guides ship with the others in `iof-guides`, so the Docs page, `iof docs` and the MCP server serve them, and they are in the Get started group, after try it, the quickstart and install, in the table's order. Get started's line on what it holds becomes "Try IoF, run it for real, then do a task with it."

The test that holds the Tasks table to the task tests, `tests/ui/test_tasks_doc.py`, holds the Guide column too. It fails naming the task or the guide when a task names no guide, or one that is not in `docs`, is not titled as the task or does not ship, and when a `docs/task-*.md` guide is of no task in the table.

"Turn a template's flags off for a group" and "Add a standing exclusion" are tasks of their own in the table, so each has its own guide.

## Context

The guides were organised by part of IoF, not by what a person sets out to do. The task tests already prove each task can be done with only what the pages show; a guide that follows the same steps tells a person how, and stays true while its test passes and the two are changed together.

## Alternatives

**The check in `scripts/check-docs.py`, as the unit first planned.** The Tasks table is already read and held by `test_tasks_doc.py`, which knows each task's test. A second reader of the same table in another script would be a second place to keep in step with it, so the Guide column is held where the table is.

**A group of their own for the task guides.** Get started is where a newcomer begins, and doing a first task is the next step after running IoF; another group would be a fifth for a handful of guides, and would change the four groups IOF-396 names.

**Numbering only the first three cards of Get started.** The Docs page numbers each card of Get started in the order to read them. The task guides follow install there and are numbered after it, so the page is unchanged; a change to how they are shown is left to the Docs page.
