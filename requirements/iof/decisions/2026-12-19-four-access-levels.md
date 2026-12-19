# Requirements: four access levels in place of custom roles and limits

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-19 |
| Author | Noah Grant |
| Requirements | IOF-68, IOF-158 to IOF-162, IOF-164, IOF-171 to IOF-178, IOF-184, IOF-193, IOF-200, IOF-216, IOF-221, IOF-228, IOF-231, IOF-233, IOF-234, IOF-236 to IOF-240, IOF-264, IOF-267, IOF-274, IOF-277, IOF-345, IOF-355, IOF-358, IOF-359, IOF-367, IOF-372, IOF-377, IOF-387, IOF-390, IOF-400, IOF-401, IOF-404 |

## Decision

Who may do what is one of four fixed levels, each with one meaning:

| Level | Scope | May |
|---|---|---|
| Viewer | a project | read flags, devices, groups, fields and the change log |
| Member | a project | the viewer's, create flags, and change the flags they or one of their teams own |
| Project admin | a project | everything in the project: every flag, groups, devices, fields, templates, standing exclusions, decision hooks, webhooks, people, keys and teams |
| System admin | the server | everything in every project, and projects, plugins and the server itself |

- **Install admin is renamed system admin** everywhere: the API's fields and routes, the configuration file, `iof`, the MCP server, the web UI and the guides, with no aliases. "The install" as a noun stays: the install's change log, `GET /v1/install/change-log` and `iof install-log` keep their names.
- **Custom roles go**, and with them the permission to manage roles, the Roles page and the rule that a caller gives out only permissions it holds. The permissions stay inside the server as what each level grants, so a route still checks one and a refusal still names what was needed (IOF-162). Nobody sets or combines them.
- **The limit to device groups goes** (IOF-161 keeps its ID and now says so). A caller reaches every device of its project.
- **The limit to owned flags becomes what a member is** (IOF-173), not a switch on any key or person. On a flag a member or one of their teams owns, the member sets it for devices, groups, a percentage and all devices, closes it as kept or dropped and reopens it, changes its limits and owners, freezes, unfreezes, disables and enables it, retries it, and deletes it. Decision hooks and standing exclusions still apply. On a flag they don't own a member changes nothing: freezing or disabling another team's flag is for a project admin.
- **Groups, the values of device fields that operators set, standing exclusions, removing a device and requesting a report** are for a project admin only, since they decide what every flag reaches. Retrying a device on a flag the member owns is the member's.
- **Teams stay**, as owners of flags, filled by hand or from the sign-in provider's groups. Managing them is a project admin's.
- **A key takes a level** in its project, as a person does: viewer, member or project admin. A key is never given system admin through its level. A system admin key is made only by `iof-server init` on the server, never through the API (IOF-175, IOF-239). A connector key keeps its fixed power and has no level. A plugin is granted a level in each project its grant names.
- **Within a project nobody gives more than project admin** (IOF-175). Only a system admin makes another person a system admin, and that is the only way to make another system admin.
- **A plugin never manages keys, people, teams, webhooks or decision hooks**, whatever its level (IOF-234). Each of those decides who may act or what is told of a change, so a plugin granted project admin could otherwise make a key or a level beyond its grant.
- **An `[[oidc.map]]` entry maps a provider's group to a level** in a project.

Existing access takes a level when the server upgrades:

| Before | After |
|---|---|
| Any role limited to groups | viewer: the limit can't be kept, and reading is the least it had |
| `admin` with no limit | project admin |
| `admin` limited to its own flags | member |
| `operator` | member: it never managed people or keys, and member is the most it may be without being given more |
| `viewer` | viewer |
| A custom role | viewer |
| No role | no level |

An install admin becomes a system admin. Custom roles, and the limits to groups and to owned flags, are removed.

The requirements keep their IDs and change in place. Every other requirement that said "install admin" now says "system admin" with nothing else changed. IOF-170, in the Won't table, stays as it was decided.

## Context

Who may do what was spread across three built-in roles, about twenty permissions, custom roles made of them, a rule that nobody gives out a permission they don't hold, and two limits on any key or person: to some device groups, and to the flags it owns. A person asking "what can a developer do here?" had to combine a role and a limit to get the answer: the developer who runs only their own flags was `operator` with the limit to owned flags, and a plain `operator` changed every flag. The group limit added a "limited to groups" branch to most routes, previews and counts.

Comparable tools give people a handful of levels. IoF's safety comes from standing exclusions, templates and decision hooks, not from fine-grained permissions. IoF has no users yet, so the change costs nobody a migration of their own.

## Alternatives

**Keep custom roles beside the levels.** A project could still name a set of permissions, such as one for a script that only retries. Every refusal, page and key list would then have to explain a role the server does not know, and the escalation rule would stay. No use of one has come up that a member owning the flags does not cover.

**Keep the limit to device groups.** A team could change only its own devices. Projects already keep independent products apart (IOF-187), and inside a project a flag's limits, a freeze or an all-devices setting reach past any group anyway, so the limit refused most changes to the callers it was for while adding a branch to every route.

**Keep the limit to owned flags as a switch.** It would let a project admin who runs only their own flags exist, which nobody asked for, and keep two answers to "what can a developer do here?".

**Let a system admin make a system admin key through the API.** A script could then be given everything without a person, but a leaked system admin key, or a plugin acting as one, could mint more that outlive its revocation. `iof-server init` needs the server host, and a person made a system admin can be stopped being one.

**Let a plugin granted project admin manage keys and people.** A plugin could then hand out the level it was granted to a key nobody granted, past IOF-234.

**Call the top level "install admin".** "Install" reads as the act of installing, and the other tools people know call it a system or server admin.

## Consequences

- A refusal names a level or ownership in place of a role or a group limit.
- The migration gives every limited caller less than it had, never more. Whoever needs more is given a level by a project admin.
- Every design that said "limited to groups" or named a custom role is edited to match, `design/roles.md` most of all.
