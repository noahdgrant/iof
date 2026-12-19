# Flag templates: what a new flag starts with

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all what using a template needs and what a hook is asked |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | [`api/templates.rs`](../server/iof-server/src/api/templates.rs), [`0027_flag_templates.sql`](../server/iof-server/migrations/0027_flag_templates.sql); the web UI's in `web/src/templates` |
| Related | [Server design](server.md); [roles design](roles.md); [decision hooks design](decision-hooks.md); [custom fields design](fields.md); [MCP server design](mcp.md) |

## Summary

A project's admins make **flag templates**, and `POST /v1/flags` creates a flag from one. The flag has the template's description, limits, owners, field values and settings from the transaction that creates it, and then changes as any flag does. Creating from one needs only `flags.create`. A template that turns the flag on for any device goes to the decision hooks first, and a denial makes no flag. Each flag records the template it came from, and changing a template changes no flag, but the web UI offers a change that only turns flags off to the open flags made from it. A project's admins can require that every new flag comes from one, which the API, `iof`, the MCP server and an [import](import.md) all keep to.

## Requirements

- IOF-353: a project's admins make, change, read and delete templates.
- IOF-354, IOF-355: a flag is created with what its template gives, copied and not linked.
- IOF-356: the flag records its template, and decision hooks are told it.
- IOF-357: decision hooks are asked before a template turns a flag on.
- IOF-358, IOF-359: who may use and who may manage a template, and what the change log records.
- IOF-360: a project requires a template for every new flag.
- IOF-361: an [import](import.md) names a template for each flag it creates, and an export names each flag's and carries the templates and the requirement ([import design](import.md#templates-and-the-requirement)).
- IOF-362: templates, creating a flag from one and the requirement through the API, `iof`, the web UI and the MCP server.
- IOF-368 to IOF-370, IOF-373: limits given when creating a flag narrow the template's, and a result that leaves the flag nowhere to run is refused.
- IOF-392: a template change that only turns flags off, offered to the open flags made from the template.
- IOF-403: a template carries plugins' attachments, which a flag made from it copies.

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
| `attachments` | a list of `{plugin, name, value}`, each a plugin's [attachment](plugins.md#attachments), at most one of each |

A template can name only what the project has: its groups, flag fields and owners. A body with a part a template does not have is refused, so that a misspelt one is not left out without a word. `PUT` replaces the whole template, its attachments too, and `PUT` or `DELETE /v1/flag-templates/{name}/attachments/{plugin}/{attachment}` sets or removes one alone. Saving an attachment holds it to its plugin's schema and asks the plugin to check it, where the plugin is on in the project, and refuses the save with the plugin's reason; a plugin that is off or has failed is not asked. One the template already has, unchanged, is held only to its schema, where its plugin still declares it, so a template whose plugin lost the grant or would refuse it now is still saved with it as it was ([decision](templates/decisions/2026-12-18-templates-carry-attachments.md)). A template shows `attachments` always, each with its plugin's title and whether the plugin is on. A template is not renamed.

### Creating a flag from one

`POST /v1/flags` takes `name`, `template`, to take the place of the template's, `description`, and `limits`. In one transaction it writes the flag, records the template's name on it, and writes the limits, owners, field values, settings and attachments. The attachments are copied as the template has them, with no check, so creating a flag never fails because a plugin is off. The caller becomes an owner beside the template's. It answers the flag as `GET /v1/flags/{name}` has it.

