# Projects: one install serves independent products

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all what separates two projects |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | [`projects.rs`](../server/iof-server/src/projects.rs), [`0006_projects.sql`](../server/iof-server/migrations/0006_projects.sql), [`api/install.rs`](../server/iof-server/src/api/install.rs) |
| Related | [Server design](server.md); [roles design](roles.md); [web UI design](ui.md); [protocol design](protocol.md) |

Approved by Noah Grant's decisions of 2026-12-08.

## Summary

An install holds **projects**. Flags, devices, groups, settings, connector keys, operator keys, custom roles, teams, webhooks and the change log belong to one project, and nothing done in one reaches another. People, install admins and the projects themselves belong to the install. Every install has the project `default`, and anything that names no project acts in it, so an install with one product works as before and an upgrade moves its data there. The API takes the project in a header, `iof` as an option, the web UI in the page's URL, and a check-in takes it from the connector's key, so connectors, agents and the messages on the wire do not change. Each project signs with its own key, configured on the server.

## Problem

One install has one namespace and one signing key. Two products on it share flag names, "all devices" and a disabled flag reach both fleets, and a set signed for one is accepted by the other. Running one install per product avoids that and costs a server, a database and a set of accounts each.

## Requirements

### Goals

- IOF-186, IOF-231, IOF-239: install admins create projects and manage the install.
- IOF-187, IOF-188, IOF-189: nothing crosses projects; flag names and device IDs are unique within one.
- IOF-190: each signing key belongs to one project.
- IOF-191, IOF-192: the default project, and an upgrade into it.
- IOF-193, IOF-233, IOF-160, IOF-171: roles and limits are held per project.
- IOF-232: a change log of the install.
- IOF-194, IOF-59, IOF-166: through the API, `iof` and the web UI.

### Non-goals

- **Environments:** a staging fleet is a group.
- **Renaming or deleting a project**, and moving anything between projects.
- **Setting a project's signing key through the API:** it is in the server's configuration file, as the default project's is.
- **Plugins and the settings of IOF-239:** IoF has no plugins yet, and IOF-72 stays an option of the configuration file.

## Constraints

| Constraint | Source |
|---|---|
| Connectors and agents already deployed keep working | IOF-191 |
| Messages are defined once, in `protocol/iof.cddl`; a project adds nothing to them | AGENTS.md |
| One program and one data file | Server design, "Architecture" |
| When IoF can't tell what a device should run, the flag is off | AGENTS.md, "Off is the safe state" |

## Design

### What belongs where

| Belongs to the install | Belongs to one project |
|---|---|
| People and their sign-ins and sessions | Flags, their limits, settings, retries and owners, and which are disabled |
| Install admins, people and keys | Devices, their records and last sets; groups |
| Projects | Operator and connector keys; each person's role and limits |
| The install's change log | Custom roles, teams, webhooks and the change log |

A **project name** is one or more ASCII letters, digits, `-` and `_`, so it reads the same in a header, a URL, a TOML table and a shell. IoF sets no length or number of projects. A flag name, group name, role name, team name, live key name and device ID is unique within its project. A team's ID and a key's ID are unique in the install, and an ID of another project's is answered as one that does not exist.

### Choosing the project

| Caller | Project |
|---|---|
| A check-in | The connector key's (IOF-187). A device is the pair of that project and its ID |
| The operator API | The `IoF-Project` request header. Without it, the key's own, which for an install admin key is `default` |
| `iof` | `--project`, or `IOF_PROJECT` when the option is left out, sent as that header. With neither, no header |
| The web UI | `?project=` on a page's URL and on each call it makes; without it, `default` |

A key of one project that names another gets 403, whether or not the other exists: `this needs access to the project "lab", and the key "bob" belongs to the project "default"`. An install admin that names a project that does not exist gets 404. `/v1/projects` and `/v1/install/change-log` act on the install and ignore the header.

A header, and not a path such as `/v1/projects/{project}/flags`, keeps every route as it was, so scripts and tools that name no project go on working.

### Install admins

