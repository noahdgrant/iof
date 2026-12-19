# Roles: who may do what, for which devices and on which flags

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all what each limit is refused |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | [`roles.rs`](../server/iof-server/src/roles.rs), [`teams.rs`](../server/iof-server/src/teams.rs), [`api/fields.rs`](../server/iof-server/src/api/fields.rs) |
| Related | [Projects design](projects.md); [server design](server.md); [web UI design](ui.md); [Rust design](rust-client.md); [webhooks design](webhooks.md); [decision hooks design](decision-hooks.md); [custom fields design](fields.md); [plugins design](plugins.md) |

Approved by Noah Grant's decisions of 2026-12-08.

## Summary

Each operator key has one role in its project, and each person signed in to the web UI one role in each project they have one in; a role is a named set of permissions. Install admins have the admin role in every project and alone manage the install. Viewer, operator and admin are built in; admins make others. Two limits narrow a key or person further: to some device groups, and to the flags it owns. A flag's owners are keys, people and teams. Every route of the operator API names what it needs and what each limit does there, and a refusal says what was needed. The change log records which key or person made each change. A connector key keeps its fixed power and has no role. This replaces version 1.4; sign-in stays as the web UI and [projects](projects.md) designs have it.

## Problem

Three fixed roles can't express "this developer rolls out their own flags and no others" or "this script only retries". The requirements ask for roles made of permissions, held per project (IOF-233, IOF-171, IOF-172), a limit to owned flags (IOF-173, IOF-174), no escalation (IOF-175), flag owners (IOF-176, IOF-177) and teams (IOF-178, IOF-179), keeping the group limit (IOF-161) and refusals that say why (IOF-162).

## Requirements

### Goals

- IOF-233, IOF-171, IOF-172: one role per project for each key and person, a role being a set of permissions, with custom roles.
- IOF-158, IOF-159, IOF-160: the built-in roles keep the powers they had.
- IOF-161, IOF-173, IOF-174: the group limit and the flag limit, alone and together.
- IOF-175: nobody gives out what they do not hold.
- IOF-176 to IOF-179: flag owners and teams.
- IOF-162: a refusal names the permission, group or ownership it needed.
- IOF-193, IOF-231, IOF-239: roles are per project, and install admins manage the install.
- IOF-237, IOF-238, IOF-240: who manages custom field definitions and sets values.

### Non-goals

- **Finer permissions**, such as one per flag or per group: the two limits cover which devices and which flags.
- **More than one role** per key or person in a project.
- **Limiting what can be read** by the flag limit.
- **Disabling a person:** IoF has no such action yet. A person with no role owns nothing they can act on.

## Constraints

| Constraint | Source |
|---|---|
| A connector key can't change flags, groups, devices, settings or keys | IOF-120 |
| A limited key or person can't widen its own reach | IOF-161, IOF-175 |
| When IoF can't tell what a caller may do, it refuses | AGENTS.md, "Off is the safe state" |

## Design

### Permissions and roles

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
| `roles.manage` | make, edit and delete custom roles |
| `teams.manage` | make, rename and delete teams and set their members |
| `flag-templates.manage` | make, change and delete [flag templates](templates.md) and require one for every new flag, which set what a new flag starts with whatever the permissions of whoever creates it |
| `standing-exclusions.manage` | add and remove a project's [standing exclusions](server.md#standing-exclusions), which keep a group's devices off every flag and refuse closing as kept a flag they declare, and let a device out of one's group (IOF-400) |

No permission manages the install: projects, install admins and the install's change log are for install admins alone (IOF-171, IOF-239). A stored role that holds a permission an earlier version had grants nothing by it.

The built-in roles are the server's own and can't be edited or deleted:

| Role | Permissions |
|---|---|
| `viewer` | `devices.read`, `change-log.read` |
| `operator` | the viewer's, `flags.create`, `flags.close`, `flags.delete`, `flags.limits`, `flags.set`, `flags.set-all`, `flags.disable`, `flags.retry`, `flags.owners`, `groups.manage`, `devices.remove`, `devices.request-report` |
| `admin` | every permission |

Managing a project's custom field definitions is no permission: it needs the built-in `admin` role itself, which install admins have in every project (IOF-237). A custom role never does it, whatever it holds.