The `limits` given [narrow](server.md#narrowing-limits) the template's: the flag may run only where both allow, so a creator can tighten what a template gives and never widen it (IOF-369). Limits that would leave the flag no firmware version or no hardware revision are refused with 409, naming the flag and which is empty, before any hook is asked (IOF-370). The request has no other way to change what the template gives: the flag changes as usual once it exists.

A group, field or owner a template names can be removed after the template is written. Creating from the template is then refused with 409, which names the template and what is gone. No part is dropped, since the flag would be missing a restriction an admin chose. The admin sets the template again.

### Who may

| Action | Needs | Limited to groups | Limited to own flags |
|---|---|---|---|
| List and read templates | any role | Sees the settings of its own groups only | — |
| Make, change and delete templates, and require one | `flag-templates.manage` | Refused (IOF-359) | Refused: a template reaches every flag made from it |
| Create a flag from one | `flags.create` | Refused a template with an all-devices setting or a group outside its own (IOF-358) | Allowed |

Using a template needs no permission for what it sets, since an admin chose it (IOF-358). Managing one is not covered by that: it needs `flag-templates.manage` (see [Security](#security)).

### Decision hooks

Each setting of the template that turns devices on is [put to the hooks](decision-hooks.md) as the `flag.setting_set` question it would be on a new flag, with `template` in its data, before the flag exists (IOF-357). One denial makes no flag. `off` and `0%` turn nothing on, so no question is asked of them, and a template with no other setting is not asked about (IOF-224). The creator is checked again after the hooks decide, and a template changed or deleted meanwhile refuses the creation with 409.

The limits, owners, field values and attachments are asked about in no question of their own; each question carries the attachments the flag would get. Every later question about the flag carries `template` too, and its attachments, so a hook can hold the flag to its template's rules for as long as it lives (IOF-356).

### What is recorded

The change log has `create_flag_template` and `set_flag_template`, each with the whole template, and `delete_flag_template` with its name. The `create_flag` entry of a flag from a template has `template`, the flag's description and everything the template gave, with `limits` as the flag got them after narrowing (IOF-359, IOF-369). No separate `set_setting` or `add_owner` entry is made for what was given, so a [webhook](webhooks.md) hears one `flag.created`.

A flag keeps the template's name after the template changes or goes. A template deleted and made again under the same name is not told apart from the first.

### A change applied to the flags made from it

Changing a template changes no flag made from it: the flag has a copy of what the template gave, and its team may have changed that since. A change that only turns flags off is the exception a person can choose, once it is saved ([decision](templates/decisions/2026-12-17-apply-a-change-that-only-turns-flags-off.md), IOF-392). The web UI compares the template as the form started from it with what was saved. When every setting that changed, for all devices or a group, became `off`, and the limits are as they were or changed and still name something, it offers to apply that to each open flag made from the template, chosen as `{"template": "<name>", "state": "active"}`:

- each setting set off, through [`POST /v1/flag-settings`](server.md#setting-many-flags) with `skip_set`, so that a flag with its own setting for that target, whatever it is, keeps it;
- the limits, through [`POST /v1/flag-limits/narrowing`](server.md#narrowing-limits) by the template's new limits, which narrows only, so a flag already narrower is not changed.

The offer reads both previews first and shows each setting with the flags it changes and those it skips, each with its own setting, the flags whose limits it narrows, and how many flags change and how many devices that turns off, counting a device once for each flag. Nothing is applied until the person confirms, and a change that would turn any device on is refused there. A setting that became on, a percentage or none, or limits removed, could turn devices on, so no offer is made: those flags are changed one at a time as before. The description, owners, field values and attachments are not applied. Each part is its own change, logged as `set_settings` or `narrow_limits`, and the parts are made one after another, settings first: a refusal of one leaves those before it made, and says so. With no open flag made from the template, or none it would change or skip, no offer is shown.

### Storage

| Table or column | Holds |
|---|---|
| `flag_templates` | project, name, the template as JSON, when made |
| `flags.template` | the name of the template the flag was created from, or NULL |
| `projects.templates_required` | 1 when the project requires every new flag to be created from a template, else 0 |

### Requiring a template

`GET /v1/flag-template-requirement` answers `{"required": false}` to any role, and `PUT` with `{"required": true}` or `false` sets it. A new project does not require one, so a project works as before until its admins turn it on. Setting it takes `flag-templates.manage` and is refused to a caller limited to groups or to owned flags, as managing a template is (IOF-359): it decides what every later flag starts with.

With it on, `POST /v1/flags` with no `template` is refused with 400, which is the one place the API, `iof` and the MCP server create a flag; an [import](import.md#a-flag-in-a-file) keeps to it in its own comparison. Two refusals keep it from meaning nothing:

- It can't be turned on while the project has no template: 409.
- The project's last template can't be deleted while it is on: 409, and the template stays. Replacing it is allowed.

The two checks read each other's rows, so each takes the project's row first, as an update that changes nothing. Turning it on and deleting the last template at once, in two transactions, then can't both pass: the second reads what the first left.

Saying the setting it already has changes nothing and writes no log entry. A change is logged as `set_flag_template_requirement` with `required`.

### What a new flag would turn on

`POST /v1/flag-templates/{name}/preview` with `{"flag": "<name>"}`, and the `limits` the flag would be given, counts the devices a flag of that name, created from the template, would turn on at their next check-in, as `POST /v1/flags/{name}/preview` counts a change: `{"effect": {...}}`, with no effect for a caller that may not read devices, and among the devices it reaches for one limited to groups. The flag's name is needed, since a percentage picks devices by it. It takes `flags.create`, refuses what creating the flag would refuse before the hooks are asked, asks no hook and writes nothing ([decision](templates/decisions/2026-12-15-templates-in-the-web-ui.md)).

### The web UI

`/flag-templates` lists each template and what it gives a new flag, and says whether the project requires one. The rail shows it to a caller with `flag-templates.manage` limited neither to groups nor to owned flags, who makes, changes and deletes templates there. The requirement is set on the project settings page, `/project-settings`, to which the templates page links ([decision](ui/decisions/2026-12-15-project-settings-page.md)). A template's form gives the flags made from it their details: each flag field the project has, a list of its choices or a box of text, one left empty having no value, or where the fields are defined when the project has none. A template is changed in a form that starts from all it has, since saving replaces it whole: its attachments are a section each under the plugin's title, after its details, made from the schema, and one whose plugin is off is kept as it is or removed, and a saved change that only turns flags off is then offered to the open flags made from it ([above](#a-change-applied-to-the-flags-made-from-it)). The requirement's form says before it is sent when it can't be turned on for want of a template, and a template's deletion when it is the last one while the requirement is on.

The new-flag form offers the project's templates, and only them while the project requires one. It takes the flag's limits, a row for each firmware version or range and one for each hardware revision, with Add firmware and Add hardware revision, which narrow a chosen template's (IOF-373). A template chosen shows what it gives and, once the flag is named, how many devices the flag turns on with those limits, from the preview above, and that decision hooks are asked when the template turns any device on. A hook's refusal is shown in the form. A flag's page names the template it came from.

### `iof`, `iof-client` and MCP

`iof template list`, `show`, `new`, `set` and `remove`, `iof template requirement` to show the requirement, `require` and `unrequire` to set it, and `iof flag new <name> --template <template>`, which `iof flag create` also names. `iof flag new` takes `--firmware`, `--firmware-range` and `--hardware` as `iof flag limit` does, and `iof-client`'s `create_flag_with` the same limits (IOF-373). `set` replaces the whole template but its attachments, which it keeps, so with no part given it asks for `--yes`, as `remove` does. `iof template attach <template> <plugin> <attachment>` takes the attachment's properties as options, and `detach` removes one. The MCP server's tools come from the OpenAPI document ([MCP server design](mcp.md)).

## Security

A template is applied with nobody's permission for its settings but the admin's who wrote it. `flag-templates.manage` is therefore worth as much as the permissions for what a template can set: whoever holds it and `flags.create` can make a flag that is on for every device, or owned by a team, without `flags.set-all` or `flags.owners`. Only the `admin` role holds it among the built-in roles. A custom role given it should be trusted that far. Decision hooks are still asked, and the change log names who wrote the template and who used it.

## Alternatives considered

See the [requirements decision](../requirements/iof/decisions/2026-12-14-flag-templates.md) for a plugin and for a lasting rule, and [keeping a template as one document](templates/decisions/2026-12-14-check-again-at-use.md) for how a template is kept.

## Validation

`server/iof-server/tests/flag_templates.rs` drives the API with a test decision hook, on SQLite and, where a server is given, PostgreSQL. `tests/ui/test_web_templates.py` and `tests/ui/test_web_project_settings.py` drive each action of the web UI to its change log entry, a template change applied to the flags made from it among them. `iof` and `iof-client` have tests of each command and method.