An install admin is the holder of an install admin key, or a person an install admin made one (IOF-239). It has the admin role, with no limits, in every project (IOF-231), and nobody else manages the install: a project's admin cannot create a project, see or touch an install admin key, or make anyone an install admin.

- `iof-server init` makes an install admin key, and refuses while a live one exists.
- An install admin creates more, as operator keys with no limits. An install admin key's access can't be changed through the API, only revoked. Anyone revokes their own key.
- A live install admin key's name is no other live key's, since its changes are logged in every project by name.
- No role in a project is set for a person who is an install admin.

### People and sign-in

A person belongs to the install and has, in each project, one role and limits or none (IOF-193, IOF-233). `GET /v1/people` lists every person who has signed in, with what each has in the project, so a project's admin can give a role to someone who has none there. A caller limited to groups or its own flags sees only those within its limits.

An `[[oidc.map]]` entry gains `project`, `default` when left out. At each sign-in, for every project an entry names and every project where the provider gave the person access before, the first matching entry for that project sets their role and limits there, and no match leaves them none. A role an admin set in a project is that project's from then on, and sign-in leaves it alone. It says nothing about any other project: where a person has no access yet, the map applies. The one exception is the default project, where a person who first signed in with no map stays IoF's to set, as before. An entry for a project that does not exist grants nothing until it does. The provider never makes anyone an install admin.

### Signing

The default project signs with `[signer]`. Another signs with its own table, of the same shape:

```toml
[projects.lab.signer]
kind = "file"
path = "/etc/iof/lab.pem"
key_id = 1
```

`[projects.default.signer]` is refused. At start the server refuses two projects whose key files hold the same private key, or whose signing services have the same URL (IOF-190). It cannot see which key a service signs with, so the operator gives each project a service, or a path of one, with its own key. Key IDs need only be unique within a project: a device holds the public keys of its own product.

A project with no signer records its devices' reports and builds no sets, and says so in the server's log. It never signs with another project's key. A new project's flags stay off until its signer is configured and the server restarted.

A set carries no project. What keeps one project's set off another's devices is the key: a device refuses a signature its keys do not verify.

### Change logs

Each project's change log holds the changes made in it, and `GET /v1/change-log` reads only that. The install's, `GET /v1/install/change-log`, which only install admins read, holds `create_project`, `create_key` and `revoke_key` of install admin keys, and `set_install_admin` (IOF-232). A change an install admin makes inside a project is in that project's log.

### Storage

A `projects` table, and a `project` column in every table a project owns, first in each primary key and foreign key, so a row of one project cannot hang off a row of another. `person_access` holds a person's role and limits per project, in place of the columns `people` had. `api_keys` gains `project` and `install_admin`. `install_log` holds the install's change log. A webhook table, when webhooks are built, has the column too.

One database, and not one file per project, keeps one backup, one migration and one lock.

### Upgrading

Migration `0006` moves everything into `default`, keeping IDs, keys, sessions and the sets devices hold, so nothing is signed again. A live admin key with no limits becomes an install admin key: it could do everything the install had. A person an admin gave the admin role with no limits becomes an install admin; one whose admin role comes from the identity provider does not, since leaving the provider's group would then not take it back, and an install admin makes them one.

### Operator API

| Route | Does | Who |
|---|---|---|
| `GET /v1/projects` | The projects the caller can act in: all, for an install admin; a key's own; those a person has a role in | any role |
| `GET /v1/project` | The project of the call: its name, when it was created, and its signer as the configuration gives it, `{"kind": "file", "key_id": 1}`, `{"kind": "service"}` or `null` where it has none. Never the key or the service's address, and nothing can set it | any role |
| `POST /v1/projects` `{"name"}` | Create a project; 409 when it exists | install admin |
| `GET /v1/install/change-log` | Read the install's change log | install admin |
| `PUT /v1/people/{id}/install-admin` `{"install_admin"}` | Make a person an install admin, or not | install admin |
| `POST /v1/keys` with `"install_admin": true` | Make an install admin key | install admin |