Every role, a custom one with no permissions included, reads the OpenAPI document, the flags with their settings and owners, the roles and the teams, and, unless limited to groups, the custom field definitions. Anyone revokes their own key with no permission.

A **custom role** has a name, which is not empty, `connector`, `install-admin` or a built-in role's, and a set of permissions. It can't be renamed. An edit replaces the set and applies from the next request of every key and person with the role. It belongs to one project, as every key, person's access, team and role below does. It can't be deleted while a live key, a person or an `[[oidc.map]]` entry names it there; the refusal gives the number of each. A revoked key can't act again, so it does not count.

A key or a person can't be given a role that does not exist. An `[[oidc.map]]` entry can name one, since the configuration may be written before the role is made; until then the people it maps are refused.

### The two limits

A key or a person has, next to its role:

- **groups:** every device, or a list of groups (IOF-161). A limited caller **reaches** a device whose ID is a member of one of its groups.
- **own_flags:** false for every flag, or true for only the flags it owns (IOF-173).

With `own_flags`, every action that changes a flag (setting, limits, disable and enable, retry, delete, owners) works only on a flag the caller owns, itself or through a team. Reading is not limited by it. Creating a flag is allowed. The two limits combine: a change needs both to allow it.

Something is **within** a caller's limits when its groups are each one of the caller's (or the caller is not limited to groups), and it has `own_flags` if the caller has. A connector key counts as every device and every flag.

### No escalation

- A caller gives a key or person only a role whose every permission it holds, and only limits within its own.
- A caller with `roles.manage` makes or edits a role only to a set of permissions it holds.
- A caller with `keys.manage` or `people.manage` lists and changes only keys and people within its limits.

The bound is on permissions. A caller that holds every one may give the `admin` role, and whoever gets it also manages the field definitions.

This restricts what is given. A caller may still revoke, or give a lesser role to, a key or person within its limits that holds permissions it does not.

### Flag owners

An owner is a key, a person, a team or a [plugin](plugins.md). A plugin is not a member of a team, and removing one removes its ownership. Whoever creates a flag becomes an owner of it. `flags.owners` adds and removes owners on a flag the caller may change. Adding an owner again changes nothing. A flag may have no owners, and then only callers without `own_flags` change it; flags made before this version start with none. A revoked key that owns a flag stays listed and can't act. A connector key can't be an owner.

### Teams

A team has an ID, a name no other team of its project has, an optional **provider group** and members, which are keys and people. A member of an owner team counts as an owner of the flag. The change log records the key or person who acted, never a team.

A member is one **by hand**, **from the provider**, or both. `PUT /v1/teams/{id}/members` replaces those added by hand. At each sign-in, a person joins every team whose provider group is among the groups of the `groups_claim`, and leaves, unless added by hand, every team whose provider group is not. Without a `groups_claim`, nobody joins this way. `PUT /v1/teams/{id}` keeps the provider group when the body leaves `provider_group` out, removes it when it is `null` and replaces it otherwise, so a rename alone unlinks nobody. Changing a team's provider group removes at once the members the old one gave. This does not depend on whether the person's role comes from the provider or from IoF.

A team can't be deleted while it is some flag's only owner; the refusal names those flags. Otherwise deleting it removes its ownership too.

### Storage

| Table or column | Holds |
|---|---|
| `roles` | each custom role: project, name, permissions as a sorted JSON array, when made. Built-in roles have no row |
| `api_keys.role`, `person_access.role` | a role's name, or NULL for none |
| `api_keys.groups`, `person_access.groups` | a sorted JSON array of group names, or NULL for every device |
| `api_keys.own_flags`, `person_access.own_flags` | 0 or 1, default 0 |
| `teams` | ID (never reused), name, provider group, when made |
| `team_members` | team, kind (`key` or `person`), ID, `by_hand`, `from_provider`; a row has at least one of the two |
| `flag_owners` | flag, kind (`key`, `person`, `team` or `plugin`), ID. Deleting the flag deletes its rows |

Each request reads the caller's role and its permissions with the key or session, so an edit applies at once and there is nothing to invalidate. A permission name the server does not know grants nothing.

### Each route

