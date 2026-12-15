# Flag templates: one document, checked again when used

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-14 |
| Author | Noah Grant |
| Design | [templates design](../../templates.md) |
| Requirements | IOF-353, IOF-354, IOF-355, IOF-356, IOF-358 |

## Decision

A template is stored as one JSON document. The groups, fields and owners it names are checked when it is written and again when a flag is created from it, and creating from a template that names something gone is refused. A flag records its template by name.

`flag-templates.manage` is refused to a caller limited to owned flags, as well as to one limited to groups.

## Context

A template is read and replaced whole and never searched by its parts. What it names can be removed at any time after it is written.

## Alternatives

**A table for each part, with foreign keys.** The database would then remove or block a part when its group, field or team goes. Removing it silently gives later flags fewer restrictions than the admin chose, and blocking makes every removal elsewhere answer for templates.

**Skip what is gone and create the flag.** The flag would lack a restriction with no one told.

**Record a template ID on the flag.** It would tell a remade template from the first, but a decision hook's rules and a person both speak of a template by its name, and the name is what stays readable after the template is deleted.
