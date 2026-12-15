# Flag templates: a project's requirement, and a template in an import as changes

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-15 |
| Author | Noah Grant |
| Design | [templates design](../../templates.md), [import design](../../import.md) |
| Requirements | IOF-278, IOF-359, IOF-360, IOF-361 |

## Decision

Whether a project requires a template is a column of the project, `projects.templates_required`, off for every project. It is read and set by its own route, `/v1/flag-template-requirement`, which takes `flag-templates.manage`. It is not in the import file.

Turning it on and deleting the last template each take the project's row first, so that the two checks that keep the requirement meaningful can't both pass.

A template in an import is applied as changes of the same kinds a file's own values are: a `create_flag` that names the template, then `set_limits`, `set_flag_fields` and `set_setting` for what the template gives. What the file says of the same is compared with what the template gave.

An export names each flag's template, and an import of a file that names a template the project lacks is refused whole at the line of the flag. A file does not carry templates. So the round trip of IOF-278 (export, import into a new project, export again) gives the same file only when the new project already has the templates the flags name. For an install with templated flags this narrows IOF-278: a project's admins make the templates first. The text of IOF-278 is not changed here, because a person merges changes to the requirements; this decision is what that change cites.

## Context

The requirement is one fact of a project, as a project's templates are its own. The import already reads a file as a list of changes and gives each to the dry run, the counts, the decision hooks, the permission check and the change log.

## Alternatives

**A row in a table of settings, or in the template table.** Nothing else is a setting of a project yet, so a table would hold one row for each project and the column is the same fact with less.

**The requirement in the import file.** A file that turned it off would undo a decision of the project's admins with only `flags.create`, since the file's template parts need no more.

**Write the template's parts inside the creation of the flag.** One change, and no second write of a setting. The dry run, the counts and the decision hooks would not see what the template gives, and each would need a second way of reading it.

**Let the file carry the templates.** The round trip would then need no setup. A file with only `flags.create` could define templates, which take `flag-templates.manage` (IOF-359), so it would need that permission too, and a template is a rule of the project that a file from elsewhere should not set.

**Create the flag with the route's own code.** It checks and asks the hooks by itself, so the file's questions would go out one at a time and outside the budget of the import.
