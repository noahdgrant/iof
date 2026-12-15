# Web UI: a group has a page of its own

| | |
|---|---|
| Status | Superseded by [a group's devices in one list](2026-12-14-group-members-and-stale-list.md) |
| Date | 2026-12-13 |
| Author | Noah Grant |
| Design | [web UI design](../../ui.md) |
| Requirements | IOF-59, IOF-226, IOF-318 |

## Decision

`/groups` lists groups, one line each. `/groups/{name}` shows one: how many devices it holds, its device IDs or its conditions, and those of its devices that have checked in, with the search, filters and pages of the devices page. A group's devices and its conditions are set there. A flag's page links to the groups and devices it names.

The page reads its group from `GET /v1/groups?q=`, which answers the few groups whose names hold the one asked for, so the API gains no route.

## Context

The design had one page for groups: a list where each row held the group's devices or its match, and the controls to set them. A group can hold most of a fleet, or be defined by several conditions, and neither fits a row. A flag's page names the groups it is set for, and had nothing to link to.

## Alternatives

**Setting a group in its row of the list.** The rows would be of any height, and a person who may only read could not see a long list whole.

**A flag's page linking to `/devices?group=`.** It shows no group's conditions, and leaves out listed devices that have never checked in.
