# A plugin's project actions where the plugin is, in place of the Plugin actions page

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-18 |
| Author | Noah Grant |
| Design | [web UI design](../../ui.md#a-plugins-place), [plugins design](../../plugins.md#actions), [roles design](../../roles.md) |
| Requirements | IOF-230, IOF-393 |

## Decision

The Plugin actions page and its rail entry go. Each plugin that is on and granted the project, and has actions offered on the plugin's page that the person's role may run, gets a place of its own at `/p/{plugin}` and an entry in the rail under Release, for anyone with a role in the project. The place holds a form for each of those actions, made from what the plugin describes, as the Plugin actions page did, so every plugin action stays reachable with no code for any plugin (IOF-230, IOF-393). Each form says whether its action only reads or changes what the plugin holds.

Under Release the built-in pages come first: Flags, Flag templates and Stale flags. The plugins follow, sorted by title: each plugin's place, and the pages of a plugin that has its own. Rollout schedules therefore follows Stale flags.

A place is named by the title of the plugin's guide, its `#` heading, as the Docs page lists it, and by the plugin's name where it has no guide. Its page shows the guide's one-line summary and links to the guide on the Docs page.

A plugin whose own pages offer its actions keeps them and has no place: no rail entry and no generic form for its actions offered on the plugin's page. Which plugins those are is one named list in the web UI, `web/src/plugin-actions/own-pages.ts`, which holds rollout schedules; such a plugin is named as the rail names its pages. The generic forms of its actions offered on a flag stay on the flag's page.

An entry shows only while its plugin is on. A link to a place after the plugin is turned off, when it is not granted the project, or when it offers the person nothing there, shows a note that says so, not an error.

## Context

The Plugin actions page listed a form for each project-wide action of every plugin that is on. It kept every action reachable, but it was a page about a building block, not a task: a person looking for what a plugin does had to know that its actions were on a page of their own, apart from the plugin, and for rollout schedules it repeated what that plugin's pages already do.

The plugin API gives a plugin's name and no title. Its guide has one, which the Docs page already shows people as the plugin's name.

## Alternatives

**Keep the Plugin actions page.** Every action stays reachable, but under a heading that names how IoF is built, not what the person is doing.

**The actions on the install admin's page of the plugin, `/plugins/{name}`.** That page is for install admins and is about the install, not one project; an operator has no way to it.

**A title field in the plugin interface.** It would be a second name to keep in step with the guide's, and a change to the interface every plugin builds against, for what the guide already gives.

**Every plugin that is on in the rail, whether or not it offers the person anything.** A viewer would then see entries that open to nothing they can do.

## Consequences

- The rail grows with the plugins on in a project; each entry is one the person can use.
- A plugin with no guide is named by its plugin name until it ships one.
- A plugin that adds pages of its own must be added to the list, or its actions are offered twice.