A key or a person that is an install admin carries `"install_admin": true` where it is listed, and others carry no such field. Every other route is as the [roles design](roles.md) has it, in the project of the call.

### In `iof-client` and `iof`

`iof-client` takes the project with `in_project`, and has `projects`, `project`, `create_project`, `install_change_log`, `set_install_admin` and `create_install_key`.

| Command | Does |
|---|---|
| `iof --project <name> ...` | Any command, in that project; `IOF_PROJECT` sets it too |
| `iof project list`, `iof project new <name>` | Projects |
| `iof install-log show` | The install's change log |
| `iof install-admin add <person>`, `iof install-admin remove <person> --yes` | Who manages the install |
| `iof key new <name> install-admin` | An install admin key. No custom role can be named `install-admin`, as none can be named `connector` |

### In the web UI

The page's URL names the project, so choosing one in a tab can't move a change confirmed in another, as a cookie could. When the person can use a project other than `default`, the navigation lists their projects. A page asked for with no project, by a person with no role in `default`, goes to their first. A confirmation outside `default` names the project, and counts only its devices. Install admins also have `/projects`, which lists the projects, creates one and shows the install's change log, and on the Access page make people install admins and make install admin keys.

## Alternatives considered

- **Do nothing: one install per product.** Complete separation with no code. It costs a server, a database, a backup and a set of accounts for every product.
- **A database file per project:** separation the database enforces. Nothing could then list a person's projects or number sets without a second store, and each upgrade would migrate many files.
- **The project in the path:** visible in logs. Every route and client would change, or exist twice.
- **The project in the flag set:** a device could refuse another project's set by name. It changes the protocol and the agent, and the signature already does this.
- **One key for all projects, with key IDs per project:** less to configure. A device of one product could then be sent another's set (IOF-190).
- **Environments inside a project:** a second axis for every setting. A group already says which devices are the staging fleet.

## Failure modes and risks

| Failure | Effect | Handling |
|---|---|---|
| A new project has no signer | Its devices get no sets; flags stay off | The server's log names the project at each check-in |
| A connector is given another project's key | Its devices appear there, and get that project's sets, which they refuse | The refusal shows on the device; give the connector the right key |
| Two projects' signing services share a key | A set of one verifies on the other's devices, if delivered to them | IoF cannot see this; each project's service holds its own key |
| `iof --project` is pointed at a server from before projects | The header is ignored and the call acts on its only fleet | Upgrade the server first |
| Every install admin is revoked or demoted | Nobody creates projects or install admins | `iof-server init` on the server host |
| A query forgets its project | One project reads or changes another | Tests drive every route in two projects with the same names and IDs |

## Security

The new entry points are three routes and one field, each for install admins alone. A project's key or person reaches nothing of another: the project is fixed when the caller is checked, before the route runs, and every query is bound to it. A key of one project is told nothing about whether another exists. A person's list in `GET /v1/people` names everyone who has signed in to the install to each project's people managers. A stolen install admin key controls every project. A stolen connector key reads and fakes only its project's devices.

## Validation

- API tests run two projects with the same flag names, group names and device IDs, and drive every route in one while checking the other, sets included (IOF-187, IOF-188, IOF-189).
- Server tests verify each project's sets with its key and not another's, refuse a shared key, and send nothing for a project with no signer (IOF-190).
- An end-to-end test shows the C agent refusing a set signed with another project's key.
- An upgrade test fills a database with the earlier schema and reads it all back through the default project (IOF-192). The earlier API, `iof` and end-to-end tests name no project (IOF-191).
- API, `iof` and web UI tests of a person with different roles in two projects and none in a third, and of every install admin refusal (IOF-193, IOF-233, IOF-239).

## Rollout and back-out

The migration runs at the first start of the new version. Migrations only go forward, so take a backup first; backing out restores it, which loses later actions, disabling a flag included. An install that creates no project sees no change but the Projects page for its install admins.

## Open questions

None.

## References

- [IoF requirements](../requirements/iof.md)
- [Server design](server.md)
- [Roles design](roles.md)
- [Web UI design](ui.md)
