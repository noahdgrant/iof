# Custom fields: flag fields have one name, and are set as a flag is created

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-21 |
| Author | Noah Grant |
| Design | [fields design](../../fields.md#in-iof-client-iof-and-the-web-ui); [templates design](../../templates.md) |
| Requirements | IOF-225, IOF-230, IOF-59 |

## Decision

- The web UI calls a flag's values of the project's flag fields **Flag fields** wherever it shows them: on a flag's page, in a flag template and in Project settings. This replaces the name Details that [an earlier decision](2026-12-18-device-fields-under-fleet-flag-fields-as-details.md) gave them; the rest of it stands, but for the next point.
- Device fields come before Groups under Fleet, since groups are made from them.
- `POST /v1/flags` takes `fields`, and so do `iof flag create --field` and `--no-field`, `iof-client`, the MCP server and the web UI's form. Each value takes the place of the template's of that field, and the template's others stay. `null` leaves the flag with no value the template would give.

## Context

A review of the demo found that nobody could tell that the Details of a flag were the Flag fields of Project settings. It also took two steps to create a flag with a ticket or a team, though a template could give them in one.

## Alternatives

- **Call both Details.** A field is then defined as a detail, while a device's are fields.
- **Values given replace all of a template's.** Someone who gives a ticket would silently lose the team the template sets.
