# Requirements: the access levels are called roles, and the member role is the editor

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-22 |
| Author | Noah Grant |
| Requirements | IOF-68, IOF-158 to IOF-162, IOF-164, IOF-171 to IOF-176, IOF-184, IOF-193, IOF-200, IOF-221, IOF-228, IOF-231, IOF-233, IOF-234, IOF-236 to IOF-240, IOF-264, IOF-274, IOF-277, IOF-355, IOF-358, IOF-359, IOF-367, IOF-372, IOF-377, IOF-386, IOF-390, IOF-400, IOF-404 |
| User stories | S5, S10 |

## Decision

The four fixed access levels of the [decision of 2026-12-19](2026-12-19-four-access-levels.md) are called **roles**, and the role Member is called **Editor**. The roles are Viewer, Editor, Project admin and System admin, and each keeps the meaning it had.

- **"Role" in place of "level"** wherever it means one of the four: the API's fields, routes and refusals (a key's and a person's `role`), the configuration file (`[[oidc.map]]`'s `role`), `iof` (`--role` on a plugin grant), the MCP server, the web UI (the Access page's Role column), the guides, the requirements and the designs. There are no aliases: IoF has no users yet, so a request that still says `level` is refused as an unknown field.
- **"Editor" in place of "member"** for the role, with the same permissions: it creates flags and changes the ones it or one of its teams own. The API spells it `editor`, and `iof` `editor`. The word "member" stays for a team's members and a group's members, which are membership and not a role.
- **The Terms** name the Role in place of the Level. IOF-158 to IOF-160 and the requirements that cite a level are amended in place and keep their IDs. The sources of the rows that cite the 2026-12-19 decision still call it "four access levels", the name that decision has.
- **The web UI** shows each role as a badge, one colour for each, and the Access page's column is headed Role.

IOF-n IDs are not renumbered.

## Context

"Level" was chosen on 2026-12-19 because custom roles were being removed. What is left are four fixed roles in the sense people know, and "member" said nothing of what the role may do, while an editor edits the flags it owns.

## Alternatives

**Keep "level" and rename only Member.** Two words for one idea would remain, the one people expect (role) unused.

**Keep `member` and add `editor` beside it.** The owner decided there is no alias: a second spelling would be one more thing to read and to keep working.