A route first fixes the project of the call and the caller's role in it, as the [projects design](projects.md) says. It then checks the permission, then the group limit, then, for a change to a flag, that the flag exists and that the caller may change it. The first two are decided before IoF reads what the request names. Flags are readable by every role, so a 404 for a missing flag tells a caller nothing new.

**Groups** says what a caller limited to groups may do; **Own flags**, what a caller with `own_flags` may do. A dash means the limit does not apply.

| Route | Permission | Groups | Own flags |
|---|---|---|---|
| `GET /v1/projects`, `GET /v1/project` | any role | — | — |
| `POST /v1/projects`, `PUT /v1/projects/{name}/name`, `GET /v1/install/change-log`, `PUT /v1/people/{id}/install-admin` | install admin | — | — |
| `GET`, `POST /v1/plugins`, `GET`, `DELETE /v1/plugins/{name}`, `PUT /v1/plugins/{name}/enabled`, `PUT /v1/plugins/{name}/grant`, `PUT /v1/plugins/{name}/limits`, `PUT /v1/plugins/{name}/settings`, `POST /v1/plugins/{name}/upgrade` | install admin (IOF-239) | — | — |
| `GET`, `POST /v1/publishers`, `DELETE /v1/publishers/{name}` | install admin (IOF-311) | — | — |
| `POST /v1/plugins/{name}/actions/{action}` | what the action [declares](plugins.md#actions) | As the action declares | As the action declares |
| `GET /v1/plugin-actions` | any role (IOF-393): the web UI shows anyone with a role each plugin's [place](ui.md#a-plugins-place) that offers them an action | — | — |
| `GET /v1/plugin-attachments` | any role (IOF-403): the web UI shows each plugin's attachments on a flag's page and in a template's form | — | — |
| `GET /v1/openapi.json`, `/v1/flags`, `/v1/flags/{name}`, `/v1/roles`, `/v1/teams` | any role | In `/v1/flags` and `/v1/flags/{name}`, only its groups' and their devices' settings; device settings and counts of devices need `devices.read`, and the last change needs `change-log.read` and no limit to groups | — |
| `GET /v1/flags/{name}/status` | `devices.read` | Counts only the devices it reaches | — |
| `GET /v1/groups` | `devices.read` | Only its groups | — |
| `GET /v1/devices`, `/v1/devices/{id}` | `devices.read` | Only devices it reaches | — |
| `GET /v1/fields` | any role | Refused (IOF-240) | — |
| `POST /v1/fields`, `DELETE /v1/fields/{on}/{name}`, `PUT /v1/fields/{on}/{name}/makes-groups`, `PUT /v1/fields/{on}/{name}/choices` | the `admin` role | Refused (IOF-240) | Refused: removing a definition reaches every flag or group |
| `GET /v1/change-log` | `change-log.read` | Refused: entries name devices and groups it can't see | — |
| `POST /v1/flags` | `flags.create` | Allowed: a new flag is off everywhere. Refused a [template](templates.md) with an all-devices setting or a group outside its groups (IOF-358) | Allowed |
| `POST /v1/flag-batches` | `flags.create` | As `POST /v1/flags`, for each flag | Allowed |
| `GET /v1/flag-templates`, `/v1/flag-templates/{name}` | any role | Sees only its groups' settings | — |
| `POST /v1/flag-templates/{name}/preview` | `flags.create` | Refused a template with a setting for all devices or for a group outside them, and counts only the devices it reaches | Allowed |
| `POST /v1/flag-templates`, `PUT`, `DELETE /v1/flag-templates/{name}` | `flag-templates.manage` | Refused (IOF-359) | Refused: a template reaches every flag made from it |
| `GET /v1/flag-template-requirement` | any role | — | — |
| `PUT /v1/flag-template-requirement` | `flag-templates.manage` | Refused (IOF-359) | Refused: it decides what every new flag starts with |
| `GET /v1/standing-exclusions` | any role | No counts of devices or flags | — |
| `PUT`, `DELETE /v1/standing-exclusions/{group}` | `standing-exclusions.manage` | Refused (IOF-400) | Refused: an exclusion reaches every flag |
| `POST /v1/standing-exclusions/{group}/preview` | `standing-exclusions.manage`, `devices.read` | Refused (IOF-400) | Refused |
| `DELETE /v1/flags/{name}` | `flags.delete` | Refused (IOF-94) | Owned flags |
| `PUT /v1/flags/{name}/state` | `flags.close`; also `flags.set-all` to close as kept or reopen | Refused (IOF-264) | Owned flags |
| `GET /v1/stale-flags` | `devices.read` | Counts only the devices it reaches | — |
| `PUT /v1/flags/{name}/fields` | `flags.create` | Refused: values are seen with the flag everywhere | Owned flags |
| `PUT`, `DELETE /v1/flags/{name}/attachments/{plugin}/{attachment}` | `flags.create` (IOF-403), as for the flag's field values | Refused: attachments are seen with the flag everywhere | Owned flags |
| `PUT`, `DELETE /v1/flag-templates/{name}/attachments/{plugin}/{attachment}` | `flag-templates.manage` (IOF-403), as for the rest of the template | Refused | Refused |
| `PUT /v1/flags/{name}/limits` | `flags.limits` | Refused (IOF-76, IOF-77) | Owned flags |
| `POST /v1/flag-limits/narrowing`, `POST /v1/flag-limits/narrowing/preview` | `flags.limits` | Refused (IOF-161, IOF-372) | Only when it owns every flag chosen; otherwise refused whole, naming the others (IOF-173, IOF-372) |
| `PUT /v1/flags/{name}/settings/all` | `flags.set-all` | Refused (IOF-5) | Owned flags |
| `POST /v1/flag-settings`, `POST /v1/flag-settings/preview` | What the target needs: `flags.set` for a group or device, `flags.set-all` for all devices | Only its groups and devices it reaches; refused for all devices | Only when it owns every flag chosen; otherwise refused whole, naming the others (IOF-173, IOF-390) |
| `PUT /v1/flags/{name}/settings/groups/{group}` | `flags.set` | Only its groups | Owned flags |
| `PUT /v1/flags/{name}/settings/devices/{device}` | `flags.set` | Only a device it reaches | Owned flags |
| `PUT`, `DELETE /v1/flags/{name}/disable` | `flags.disable`; also `flags.set-all` to enable one closed as kept | Refused (IOF-34, IOF-70) | Owned flags |
| `POST /v1/flags/{name}/preview` | what the previewed change needs | As the change | As the change |
| `POST /v1/flags/{name}/retries` | `flags.retry` | A device it reaches; with none named, only the devices it reaches (IOF-117) | Owned flags |
| `PUT`, `DELETE /v1/flags/{name}/owners/{kind}/{id}` | `flags.owners` | Refused: ownership reaches every device | Owned flags |
| `POST /v1/groups`, `DELETE /v1/groups/{group}`, `PUT`, `PATCH /v1/groups/{group}/devices`, `PUT /v1/groups/{group}/match` | `groups.manage`; a group that is a [standing exclusion](server.md#standing-exclusions) can't be removed with it alone, and a list or match that lets a device out of one also needs `standing-exclusions.manage` (IOF-400) | Refused (IOF-6, IOF-367) | — |
| `GET /v1/groups/{group}/devices` | `devices.read` | Only its own groups | — |
| `PUT /v1/devices/{id}/fields` | `groups.manage`, and `standing-exclusions.manage` for values that let the device out of a [standing exclusion](server.md#standing-exclusions)'s group (IOF-400) | Refused (IOF-238) | — |
| `DELETE /v1/devices/{id}` | `devices.remove` | Only a device it reaches (IOF-95) | — |
| `POST /v1/import`, `POST /v1/import/preview` | what each change the [file](import.md) makes needs, and at least one of those; `devices.read` too for a file that says what a group holds, a value of a device or a device's setting | Refused (IOF-277) | Refused (IOF-277) |
| `POST /v1/import/preview/counts` | what the import needs, and `devices.read` | Refused (IOF-277) | Refused (IOF-277) |
| `GET /v1/export` | `devices.read` | Refused: it holds every device's settings and values | — |
| `POST /v1/devices/{id}/report-requests` | `devices.request-report` | Only a device it reaches | — |
| `GET /v1/keys`, `GET /v1/people` | `keys.manage`, `people.manage` | Only those within its limits | Only those within its limits |
| `POST /v1/keys`, `PUT /v1/keys/{id}/access` | `keys.manage` | Within its limits | Within its limits; no connector key |
| `PUT /v1/people/{id}/access` | `people.manage` | Within its limits | Within its limits |
| `DELETE /v1/keys/{id}` | `keys.manage`; none for its own key | A key within its limits, or its own | A key within its limits, or its own |
| `POST /v1/roles`, `PUT`, `DELETE /v1/roles/{name}` | `roles.manage` | Refused | Refused |
| `POST /v1/teams`, `PUT`, `DELETE /v1/teams/{id}`, `PUT /v1/teams/{id}/members` | `teams.manage` | Refused | Refused: joining a team would widen what it owns |
| `GET`, `POST /v1/decision-hooks`, `PUT`, `DELETE /v1/decision-hooks/{id}` | The admin role itself, which no permission grants (IOF-221) | Refused (IOF-240) | — |
| `GET`, `POST /v1/webhooks`, `PUT`, `DELETE /v1/webhooks/{id}`, `GET /v1/webhooks/{id}/deliveries` | The admin role itself, which no permission grants (IOF-216) | Refused (IOF-240) | — |

A connector key is refused on every route here (IOF-120), and an operator key on the check-in call.

Request and answer bodies are in the OpenAPI document, `server/iof-server/openapi.json`. `own_flags` sits next to `role` and `groups` wherever a key's or person's access is written or read, and `GET /v1/flags` gives each flag its `owners` and whether the caller `owned` it. The change log gains `create_role`, `edit_role`, `delete_role`, `add_owner`, `remove_owner`, `create_team`, `edit_team`, `delete_team` and `set_team_members`, and the [webhooks design's](webhooks.md) `create_webhook`, `edit_webhook` and `delete_webhook`, and the [decision hooks design's](decision-hooks.md) `create_decision_hook`, `edit_decision_hook`, `delete_decision_hook`, `deny_change` and `hook_unanswered`. The [custom fields design](fields.md), the [import design](import.md) and the [templates design](templates.md) name their own. An entry that gives a key, person, team or owner by its ID also gives its `name` at the time ([decision](ui/decisions/2026-12-13-change-log-names.md)).

A plugin calls these routes in the server's process with the role, groups and `own_flags` of its grant, in each project the grant names. It is never an install admin and never holds a key. A role a plugin is granted is in use, and can't be deleted. See the [plugins design](plugins.md).

### Refusals

A key that is missing, unknown or revoked gets 401. Any other refusal for what the caller may do is 403 with a sentence that names what was needed and what the caller has (IOF-162):

- `this needs the permission flags.disable, and the key "bob" has the role "viewer"`
- `this needs the permission flags.set, and the key "old" has no role: an admin gives it one`
- `this needs the admin role, and the key "bob" has the role "operator"`
- `this needs a role not limited to groups, and the key "bob" is limited to "beta"`
- `this needs the group "lab", and the key "bob" is limited to "beta"`
- `this needs a group that holds the device "d1", and the key "bob" is limited to "beta"`
- `this needs ownership of the flag "dark-mode", and the key "bob" is limited to the flags it owns`
- `this needs access to every flag, and the key "bob" is limited to the flags it owns`
- `this needs the permission flags.disable to give the role "x", and the key "bob" does not hold it`
- `this needs the key 4 to be within the groups "beta" that the key "bob" is limited to`
- `this needs the key 4 to be limited to its own flags, as the key "bob" is`
- `a connector key reaches only the check-in call`
- `this needs an install admin, and the key "bob" is not one`
- `this needs the admin role, and the key "bob" has the role "operator"`
- `this needs access to the project "lab", and the key "bob" belongs to the project "default"`

Deleting a role or team in use is 409.

### Keys, people and sign-in

An operator key is made with a role and, optionally, limits; a connector key with neither. `iof-server init` makes an install admin key, and refuses while a live one exists.

An `[[oidc.map]]` entry is `{provider_group, role, groups, own_flags, project}`, where `role` is any role's name. The rest of sign-in is as the [web UI design](ui.md) has it, in each project: with `access_from = provider` each sign-in takes the first entry whose provider group the person is in, and an admin setting a person's access makes it `iof`.

### In `iof-client` and `iof`

`iof-client` has a method for each route above. The commands:

| Command | Does |
|---|---|
| `iof key create <name> <role\|connector>`, `iof key set <id> <role>`, `iof person set <id> <role>` | take `--group`, repeated, and `--own-flags` |
| `iof role list`, `new <name> <permission>...`, `set <name> <permission>...`, `remove <name> --yes` | custom roles |
| `iof flag own <flag> <key\|person\|team> <id>`, `iof flag disown ...` | a flag's owners |
| `iof team list`, `new <name>`, `edit <id> <name>`, `set <id> --key <id> --person <id>`, `remove <id> --yes` | teams; `new` and `edit` take `--provider-group`. `edit` keeps the link unless given that or `--no-provider-group` |

### In the web UI

The Roles, Teams and Access pages list and change custom roles, teams and the access of keys and people, and the Flags page shows each flag's owners and changes them. Each change is reviewed and then confirmed, and goes through the API as the person, so it is checked and logged like any other. A page offers only the forms the person's permissions and limits allow, and the API checks again.

## Alternatives considered

- **Built-in roles as rows in `roles`:** one lookup path, but a migration or a stray write could then change what an admin may do. As code they can't drift.
- **Permissions copied onto each key:** nothing to join, but an edit to a role would have to rewrite every key and person, which IOF-172's "applies at once" makes the whole point of a role.
- **A flag limit that also hides flags:** a developer could not see what else is on for a device, which is what they need when debugging.
- **Teams taken from the identity provider only:** keys could not be members, and a server without single sign-on would have no teams.
- **Delete a role that is in use, leaving its holders with none:** one step, but it silently takes away access.

## Failure modes and risks

| Failure | Effect | Handling |
|---|---|---|
| The last install admin is demoted or revoked | Nobody manages the install, and a project with no admin of its own can't manage roles or teams | `iof-server init` on the server host makes a new one |
| A flag's last owner is removed or revoked | Only callers allowed every flag change it | One of them adds an owner |
| A role is edited to drop a permission | Everyone with it loses it at once | The change log records the new set; edit it back |
| An `[[oidc.map]]` entry names a role that does not exist | The people it maps are refused | The refusal names the role; an admin makes it |
| A device ID is added to a group | Every caller limited to that group reaches it | Only a caller with `groups.manage` and no group limit changes members |
| A device's custom field value is changed | It may join or leave a group defined by fields, and with it the reach of callers limited to that group | Only a caller with `groups.manage` and no group limit changes values |
| Someone leaves a provider group | They keep the team until their next sign-in or the session ends | An admin can lower their role at once |

## Security

A limited caller can't reach a device outside its groups, change a flag it does not own, or make or change a key that reaches further than it does. Nobody gives out a permission they lack. `roles.manage` and `teams.manage` need both limits off, since each can widen what a caller may do. A team's link trusts the identity provider's groups claim, as role mapping already does. A stolen admin key controls everything; a stolen key limited to its own flags changes only those. `flag-templates.manage` reaches further than its name: what a [template](templates.md#security) sets is applied for whoever creates a flag from it.

## Validation

- A table-driven API test calls every route with each built-in role, limited to groups or not, and with a connector key (IOF-233, IOF-158 to IOF-161, IOF-120).
- API tests give a custom role each permission alone and check that it gets exactly that (IOF-171, IOF-172).
- API tests of the flag limit with direct and team ownership, of the two limits together, of escalation, of deleting a role or team in use, and of each refusal sentence (IOF-162, IOF-173 to IOF-178).
- Sign-in tests of provider-group membership (IOF-179).
- API tests of each custom field route with each role and limit (IOF-237, IOF-238, IOF-240).
- Client, CLI and web UI tests of each new action.

## Rollout and back-out

No key, person or role changes: the built-in roles hold the same permissions, and a custom role with `flags.create` or `groups.manage` gains what the table above adds to it. Backing out is as the [custom fields design](fields.md) says.

## Open questions

None.

## References

- [IoF requirements](../requirements/iof.md)
- [Projects design](projects.md)
- [Web UI design](ui.md)
- [Server design](server.md)
- [Custom fields design](fields.md)
