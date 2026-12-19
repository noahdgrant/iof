# Access levels: four levels in the server, the API and the web UI

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-19 |
| Author | Noah Grant |
| Design | [access levels design](../../roles.md), [projects design](../../projects.md), [web UI design](../../ui.md), [plugins design](../../plugins.md) |
| Requirements | IOF-158 to IOF-162, IOF-164, IOF-171 to IOF-178, IOF-231, IOF-233, IOF-234, IOF-237 to IOF-240 |

## Decision

The [requirements decision](../../../requirements/iof/decisions/2026-12-19-four-access-levels.md) says what the four levels are. This one says how the server holds them.

- **A level is a column, not a row.** `api_keys.level` and `person_access.level` hold `viewer`, `member` or `project_admin`, or NULL for none; a plugin's grant holds one for its projects. `api_keys.system_admin` and `people.system_admin` mark a system admin, who is listed with the level `project_admin`. The `roles` table and the `groups` and `own_flags` columns go.
- **The permissions stay in code** as what each level grants (`roles.rs`). A route checks a permission, a project admin or a system admin, and a member's change to a flag checks ownership once the flag is found. No route checks a limit to groups.
- **The API spells the levels** `viewer`, `member` and `project_admin`, and `iof` `viewer`, `member` and `project-admin`. `role`, `groups` and `own_flags` are refused as unknown fields wherever access is written. `/v1/roles` and its change log actions go. `PUT /v1/people/{id}/install-admin` becomes `PUT /v1/people/{id}/system-admin` with `{"system_admin": bool}`, and `set_install_admin` becomes `set_system_admin`.
- **A system admin key** is made only by `iof-server init`. `POST /v1/keys` has no `system_admin` field, so one is refused as unknown, and `iof key create` and the web UI offer no system admin key. Another system admin is a person made one with `PUT /v1/people/{id}/system-admin`; giving a key a level never makes one.
- **A plugin caller** is refused `keys.manage`, `people.manage` and `teams.manage`, and the webhook and decision hook routes, whatever its level, with a refusal that says no plugin does them.
- **The plugin interface is 0.6.0**, since a grant now carries a level and an action's request the caller's level in place of a role and limits. A plugin built for 0.5.0 is refused at install and stopped at start, as the [plugins design](../../plugins.md#rollout-and-back-out) says.
- **`[[oidc.map]]`** entries are `{provider_group, level, project}`.
- **Refusals** name the level, a project admin, a system admin or ownership, as the [design's list](../../roles.md#refusals) has them.
- **The web UI** has no Roles page. The Access page shows each person's level in each project and offers the four. A page offers a member no change on a flag they don't own.
- **Migration** `0043` (SQLite) and `0030` (PostgreSQL) give each key, person's access and plugin grant the level the requirements decision's table gives its old role and limits.

## Context

Custom roles and the two limits put a "limited to groups" branch in most routes, previews and counts, and made every key and person carry three fields to say what it may do. One field says it now.

## Alternatives

**Keep the permissions as stored sets, fixed to four.** A level would then be data a migration or a stray write could change. In code it can't drift.

**Keep `role` as the field's name, with the levels as its values.** Old clients would send a role name and be read as a level they did not mean. There are no users yet, so the field is renamed with no alias.
