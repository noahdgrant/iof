# Web UI: import and export are on the flag list, and an import is confirmed by what it means

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-14 |
| Author | Noah Grant |
| Design | [web UI design](../../ui.md), "Import and export" |
| Requirements | IOF-59, IOF-275, IOF-276, IOF-277, IOF-278, IOF-295, IOF-320 |

## Decision

The flag list has Import and, quieter beside it, Export. Import opens a dialog that takes a file, shows the server's dry run of it, and imports only what was shown, held to it by the dry run's digest.

The dialog groups the changes by what they do to the fleet, says first what turns off, and counts what it doesn't list. It gives no count of the devices each flag reaches.

## Context

The [design](../../ui.md) had no place for import and export. A dry run answers one change for each setting and each device's values, so a fleet's file has as many as the fleet has devices. A person can't judge that as a list, and a browser can't draw it.

The preview of one change to a flag says how many devices it reaches (IOF-320), against the groups and settings there are. An import can change the groups, the field values that fill them and several settings of a flag at once, so those counts would be wrong for it.

## Alternatives

**A page of its own.** The file is held in memory, so a page's URL would lead to nothing, and the rail would gain an entry for something done seldom.

**The server groups the changes.** The dry run would answer less for a large file. But `iof` and a script want each change, and the grouping is words for a person.

**The count of each flag's devices from its own preview.** It is a request for each flag, and wrong where the file changes a group. A count for the whole import would have to come from the dry run.

**Showing the file's text to edit and correct.** The file has a source, such as a converter or version control, and a correction made here would be lost to it.
