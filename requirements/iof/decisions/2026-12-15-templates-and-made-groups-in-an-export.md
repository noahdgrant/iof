# Requirements: an export carries templates, the requirement and made groups

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-15 |
| Author | Noah Grant |
| Design | [import design](../../../design/import.md#templates-and-the-requirement) |
| Requirements | IOF-275, IOF-278, IOF-361 |

## Decision

The import format carries a project's flag templates, whether it requires one for every new flag, whether each device field makes groups and with what limit, and which field made each made group. IOF-275 and IOF-361 change in place to say so. IOF-278's round trip then holds for a project that uses them.

- An import makes or replaces each template the file gives before the flags, so a flag in the same file can start from it.
- `templates_required` is only `true`, and an import turns it on after the file's own flags are made. A file never turns it off, since that would undo a decision of the project's admins.
- A file adds a field's group mark or changes its limit, and never takes it off.
- A group's `made_by` is restored for a new group named and defined by its field's value. A group that exists keeps whoever made it.

## Context

IOF-278 promises that an export, imported into a new project and exported again, gives the same file. Templates (IOF-353 to IOF-362) and groups made from field values (IOF-363 to IOF-367) came later, and the export left them out: a new project lacked the templates its flags named, so the file was refused, and its made groups came in as ordinary groups.

## Alternatives

**Leave templates out, and let the project's admins make them first.** It was the rule until now. A round trip into a new project failed, which is what IOF-278 is for.

**Apply the requirement before the file's flags.** An export of a project that turned it on after making flags without one would then refuse itself.

**Let a file take a mark off or stop requiring templates.** What a file leaves out stays, and `false` could not be told from left out in an older file.

## Consequences

A file can now change what every later flag starts with, so making or replacing a template, or requiring one, needs `flag-templates.manage`. A template's owners are kept as their kind and ID, which name a key, person, team or plugin of one install: a file whose templates name owners imports where those owners are.
