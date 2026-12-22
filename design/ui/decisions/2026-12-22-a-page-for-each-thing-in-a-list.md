# Web UI: every list opens its row's page, and a "•••" is only for what a page lists

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-22 |
| Author | Noah Grant |
| Design | [web UI design](../../ui.md) |
| Requirements | IOF-59, IOF-230, IOF-318, IOF-321 |

## Decision

Every list in the web UI opens the page of the thing a row names, and the changes to the thing are buttons on that page, as on a flag's page. A list row has no "•••" menu. A "•••" stays only on an item a page lists that has no page of its own: a flag's schedules and a plugin's publishers.

Teams, people, keys and decision hooks get pages of their own: `/teams/{id}`, `/people/{id}`, `/keys/{id}` and `/decision-hooks/{id}`. Each page's buttons follow the permission the change already needs. A person who may not make a change sees the page with no button for it. A key's page and a person's page show what the Access page's lists show, so they need the permission those lists need, `keys.manage` or `people.manage`; without it the page says the person can't see who has access. No permission is added.

- **A team's page** shows its name, provider group and members. **Edit** sets the name, the provider group and the members in one dialog, so there is no separate Set members. Members are found by typing and each chosen person or key is a chip that can be removed. **Delete** is on the page.
- **A person's page** shows their role as its badge, where it comes from, their last sign-in, the teams they are in, the flags they own and the change log filtered to them, a page at a time. **Set access**, and for a system admin **Make system admin** or **Remove system admin**, are its buttons.
- **A key's page** shows its role as its badge, when it was made and by whom, when it was last used, and the change log filtered to it, a page at a time. **Set access**, which a connector key and a system admin key have no use for, and **Revoke** are its buttons.
- **A decision hook's page** shows its URL, timeout, the rule for no answer and when it was registered. **Edit** and **Delete** are its buttons.

The server gains two small things for the pages. A key says when it was last used, `last_used_at`, noted at most once a minute, null before its first call. The change log takes `by_kind` and `by_id` together, to read one key's or one person's changes by their ID.

## Context

Some lists opened a page from a row, such as flags, devices and webhooks. Others hid their changes behind a "•••" a person had to find. Two ways to do one thing make a person look for a change in the wrong place, and the keyboard and the palette reach a page's buttons without a menu to open.

## Alternatives

**Keep the menu and add the page.** Two places for one change; the menu would stay the quicker one and the page would hold only what the menu left out.

**Filtering the change log by name.** A key's name is free for another once it is revoked, so a page would show another holder's changes. The ID does not repeat.

**Writing the last use on every call.** A connector key makes a call for each device's check-in, a call a second or more, and on SQLite each write takes the database's write lock. The server keeps in memory when it last noted each key and writes at most once a minute for a key, so a check-in within the minute after costs a lookup in memory and no query. That shows when a key was last used to the minute, which a page needs.

**A new permission for reading a key's or person's page.** What the pages show is what the lists they open from show, and the change log needs `change-log.read`, so the pages add no new read.
