# Flag templates: what a new flag starts with

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all what using a template needs and what a hook is asked |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | [`api/templates.rs`](../server/iof-server/src/api/templates.rs), [`0027_flag_templates.sql`](../server/iof-server/migrations/0027_flag_templates.sql) |
| Related | [Server design](server.md); [roles design](roles.md); [decision hooks design](decision-hooks.md); [custom fields design](fields.md); [MCP server design](mcp.md) |

## Summary

A project's admins make **flag templates**, and `POST /v1/flags` creates a flag from one. The flag has the template's description, limits, owners, field values and settings from the transaction that creates it, and then changes as any flag does. Creating from one needs only `flags.create`. A template that turns the flag on for any device goes to the decision hooks first, and a denial makes no flag. Each flag records the template it came from.

## Requirements

- IOF-353: a project's admins make, change, read and delete templates.
- IOF-354, IOF-355: a flag is created with what its template gives, copied and not linked.
- IOF-356: the flag records its template, and decision hooks are told it.
- IOF-357: decision hooks are asked before a template turns a flag on.
- IOF-358, IOF-359: who may use and who may manage a template, and what the change log records.

Not designed here yet: requiring a template (IOF-360), templates in an [import or export](import.md) (IOF-361), and templates in the web UI (the rest of IOF-362).

## Design

### A template

A template has a name, unique in its project, and these parts, each optional:

| Part | As |
|---|---|
| `description` | a flag's description |
| `limits` | what `PUT /v1/flags/{name}/limits` takes |
| `owners` | a list of `{kind, id}`: a key, person, team or plugin |
| `fields` | the values of flag [fields](fields.md) |
| `settings` | `all_devices`, and `groups` by name, each `on`, `off` or a percentage. Nothing for a single device |

A template can name only what the project has: its groups, flag fields and owners. A body with a part a template does not have is refused, so that a misspelt one is not left out without a word. `PUT` replaces the whole template. A template is not renamed.

### Creating a flag from one

`POST /v1/flags` takes `name`, `template` and, to take the place of the template's, `description`. In one transaction it writes the flag, records the template's name on it, and writes the limits, owners, field values and settings. The caller becomes an owner beside the template's. It answers the flag as `GET /v1/flags/{name}` has it.

The request has no other way to change what the template gives: the flag changes as usual once it exists.

A group, field or owner a template names can be removed after the template is written. Creating from the template is then refused with 409, which names the template and what is gone. No part is dropped, since the flag would be missing a restriction an admin chose. The admin sets the template again.

### Who may

| Action | Needs | Limited to groups | Limited to own flags |
|---|---|---|---|
| List and read templates | any role | Sees the settings of its own groups only | — |
| Make, change and delete templates | `flag-templates.manage` | Refused (IOF-359) | Refused: a template reaches every flag made from it |
| Create a flag from one | `flags.create` | Refused a template with an all-devices setting or a group outside its own (IOF-358) | Allowed |

Using a template needs no permission for what it sets, since an admin chose it (IOF-358). Managing one is not covered by that: it needs `flag-templates.manage` (see [Security](#security)).

### Decision hooks

Each setting of the template that turns devices on is [put to the hooks](decision-hooks.md) as the `flag.setting_set` question it would be on a new flag, with `template` in its data, before the flag exists (IOF-357). One denial makes no flag. `off` and `0%` turn nothing on, so no question is asked of them, and a template with no other setting is not asked about (IOF-224). The creator is checked again after the hooks decide, and a template changed or deleted meanwhile refuses the creation with 409.

The limits, owners and field values are asked about in no question of their own. Every later question about the flag carries `template` too, so a hook can hold the flag to its template's rules for as long as it lives (IOF-356).

### What is recorded

The change log has `create_flag_template` and `set_flag_template`, each with the whole template, and `delete_flag_template` with its name. The `create_flag` entry of a flag from a template has `template`, the flag's description and everything the template gave (IOF-359). No separate `set_setting` or `add_owner` entry is made for what was given, so a [webhook](webhooks.md) hears one `flag.created`.

A flag keeps the template's name after the template changes or goes. A template deleted and made again under the same name is not told apart from the first.

### Storage

| Table or column | Holds |
|---|---|
| `flag_templates` | project, name, the template as JSON, when made |
| `flags.template` | the name of the template the flag was created from, or NULL |

### `iof`, `iof-client` and MCP

`iof template list`, `show`, `new`, `set` and `remove`, and `iof flag new <name> --template <template>`, which `iof flag create` also names. `set` replaces the whole template, so with no part given it asks for `--yes`, as `remove` does. The MCP server's tools come from the OpenAPI document ([MCP server design](mcp.md)).

## Security

A template is applied with nobody's permission for its settings but the admin's who wrote it. `flag-templates.manage` is therefore worth as much as the permissions for what a template can set: whoever holds it and `flags.create` can make a flag that is on for every device, or owned by a team, without `flags.set-all` or `flags.owners`. Only the `admin` role holds it among the built-in roles. A custom role given it should be trusted that far. Decision hooks are still asked, and the change log names who wrote the template and who used it.

## Alternatives considered

See the [requirements decision](../requirements/iof/decisions/2026-12-14-flag-templates.md) for a plugin and for a lasting rule, and [keeping a template as one document](templates/decisions/2026-12-14-check-again-at-use.md) for how a template is kept.

## Validation

`server/iof-server/tests/flag_templates.rs` drives the API with a test decision hook, on SQLite and, where a server is given, PostgreSQL. `iof` and `iof-client` have tests of each command and method.
