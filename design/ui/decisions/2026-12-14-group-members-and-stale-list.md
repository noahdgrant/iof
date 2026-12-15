# Web UI: a group's devices in one list, added to and removed from, and only the stale flags listed

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-14 |
| Author | Noah Grant |
| Design | [web UI design](../../ui.md) |
| Requirements | IOF-6, IOF-59, IOF-267, IOF-318 |
| Supersedes | [A group has a page of its own](2026-12-13-group-page.md) |

## Decision

`/groups` lists groups, one line each. `/groups/{name}` shows one: how many devices it holds, its conditions where it has them, and one list of every device it holds, a page at a time and searched by the server, from `GET /v1/groups/{group}/devices`. A device that has not checked in is in the list and says so. A flag's page links to the groups and devices it names.

A group that lists its devices is changed a few devices at a time. Add devices takes IDs typed one a line, a text file of one ID a line, or a CSV with the IDs in the column the person picks, and says how many it read, how many are new, how many the group has already and which it refuses before anything changes. Whether a file's first row is a heading is the person's to say, for a file of one column too; it starts ticked where that row reads as one. An ID with a control character in it is refused, and one with a space is added with a warning, since a line of a table read as text has spaces too. Devices chosen in the list, a page or the whole group at a time, are removed together, after a confirmation that names each and the group's flag settings they lose, read from `GET /v1/flags?group=`. Both are `PATCH /v1/groups/{group}/devices`, which logs `add_group_devices` and `remove_group_devices` with only the devices that joined or left. Export IDs saves every ID of the group, one a line. A person who may change groups but not read them adds and removes by the group's name and typed IDs on `/groups`.

The stale flags page lists nothing until a criterion is given, then the stale flags alone, and every flag with its measurements when the person asks. The criteria last given are kept in the browser for each project, and a page opened with none in its URL takes them.

## Context

Trying the page with a fleet of simulated devices: a box of every ID sat above a table of only the devices that had checked in, so one group was in two places, neither whole. Set devices replaced the whole list, so adding one device meant reading and keeping every other, and devices came from a spreadsheet or another system, not typed. The stale page listed every flag before any criterion, as though none were stale, and the criteria had to be typed again at each visit.

## Alternatives

**The devices list's own route, filtered by group.** It holds only devices that have checked in, and another unit is changing it.

**Replacing the whole list, filled from a file.** A file of new devices would remove every device it leaves out.

**Keeping the criteria on the server.** IoF sets no default for what is stale, and one person's criteria are not another's.
