# Roles: who may do what

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all what an editor is refused |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | [`roles.rs`](../server/iof-server/src/roles.rs), [`teams.rs`](../server/iof-server/src/teams.rs), [`api/fields.rs`](../server/iof-server/src/api/fields.rs) |
| Related | [Projects design](projects.md); [server design](server.md); [web UI design](ui.md); [Rust design](rust-client.md); [webhooks design](webhooks.md); [decision hooks design](decision-hooks.md); [custom fields design](fields.md); [plugins design](plugins.md) |

Approved by Noah Grant's decisions of 2026-12-08. The four roles are a [proposed decision](roles/decisions/2026-12-19-four-access-levels.md), which follows the [requirements decision](../requirements/iof/decisions/2026-12-19-four-access-levels.md).

## Summary

Each operator key has one role in its project, and each person signed in to the web UI one role in each project they have one in: viewer, editor or project admin. A system admin is a project admin in every project and alone manages the server. A role grants a fixed set of permissions, which stay inside the server: a route checks one and a refusal names it, but nobody sets or combines them. An editor changes only the flags they or one of their teams own. A flag's owners are keys, people and teams. Every route of the operator API names the role it needs, and a refusal says what was needed. The change log records which key or person made each change. A connector key keeps its fixed power and has no role. This replaces custom roles and the limits to device groups and to owned flags; sign-in stays as the web UI and [projects](projects.md) designs have it.

## Problem

Three built-in roles, custom roles made of about twenty permissions, a rule against giving out what one does not hold, and two limits on any key or person meant that "what can a developer do here?" took a role and a limit to answer. The limit to groups added a branch to most routes, previews and counts. The requirements ask for four fixed roles (IOF-233, IOF-158 to IOF-160, IOF-171, IOF-172), an editor who changes only the flags it owns (IOF-173, IOF-174), nobody giving more than they hold (IOF-175), flag owners (IOF-176, IOF-177) and teams (IOF-178, IOF-179), every device of a project reached by every caller (IOF-161) and refusals that say why (IOF-162).

## Requirements

### Goals

- IOF-233, IOF-171, IOF-172: one role per project for each key and person, a role being a fixed set of permissions.
- IOF-158, IOF-159, IOF-160: what a viewer, an editor and a project admin may do.
- IOF-161: no limit to groups.
- IOF-173, IOF-174: an editor changes only the flags it owns.
- IOF-175: within a project nobody gives more than project admin, and only a system admin makes a system admin.
- IOF-176 to IOF-179: flag owners and teams.
- IOF-162: a refusal names the permission, role or ownership it needed.
- IOF-193, IOF-231, IOF-239: roles are per project, and system admins manage the server.
- IOF-234: a plugin's grant gives it no more than whoever granted it holds, and never the management of keys, people, teams, webhooks or decision hooks.
- IOF-237, IOF-238, IOF-240: who manages custom field definitions and sets values.

### Non-goals

- **Custom roles**, or finer permissions such as one per flag or per group: four roles answer what anyone may do without combining parts.
- **More than one role** per key or person in a project.
- **Limiting what can be read** to the flags an editor owns.
- **Disabling a person:** IoF has no such action yet. A person with no role owns nothing they can act on.

## Constraints

| Constraint | Source |
|---|---|
| A connector key can't change flags, groups, devices, settings or keys | IOF-301 |
| An editor can't widen what it changes | IOF-173, IOF-175 |
| When IoF can't tell what a caller may do, it refuses | AGENTS.md, "Off is the safe state" |

## Design

### Roles

| Role | JSON | `iof` | Scope | May |
|---|---|---|---|---|
| Viewer | `viewer` | `viewer` | a project | read flags, devices, groups, fields and the change log |
| Editor | `editor` | `editor` | a project | the viewer's, create flags, and change the flags they or one of their teams own |
| Project admin | `project_admin` | `project-admin` | a project | everything in the project: every flag, groups, devices, field definitions and values, templates, standing exclusions, decision hooks, webhooks, people, keys and teams |
| System admin | `"system_admin": true` | `system-admin` | the server | project admin in every project, and projects, plugins, publishers, the install's change log and who is a system admin |

System admin is not a role value: it is a mark on a key or a person, who is listed with the role `project_admin`.

### Permissions

The server checks permissions, each a kind of action. A role grants a fixed set of them:

| Permission | Lets the caller |
|---|---|
| `devices.read` | list and show devices, list groups, and see devices' own settings of a flag |
| `change-log.read` | read the change log |
| `flags.create` | create a flag, also from a [flag template](templates.md), and set the [custom field](fields.md) values of any flag it may change |
| `flags.close` | close and reopen a flag ([lifecycle](lifecycle.md)); closing as kept and reopening also need `flags.set-all` |
| `flags.delete` | [delete a flag made by mistake](lifecycle.md#deleting-for-mistakes-only) |
| `flags.limits` | set a flag's firmware-version and hardware-revision limits |
| `flags.set` | set a flag for a group or a device |
| `flags.set-all` | set a flag for every device, and [unfreeze](freezing.md) one |
| `flags.disable` | disable, enable and [freeze](freezing.md) a flag; enabling one [closed as kept](lifecycle.md#a-closed-flag) also needs `flags.set-all` |
| `flags.retry` | retry a reverted flag |
| `flags.owners` | add and remove a flag's owners |
| `groups.manage` | create a group, set its devices or its match, and set a device's custom field values, which decide the groups defined by fields that hold it |
| `devices.remove` | delete a device |
| `devices.request-report` | ask a device for a full report |
| `keys.manage` | list, make, change and revoke keys |
| `people.manage` | list people and set their access |
| `teams.manage` | make, rename and delete teams and set their members |
| `flag-templates.manage` | make, change and delete [flag templates](templates.md) and require one for every new flag, which set what a new flag starts with whatever the role of whoever creates it |
| `standing-exclusions.manage` | add and remove a project's [standing exclusions](server.md#standing-exclusions), which keep a group's devices off every flag and refuse closing as kept a flag they declare, and let a device out of one's group (IOF-400) |

| Role | Permissions |
|---|---|
| Viewer | `devices.read`, `change-log.read` |
| Editor | the viewer's, `flags.create`, `flags.close`, `flags.delete`, `flags.limits`, `flags.set`, `flags.set-all`, `flags.disable`, `flags.retry`, `flags.owners`, each but `flags.create` only on a flag it owns |
| Project admin | every permission |

No permission manages the install: projects, plugins, publishers, system admins and the install's change log are for system admins alone (IOF-231, IOF-239). A few things need a project admin itself rather than a permission: a project's custom field definitions (IOF-237), its webhooks (IOF-216), its decision hooks (IOF-221), and an import that does more than create flags (IOF-277).

A [plugin](plugins.md) never manages keys, people, teams, webhooks or decision hooks, whatever role its grant gives it (IOF-234): each of those decides who may act or what is told of a change, so a plugin granted project admin would otherwise give itself or another more than it was granted. `keys.manage`, `people.manage` and `teams.manage` are refused to a plugin caller, and so are the project admin's webhook and decision hook routes, with `the plugin "watch" can't manage keys, people, teams, webhooks or decision hooks: no plugin does, whatever its role`.

Every role reads the OpenAPI document, the flags with their settings and owners, the teams and the custom field definitions. Anyone revokes their own key with no permission.

### Editors and owned flags

An editor changes only a flag it owns, itself or through a team: setting it for a group, a device, a percentage or every device, its limits, closing and reopening, freezing and unfreezing, disabling and enabling, retrying, deleting, its field values and attachments, and its owners (IOF-173). On any other flag it changes nothing, so freezing or disabling another team's flag is a project admin's. Reading is not limited. Creating a flag is allowed, and makes the editor an owner. Decision hooks and standing exclusions apply to an editor's changes as to anyone's.

Groups, device field values, standing exclusions, removing a device and asking one for a report reach every flag, so only a project admin does them.

### No escalation

- Only a project admin gives a key or a person a role in a project, and it may give any of the three.
- A role in a project never makes a key or a person a system admin. Only a system admin makes a person a system admin (`PUT /v1/people/{id}/system-admin`), and that is the only way to make another. No key is made a system admin through the API: `iof-server init` on the server makes the first, and `POST /v1/keys` refuses `system_admin` as a field it does not know.
- A system admin key's role can't be changed, only the key revoked. Anyone revokes their own key.

### Flag owners

An owner is a key, a person, a team or a [plugin](plugins.md). A plugin is not a member of a team, and removing one removes its ownership. Whoever creates a flag becomes an owner of it. `flags.owners` adds and removes owners on a flag the caller may change. Adding an owner again changes nothing. A flag may have no owners, and then only project admins change it; flags made before owners existed start with none. A revoked key that owns a flag stays listed and can't act. A connector key can't be an owner.

### Teams

A team has an ID, a name no other team of its project has, an optional **provider group** and members, which are keys and people. A member of an owner team counts as an owner of the flag. The change log records the key or person who acted, never a team. Managing teams is a project admin's, since joining a team widens what a member owns.

A key or person is in a team **by hand**, **from the provider**, or both. `PUT /v1/teams/{id}/members` replaces those added by hand. At each sign-in, a person joins every team whose provider group is among the groups of the `groups_claim`, and leaves, unless added by hand, every team whose provider group is not. Without a `groups_claim`, nobody joins this way. `PUT /v1/teams/{id}` keeps the provider group when the body leaves `provider_group` out, removes it when it is `null` and replaces it otherwise, so a rename alone unlinks nobody. Changing a team's provider group removes at once the members the old one gave. This does not depend on whether the person's role comes from the provider or from IoF.

A team can't be deleted while it is some flag's only owner; the refusal names those flags. Otherwise deleting it removes its ownership too.

### Storage

| Table or column | Holds |
|---|---|
| `api_keys.role`, `person_access.role` | `viewer`, `editor` or `project_admin`, or NULL for none |
| `api_keys.system_admin`, `people.system_admin` | 0 or 1: a system admin key, or a person who is a system admin |
| `teams` | ID (never reused), name, provider group, when made |
| `team_members` | team, kind (`key` or `person`), ID, `by_hand`, `from_provider`; a row has at least one of the two |
| `flag_owners` | flag, kind (`key`, `person`, `team` or `plugin`), ID. Deleting the flag deletes its rows |

Each request reads the caller's role with the key or session, so a change applies at once and there is nothing to invalidate. A role name the server does not know grants nothing.

Migration `0043` (SQLite) and `0030` (PostgreSQL) give each key, person's access and plugin grant a role from its old role and limits: one limited to groups becomes a viewer, `admin` with no limit a project admin, `admin` limited to its own flags an editor, `operator` an editor, `viewer` and any custom role a viewer; one with no role keeps none. The `install_admin` columns become `system_admin`. The `roles` table and the `groups` and `own_flags` columns are dropped. Migration `0045` (SQLite) and `0032` (PostgreSQL) then rename `level` to `role` and `member` to `editor` in each ([decision](roles/decisions/2026-12-22-roles-and-editors.md)).

### Each route

A route first fixes the project of the call and the caller's role in it, as the [projects design](projects.md) says. It then checks the role or permission, then, for a change to a flag by an editor, that the flag exists and that the editor owns it. The first is decided before IoF reads what the request names. Flags are readable whatever the role, so a 404 for a missing flag tells a caller nothing new.

**Role** is the least role the route needs; a system admin passes every check a project admin does. "Owned" means an editor needs ownership of the flag, and a project admin does not.

| Route | Role | Permission |
|---|---|---|
| `GET /v1/projects`, `GET /v1/project` | any role | — |
| `POST /v1/projects`, `PUT /v1/projects/{name}/name`, `GET /v1/install/change-log`, `PUT /v1/people/{id}/system-admin` | system admin | — |
| `GET`, `POST /v1/plugins`, `GET`, `DELETE /v1/plugins/{name}`, `PUT /v1/plugins/{name}/enabled`, `PUT /v1/plugins/{name}/grant`, `PUT /v1/plugins/{name}/limits`, `PUT /v1/plugins/{name}/settings`, `POST /v1/plugins/{name}/upgrade` | system admin (IOF-239) | — |
| `GET`, `POST /v1/publishers`, `DELETE /v1/publishers/{name}` | system admin (IOF-311) | — |
| `POST /v1/plugins/{name}/actions/{action}` | what the action [declares](plugins.md#actions): `reading` a viewer, `setting_a_flag` an editor, on a flag it owns, `managing_groups` a project admin | as the action declares |
| `GET /v1/plugin-actions` | any role (IOF-393): the web UI shows anyone with a role each plugin's [place](ui.md#a-plugins-place) that offers them an action | — |
| `GET /v1/plugin-attachments` | any role (IOF-403): the web UI shows each plugin's attachments on a flag's page and in a template's form | — |
| `GET /v1/openapi.json`, `/v1/flags`, `/v1/flags/{name}`, `/v1/teams` | any role | device settings and counts of devices need `devices.read`, and the last change `change-log.read` |
| `GET /v1/flags/{name}/status`, `GET /v1/stale-flags` | viewer | `devices.read` |
| `GET /v1/groups`, `GET /v1/groups/{group}/devices`, `GET /v1/devices`, `/v1/devices/{id}` | viewer | `devices.read` |
| `GET /v1/fields` | any role | — |
| `POST /v1/fields`, `DELETE /v1/fields/{on}/{name}`, `PATCH /v1/fields/{on}/{name}`, `POST /v1/fields/{on}/{name}/preview` | project admin (IOF-237) | — |
| `GET /v1/change-log` | viewer | `change-log.read` |
| `POST /v1/flags`, `POST /v1/flag-batches` | editor | `flags.create` |
| `GET /v1/flag-templates`, `/v1/flag-templates/{name}`, `GET /v1/flag-template-requirement` | any role | — |
| `POST /v1/flag-templates/{name}/preview` | editor | `flags.create` |
| `POST /v1/flag-templates`, `PUT`, `DELETE /v1/flag-templates/{name}`, `PUT /v1/flag-template-requirement` | project admin (IOF-359) | `flag-templates.manage` |
| `PUT`, `DELETE /v1/flag-templates/{name}/attachments/{plugin}/{attachment}` | project admin (IOF-403), as for the rest of the template | `flag-templates.manage` |
| `GET /v1/standing-exclusions` | any role; counts of devices and flags need `devices.read` | — |
| `PUT`, `DELETE /v1/standing-exclusions/{group}`, `POST /v1/standing-exclusions/{group}/preview` | project admin (IOF-400) | `standing-exclusions.manage` |
| `DELETE /v1/flags/{name}` | editor, owned | `flags.delete` |
| `PUT /v1/flags/{name}/state` | editor, owned | `flags.close`; also `flags.set-all` to close as kept or reopen |
| `PUT /v1/flags/{name}/fields` | editor, owned | `flags.create` |
| `PUT`, `DELETE /v1/flags/{name}/attachments/{plugin}/{attachment}` | editor, owned (IOF-403), as for the flag's field values | `flags.create` |
| `PUT /v1/flags/{name}/limits` | editor, owned | `flags.limits` |
| `POST /v1/flag-limits/narrowing`, `POST /v1/flag-limits/narrowing/preview` | editor, owning every flag chosen; otherwise refused whole, naming the others (IOF-372) | `flags.limits` |
| `PUT /v1/flags/{name}/settings/all` | editor, owned | `flags.set-all` |
| `POST /v1/flag-settings`, `POST /v1/flag-settings/preview` | editor, owning every flag chosen; otherwise refused whole, naming the others (IOF-390) | what the target needs: `flags.set` for a group or device, `flags.set-all` for all devices |
| `PUT /v1/flags/{name}/settings/groups/{group}`, `PUT /v1/flags/{name}/settings/devices/{device}` | editor, owned | `flags.set` |
| `PUT`, `DELETE /v1/flags/{name}/disable` | editor, owned | `flags.disable`; also `flags.set-all` to enable one closed as kept |
| `POST /v1/flags/{name}/preview` | what the previewed change needs | as the change |
| `POST /v1/flags/{name}/retries` | editor, owned | `flags.retry` |
| `PUT`, `DELETE /v1/flags/{name}/owners/{kind}/{id}` | editor, owned | `flags.owners` |
| `POST /v1/groups`, `DELETE /v1/groups/{group}`, `PUT`, `PATCH /v1/groups/{group}/devices`, `PUT /v1/groups/{group}/match` | project admin (IOF-6, IOF-367) | `groups.manage`; a list or match that lets a device out of a [standing exclusion](server.md#standing-exclusions)'s group also `standing-exclusions.manage` (IOF-400) |
| `PUT /v1/devices/{id}/fields` | project admin (IOF-238) | `groups.manage`, and `standing-exclusions.manage` for values that let the device out of a standing exclusion's group (IOF-400) |
| `DELETE /v1/devices/{id}` | project admin (IOF-95) | `devices.remove` |
| `POST /v1/devices/{id}/report-requests` | project admin | `devices.request-report` |
| `POST /v1/import`, `POST /v1/import/preview`, `POST /v1/import/preview/counts` | project admin (IOF-277); an editor for a file that only creates flags | what each change the [file](import.md) makes needs; `devices.read` too for a file that says what a group holds, a value of a device or a device's setting |
| `GET /v1/export` | viewer | `devices.read` |
| `GET /v1/keys`, `POST /v1/keys`, `PUT /v1/keys/{id}/access` | project admin | `keys.manage` |
| `DELETE /v1/keys/{id}` | project admin; any role for its own key | `keys.manage`; none for its own key |
| `GET /v1/people`, `PUT /v1/people/{id}/access` | project admin | `people.manage` |
| `POST /v1/teams`, `PUT`, `DELETE /v1/teams/{id}`, `PUT /v1/teams/{id}/members` | project admin | `teams.manage` |
| `GET`, `POST /v1/decision-hooks`, `PUT`, `DELETE /v1/decision-hooks/{id}` | project admin (IOF-221, IOF-240) | — |
| `GET`, `POST /v1/webhooks`, `PUT`, `DELETE /v1/webhooks/{id}`, `GET /v1/webhooks/{id}/deliveries` | project admin (IOF-216, IOF-240) | — |

A connector key is refused on every route here (IOF-301), and an operator key on the check-in call.

Request and answer bodies are in the OpenAPI document, `server/iof-server/openapi.json`. A key is made with `{"name", "kind": "operator", "role"}`, or `{"name", "kind": "connector"}` with no role; `PUT /v1/keys/{id}/access` and `PUT /v1/people/{id}/access` take `{"role"}`. `GET /v1/keys` and `GET /v1/people` give each one's `role`, or `null`, and `"system_admin": true` for a system admin, who is listed with the role `project_admin`; `GET /v1/keys` gives each key's `last_used_at` too, and both take `id` for one by its ID. A key's last use is noted once its key is checked, at most once a minute for each key: a call its role then refuses with 403 is a use, and one refused with 401 is not. Each server holds in memory when it last tried to note each key's use, set before it writes so that a write that fails is tried again only after the minute, and so that calls at once write once between them; where another copy of the server noted the use within the minute, that copy's time is held instead, but never a time after the server's own clock. A call within the minute writes nothing. `GET /v1/flags` gives each flag its `owners` and whether the caller `owned` it. The change log has `add_owner`, `remove_owner`, `create_team`, `edit_team`, `delete_team` and `set_team_members`; `create_key`, `set_key_access` and `set_person_access` carry the `role`. The [webhooks design's](webhooks.md) `create_webhook`, `edit_webhook` and `delete_webhook`, and the [decision hooks design's](decision-hooks.md) `create_decision_hook`, `edit_decision_hook`, `delete_decision_hook`, `deny_change` and `hook_unanswered`, are there too. The [custom fields design](fields.md), the [import design](import.md) and the [templates design](templates.md) name their own. An entry that gives a key, person, team or owner by its ID also gives its `name` at the time ([decision](ui/decisions/2026-12-13-change-log-names.md)).

A plugin calls these routes in the server's process with the role of its grant, in each project the grant names. It is never a system admin and never holds a key. See the [plugins design](plugins.md).

### Refusals

A key that is missing, unknown or revoked gets 401. Any other refusal for what the caller may do is 403 with a sentence that names what was needed and what the caller has (IOF-162):

- `this needs the permission flags.disable, and the key "bob" is a viewer`
- `this needs the permission flags.set, and the key "old" has no role: a project admin gives it one`
- `this needs a project admin, and the key "bob" is an editor`
- `this needs ownership of the flag "dark-mode", and the key "bob" is an editor, who changes only the flags they or their teams own`
- `this needs a system admin, and the key "bob" is not one`
- `a connector key reaches only the check-in call`
- `this needs access to the project "lab", and the key "bob" belongs to the project "default"`

Deleting a team in use is 409.

### Keys, people and sign-in

An operator key is made with a role; a connector key with none. `iof-server init` makes a system admin key, and refuses while a live one exists. No other key is made a system admin: a system admin makes a person one instead.

An `[[oidc.map]]` entry is `{provider_group, role, project}`, where `role` is `viewer`, `editor` or `project_admin`. The rest of sign-in is as the [web UI design](ui.md) has it, in each project: with `access_from = provider` each sign-in takes the first entry whose provider group the person is in, and a project admin setting a person's role makes it `iof`.

### In `iof-client` and `iof`

`iof-client` has a method for each route above. The commands:

| Command | Does |
|---|---|
| `iof key create <name> <viewer\|editor\|project-admin\|connector>` | makes a key of that role, or a connector key |
| `iof key set <id> <role>`, `iof person set <id> <role>` | change a key's or a person's role: `viewer`, `editor` or `project-admin` |
| `iof system-admin add <id>`, `iof system-admin remove <id> --yes` | make a person a system admin, or no longer one |
| `iof flag own <flag> <key\|person\|team> <id>`, `iof flag disown ...` | a flag's owners |
| `iof team list`, `new <name>`, `edit <id> <name>`, `set <id> --key <id> --person <id>`, `remove <id> --yes` | teams; `new` and `edit` take `--provider-group`. `edit` keeps the link unless given that or `--no-provider-group` |

### In the web UI

The Teams and Access pages list and change teams and the role of keys and people, and the Flags page shows each flag's owners and changes them. The Access page shows each person's role in the project and offers only the four: viewer, editor, project admin and, to a system admin, system admin. Each change is reviewed and then confirmed, and goes through the API as the person, so it is checked and logged like any other. A page offers only the forms the person's role allows, and on a flag they don't own an editor is offered no change; the API checks again.

## Alternatives considered

- **Keep custom roles beside the roles:** a project could name a set of permissions for a script that only retries, but every refusal, page and key list would have to explain a role the server does not know. See the [requirements decision](../requirements/iof/decisions/2026-12-19-four-access-levels.md).
- **Keep the limit to device groups:** a team could change only its devices, but a flag's limits, a freeze and an all-devices setting reach past any group, so the limit refused most changes to the callers it was for and added a branch to every route.
- **Roles as rows in a table:** one lookup path, but a migration or a stray write could then change what a project admin may do. As code they can't drift.
- **An editor who also can't read others' flags:** a developer could not see what else is on for a device, which is what they need when debugging.
- **Teams taken from the identity provider only:** keys could not be members, and a server without single sign-on would have no teams.

## Failure modes and risks

| Failure | Effect | Handling |
|---|---|---|
| The last system admin is demoted or revoked | Nobody manages the install, and a project with no project admin of its own can't manage its keys or teams | `iof-server init` on the server host makes a new one |
| A flag's last owner is removed or revoked | Only project admins change it | One of them adds an owner |
| A key or person is given a lower role | It loses what the role granted at once | The change log records the new role; give it back |
| Someone leaves a provider group | They keep the team, and the flags it owns, until their next sign-in or the session ends | A project admin can lower their role at once |
| An upgrade lowers a limited caller to viewer | It can no longer change what it could | A project admin gives it a role; nothing it had is widened |

## Security

An editor can't change a flag it does not own, manage groups, device values, standing exclusions, keys, people or teams. Nobody gives system admin through a role. `teams.manage` is a project admin's, since joining a team widens what an editor owns. A team's link trusts the identity provider's groups claim, as role mapping already does. A stolen project admin key controls its project; a stolen editor key changes only the flags it owns. `flag-templates.manage` reaches further than its name: what a [template](templates.md#security) sets is applied for whoever creates a flag from it.

## Validation

- A table-driven API test calls every route with each role, a system admin and a connector key, and checks that each is allowed exactly what this design gives it and refused the rest, naming what was needed (IOF-233, IOF-158 to IOF-162, IOF-301).
- API tests of an editor on a flag it owns directly, one it owns through a team, and one it does not (IOF-173 to IOF-178).
- API tests that no role makes a key or person a system admin, and that a change of role applies at the next request (IOF-172, IOF-175).
- Sign-in tests of provider-group membership and of `[[oidc.map]]` roles (IOF-164, IOF-179).
- API tests of each custom field route with each role (IOF-237, IOF-238, IOF-240).
- Migration tests of each old role and limit to its role.
- Client, CLI and web UI tests of each action.

## Rollout and back-out

The migration gives each key, person and plugin grant a role, never more than it could do before: a caller limited to groups becomes a viewer and an `operator` an editor. Backing out is as the [custom fields design](fields.md) says.

## Open questions

None.

## References

- [IoF requirements](../requirements/iof.md)
- [Requirements decision: four access levels](../requirements/iof/decisions/2026-12-19-four-access-levels.md)
- [Projects design](projects.md)
- [Web UI design](ui.md)
- [Server design](server.md)
- [Custom fields design](fields.md)
