# Roles: `role` in place of `level`, and `editor` in place of `member`

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-22 |
| Author | Noah Grant |
| Design | [roles design](../../roles.md), [plugins design](../../plugins.md), [web UI design](../../ui.md) |
| Requirements | IOF-158 to IOF-160, IOF-171 to IOF-176, IOF-233 |

## Decision

The [requirements decision](../../../requirements/iof/decisions/2026-12-22-roles-and-editors.md) calls the four access levels roles and the member role the editor. This one says what changes in what is built.

- **The API spells the field `role`** on a key, a person, a plugin grant and an `[[oidc.map]]` entry, and the values `viewer`, `editor` and `project_admin`; `iof` `viewer`, `editor` and `project-admin`, and `--role` on a plugin grant. `level` is refused as an unknown field wherever access is written. The `level` in a device's flag, which says which setting decided it, and the `level` in `/v1/flags/{name}/settings/{level}` are another thing and keep their name.
- **The columns** `api_keys.level` and `person_access.level` become `role`, `member` becomes `editor` in them and in each plugin grant, by migration `0045` (SQLite) and `0032` (PostgreSQL).
- **The plugin interface is 0.7.0**, since a grant and an action's request carry a `role`, and a plugin that read `level` would otherwise read nothing. A plugin built for 0.6.0 is refused at install and stopped at start, as the [plugins design](../../plugins.md#rollout-and-back-out) says.
- **The web UI** shows each role as a badge of its own colour, on the Access page and wherever a role is shown.

## Context

The requirements decision says why. Renaming a stored field and a plugin interface is the only part with a cost, and it is paid once, while there are no users.

## Alternatives

**Read `level` as an alias for a release.** There are no users to carry across, and a plugin or script would go on working by accident of the alias.
