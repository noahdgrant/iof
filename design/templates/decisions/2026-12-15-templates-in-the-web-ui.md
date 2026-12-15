# Flag templates in the web UI: a page of their own, and a preview of a new flag

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-15 |
| Author | Noah Grant |
| Design | [templates design](../../templates.md), [web UI design](../../ui.md) |
| Requirements | IOF-356, IOF-357, IOF-360, IOF-362 |

## Decision

The templates and the project's requirement are on one page, `/flag-templates`, under Release in the rail beside Flags. The rail shows it to a caller who may manage templates, limited neither to groups nor to owned flags. Anyone with a role who opens it reads the templates.

A template is made and changed in one form, which starts from what the template has, since saving replaces it whole.

Before a flag is created from a template, the form asks `POST /v1/flag-templates/{name}/preview` with the flag's name. It counts the devices the new flag would turn on, the same way a change's preview counts, and refuses what the creation would refuse before a decision hook is asked. It asks no hook and writes nothing. A hook's refusal is shown when the flag is created.

## Context

The web UI says what a change does to devices before it is made ([decision](../../ui/decisions/2026-12-14-what-a-change-does-to-devices.md)). `POST /v1/flags/{name}/preview` needs a flag that exists, and a template's percentage picks devices by the flag's name, so the count needs the name too.

## Alternatives

**Count with an import's dry run of a file that creates the flag.** It needs the permissions of an import, and a whole file for one flag.

**Count in the browser from the groups' sizes.** It can't apply limits, a percentage's hash, devices that have not declared the flag or a setting that turns the flag off for a group, and would give a different number from every other count.

**Put it in the project's settings, as #510 asked.** IoF has no settings page of a project: each thing a project's admins set has a page of its own in the rail, as fields, roles and decision hooks do. A settings page for this one would be the only one.

**Put the page in the Govern section.** Templates decide what a flag starts with, which belongs with flags.
