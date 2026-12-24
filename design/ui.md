# Web UI: a React application on the operator API

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all the stack, how the application calls the API and what a person sees before a change |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | [`server/iof-server/src/ui.rs`](../server/iof-server/src/ui.rs) and the modules under it, [`oidc.rs`](../server/iof-server/src/oidc.rs), [`people.rs`](../server/iof-server/src/people.rs); the application in `web/` |
| Related | [Projects design](projects.md); [server design](server.md); [percentage rollout design](percentage.md); [roles design](roles.md); [webhooks design](webhooks.md); [decision hooks design](decision-hooks.md); [custom fields design](fields.md); [plugins design](plugins.md); [rollout schedules design](rollout-schedules.md); [import design](import.md); [flag templates design](templates.md) |

Approved by Noah Grant's decisions of 2026-12-12.

## Summary

`iof-server` serves a web UI from `/`: a single-page application written in TypeScript with React, built into the server's binary. People sign in with OIDC single sign-on. The application calls the operator API's routes as the person signed in, so it can do nothing the API can't, and every change is shown before it is made. It is built for a large fleet: lists are searched and paged by the server, a flag's page shows its state across its devices and the rules that decide it, and everything can be done from the keyboard. Each page works in one [project](projects.md).

## Problem

The pages the server first rendered itself covered every operator action, but loaded every flag and device onto one page, showed nothing of a flag's state across its devices, and put every action's form in a table. A large fleet could not be run from them.

## Requirements

### Goals

- IOF-59: every operator action, and what an operator reads of flags, groups, devices and the change log.
- IOF-166: an application in the browser, served by `iof-server`; no Node.js to run it, and nothing from another host.
- IOF-163, IOF-164, IOF-165: OIDC sign-in, access from IoF or the provider, keys unchanged.
- IOF-318: search, filters, sorting and pages for every list, done by the server.
- IOF-319: each flag's state across its devices, kept up to date.
- IOF-320: what a change reaches, before it is made.
- IOF-321, IOF-322: use from the keyboard, and WCAG 2.2 level AA.
- IOF-406: one set of verbs for every action, held by a check.
- IOF-194: projects, as the [projects design](projects.md) has them.
- IOF-230: webhooks and their deliveries, as the [webhooks design](webhooks.md) has them, and decision hooks, as the [decision hooks design](decision-hooks.md) has them.
- IOF-225, IOF-230: custom fields and the groups they define, as the [custom fields design](fields.md) has them.
- IOF-295: import and export, as the [import design](import.md) has them.
- IOF-233, IOF-160, IOF-161, IOF-162: a person is checked by the same role and ownership rules as a key, and a refusal names the person.
- IOF-42: a person's change is logged as theirs.
- IOF-404: a [Standards page](#standards) that says how a project ships flags.

### Non-goals

- **Showing the OpenAPI document**: it describes the API to programs, and changes nothing.
- **Disabling a person**: a person's session ends when it expires; a project admin can lower their role.
- **Pushing changes to the browser**: the application asks again (see [Keeping pages current](#keeping-pages-current)).
- **A layout for phones**: pages stay usable on a narrow screen, and are designed for a desktop.
- **Working with JavaScript off**: the API and `iof` do everything without a browser.

## Constraints

| Constraint | Source |
|---|---|
| The UI uses only the operator API, and every read and change it needs is one a key can make too, but for what belongs to the browser's session | Unit decision, 2026-12-04; IOF-320 |
| One binary, one image, no Node.js to run either | IOF-166; server design, "Architecture" |
| An operator installs IoF with no network but their own, so the application loads nothing from another host | IOF-166, IOF-56 |
| No default where a wrong one is unsafe: the operator sets the session length | AGENTS.md, "The consumer decides" |
| When IoF can't tell what a caller may do, it refuses | AGENTS.md, "Off is the safe state" |

## Design

### The stack

| Need | Choice |
|---|---|
| Language and framework | TypeScript and React |
| Build | Vite, with npm, a lockfile and a pinned Node.js version |
| Components | shadcn/ui, whose source is copied into `web/`, on Radix primitives, styled with Tailwind |
| Pages, data, tables | TanStack Router, Query and Table |
| Command palette | cmdk |
| API client | Types generated from `openapi.json` at build time, and openapi-fetch |
| Fonts and icons | Files in the bundle, under licences that allow it. A font may also be under the SIL Open Font License |

A dependency is added only for a need these don't meet. The licence notices of what is bundled ship with the application.

### Building and shipping

The source is `web/` at the repository's root. Its build writes static files that `iof-server` embeds when it is compiled. A build of the server with no such files still succeeds, and answers a page's path by saying the UI was not built, so work on the server and its checks need no Node.js. The image, the release binaries and the published crate are built with the application, and their builds fail without it. The published crate holds the built files, so `cargo install` needs no Node.js.

The image builds the application in a stage of its own, from a Node.js image pinned by digest. Packages are installed with `npm ci --ignore-scripts`, and CI audits them. A check part `web` type-checks, lints, unit-tests and builds the application; the part `ui` drives a server built with it in a browser.

`index.html` answers a `GET` of every path that is no file and no route of the server, so a page's URL can be opened directly. A path under `/v1`, `/connector`, `/mcp` or `/api` is never a page, so an unknown route there is not found ([decision](ui/decisions/2026-12-13-serve-at-the-root.md)). A file whose name holds a hash of its content is cached for good; `index.html` and every answer of the API are not cached.

### How it calls the API

The operator API's routes are served again under `/api`, so `/api/v1/flags` is `GET /v1/flags`, called in the server's process as the person signed in (`api::router_as`). Each route checks the person's role exactly as it checks a key's, so a refusal in the UI is the API's refusal. `?project=` names the project, `default` when left out. `/v1` itself takes only keys.

`GET /api/session` answers with the person's name, their projects, their role and the permissions it grants in the project, whether they are a system admin, whether rollout schedules and webhooks are on, how often its pages [read again](#keeping-pages-current), and the token the next paragraph describes. It is a route of the UI and not of the operator API.

The session cookie is sent by the browser. Every request made with it that changes something also carries a token derived from the session token (SHA-256) in the header `X-IoF-CSRF`, and is refused without it. Another site can read no answer of `/api` and set no such header, since the server allows no cross-origin request.

### What the API gains

Each is in the operator API, its OpenAPI document, the Rust client and, where a person would use it, `iof`.

| Addition | What it does | Requirement |
|---|---|---|
| `limit` and `cursor` on the lists of flags, devices, groups, people, keys and the change log, with `q`, `sort` and filters | A page of a list, with `next_cursor` and the total. Without `limit` the whole list, as before. IoF sets no largest page | IOF-318 |
| Filters | Flags: lifecycle state, disabled, owner, a group they have a setting for. Devices: health, firmware, hardware, last check-in, group, conditions on custom fields and the firmware version. Keys: revoked. History: flag, who, action | IOF-318, IOF-418, IOF-419 |
| `GET /v1/flags/{name}` | One flag, as the list has it | IOF-319 |
| `counts` on the list of flags | Each flag's counts, as `GET /v1/flags/{name}/status` has them. The list always has each flag's last change | IOF-318, IOF-319 |
| `GET /v1/flags/{name}/status` | How many devices the flag is on for, on trial, confirmed, reverted by reason, on for and not yet reporting it, and off for and still running it (`turning_off`) | IOF-319 |
| `GET /v1/flags/{name}/reverts`, and `flag` and `state` on the list of devices | How many devices reverted the flag by reason, firmware version and hardware revision; and those devices, a page at a time | IOF-117, IOF-318, IOF-319 |
| `POST /v1/flags/{name}/preview` | Takes a change to the flag and answers how many devices it turns on and off at their next check-in, counted as an import's changes are, and for a percentage how many devices it picks of those it decides for. It needs the change's permission, changes nothing, writes no log entry and asks no decision hook. Without `devices.read` it names the reach and gives no count | IOF-320 |


### Sign-in

The authorization code flow with PKCE (S256), configured by `[oidc]` as the [roles design](roles.md#keys-people-and-sign-in) names it: `issuer` (https, or http on a loopback address on a server with `insecure_http`, as the demo image's Dex is), `client_id`, `client_secret_file` (only its owner may read it), `redirect_url` (the server's `/callback`; https, or http on a server with `insecure_http`), `session_seconds` (above 0, no default), and optionally `groups_claim` and `[[oidc.map]]` entries. A map needs a groups claim. Without `[oidc]`, the sign-in page says sign-in is off.

1. `/sign-in/start` reads the provider's discovery document, makes a random state, nonce and verifier, stores them in `sign_ins` until a session's length has passed, sets the state in a cookie, and sends the browser to the provider.
2. `/callback` needs the state in the query to equal the cookie's, takes the stored sign-in (so it is used once), exchanges the code with the client secret (HTTP basic), reads the provider's keys, and checks the ID token: RS256 or ES256 only, signed by a published key, the configured issuer, an audience holding the client ID (and `azp` equal to it when there are several), not expired, the stored nonce, and a subject.
3. The person is found by issuer and subject or added, their name taken from `name`, `preferred_username`, `email` or the subject. With `access_from = provider`, in each project the first map entry for it whose provider group the person is in sets their role there; none leaves them with no role. A new person is `provider` when a map is configured, otherwise `iof` with no role. A project admin's `PUT /v1/people/{id}/access` makes them `iof`.
4. A random session token goes in a cookie that is `HttpOnly`, `Secure`, `SameSite=Lax`, for `session_seconds`; `sessions` holds its SHA-256 fingerprint and expiry.

The discovery document and the keys are read at each sign-in, retried after a dropped connection, a timeout, a 5xx or a 429, with a doubling wait; the code exchange is made once. Each call is bounded by the server's `request_timeout_seconds`. The client follows no redirect: a provider answering with one fails the sign-in, naming where it pointed. Every endpoint discovery names, the authorization and token endpoints and the keys, must use https; only an `http://` issuer, which the configuration allows on loopback with `insecure_http`, may name `http://` endpoints, and those only on its own host and port. Any other endpoint fails the sign-in with an error that names it, before the browser or the client secret is sent there.

The sign-in page is the application's; `/sign-in/start`, `/callback` and `/sign-out` are the server's. A call answered 401 sends the person to sign in, and back to the page they were on: `/sign-in/start` takes that page as `next`, only if it is a page of the application, and a sign-in under way keeps it in a cookie. `/sign-out` ends on the sign-in page.

A sign-in that fails leads back to the sign-in page as `/sign-in?failed=<code>`, with the page it was for as `back`. The page has words for each code the server sends and shows no other text from its URL; the server's log has the detail ([decision](ui/decisions/2026-12-14-sign-in-failures.md)).

### Pages

| Page | Shows | Changes it makes | Tasks |
|---|---|---|---|
| `/flags` | A dense list, two lines a flag: name and description; a switch for on, with a freeze control beside a flag that is on or frozen; who it is on for, with a tag where it is closed, disabled, frozen, rolling out or [rolled out](#the-flag-list); the state of its devices as one bar, with how many devices it is on for, how many are on trial and how many reverted it beneath; owner; and last change. Searched, filtered and sorted | Create a flag, from a [template](templates.md#the-web-ui) where the project has any; turn it on, disable or enable it; [freeze or unfreeze](freezing.md) it; change its rollout; [import and export](#import-and-export) the project | Freeze a flag from a support case; Turn a template's flags off for a group; Roll out a template's flags by a schedule template; Ship a flag to testers, retry a revert and roll it out; Add a standing exclusion |
| `/flags/{name}` | The flag's [state across its devices](#a-flags-page), the rules that decide it, its limits, lifecycle state, owners, its flag fields (a value or "No value" for each flag field the project has, or where they are defined when it has none), the template it came from and changes | Set it for all devices, a group or a device, or to a [percentage](percentage.md); disable it and enable it; [freeze and unfreeze](freezing.md) it; retry it on one device or on every device that reverted it; set its limits and edit its flag fields, which start from its values and save with Save; add and remove owners; [close and reopen](lifecycle.md) it, and delete one made by mistake | Freeze a flag from a support case; Roll out a template's flags by a schedule template; Ship a flag to testers, retry a revert and roll it out; Add a standing exclusion |
| `/flag-templates` | Each [flag template](templates.md#the-web-ui) and what it gives a new flag, its flag fields among it, and whether the project requires one, with a link to where that is set. In the rail for those who may manage templates | Make a template; a template's name opens it, to change or delete it | Turn a template's flags off for a group; Roll out a template's flags by a schedule template |
| `/stale` | The flags that meet any of the criteria the person gives for [stale](lifecycle.md#stale-report), or every flag with its measurements; nothing before a criterion is given. The last criteria are [kept in the browser](ui/decisions/2026-12-14-group-members-and-stale-list.md) for each project | | No task yet: finding the flags to close has no test |
| `/groups` | Each group, its device count, and its devices or its match. Searched and sorted | Make a group | No task yet: the tasks so far choose a group the project has |
| `/groups/{name}` | One [group](ui/decisions/2026-12-14-group-members-and-stale-list.md): its match, and one list of all its devices, those that have not checked in among them | Add devices, typed or from a file; remove chosen ones; set its match; export its IDs | No task yet: the tasks so far choose a group the project has |
| `/device-fields` | Under Fleet, before Groups, which are made from them, for anyone with a role: each [device field](fields.md), its type, who sets its values, whether it is required (must be known), its allowed values (choices) and the groups it makes. A flag's fields are not here ([decision](fields/decisions/2026-12-18-device-fields-under-fleet-flag-fields-as-details.md)) | For a project admin: create a device field; [edit](fields.md#edit-a-field) any part of one, seeing first how many devices and which flags a change to whether it is required turns on or off; delete one | No task yet: defining a device field has no test |
| `/devices` | Devices, searched and filtered: health, firmware, hardware, last check-in, group and [conditions](server.md#conditions-on-the-list-of-devices). The filter by last check-in is "Silent for" or "Seen within" a number of minutes, hours or days, with none suggested. The URL holds the duration, not the time it began, so a link opened later still means it | Delete a device by its ID | No task yet: finding the devices of a support case has no test |
| `/devices/{id}` | One device: also its first check-in, protocol version, key IDs, held set, refusal, fields, whether a full report is asked for, the flags it declares that IoF lacks, and how each flag resolves for it and why | Set its fields; ask for a full report; delete it | No task yet: finding the devices of a support case has no test |
| `/standards` | [How the project ships flags](#standards), for anyone with a role in it, first in the rail under Govern: its standing exclusions, flag templates, decision hooks and schedule templates, each part with where it is changed and, empty, what to do first | Add and remove a [standing exclusion](server.md#standing-exclusions), for a project admin: an addition after a preview of what it turns off flag by flag and of the flags closed as kept it reaches, a removal after a preview of what it turns on flag by flag, showing a decision hook's refusal in the API's words (IOF-400) | Add a standing exclusion |
| `/history` | History: the project's change log, every change, newest first, [in words](ui/decisions/2026-12-13-change-log-names.md), with who made it and the detail on request. Searched, and filtered by flag, person and action. A flag's page leads to its part of it | | No task yet: the tasks so far read their changes in the confirmation and on the flag's page |
| `/teams`, `/teams/{id}` | Each team, its provider group and members; one team with the same | Create a team; on its page, edit its name, provider group and members together, and delete it | No task yet: giving a person access has no test |
| `/access`, `/people/{id}`, `/keys/{id}` | People, and live keys, connector keys among them; a person's role, where it comes from, last sign-in, teams, the flags they own and the change log filtered to them; a key's role, when it was made and by whom, when it was last used and the change log filtered to it. A role is shown, on the list and on a person's or key's page, as a badge of a colour of its own (viewer, editor, project admin and system admin each have one, and no role and a connector key are neutral) | Create a key; on a person's page, set their role, offered as viewer, editor and project admin, and for a system admin make them a system admin or stop; on a key's page, set its role and revoke it; for a system admin, make system admin keys | No task yet: giving a person access has no test |
| `/decision-hooks`, `/decision-hooks/{id}` | For a project admin: each decision hook, its timeout and its rule; one hook, with when it was registered | Register a hook, its secret shown once; on its page, edit and delete it | No task yet: connecting a project to the consumer's services has no test |
| `/webhooks`, `/webhooks/{id}` | For the same people: each endpoint and the events it gets; one endpoint and its latest deliveries, under its URL's [host](ui/decisions/2026-12-13-webhook-pages.md) | Register, change and remove an endpoint; a new one's secret is shown once | No task yet: connecting a project to the consumer's services has no test |
| `/project-settings` | What the project admins set about the project as a whole, and what IoF knows of it that they should see: its name, when it was created, and its [signer](projects.md#signing) as the server's configuration gives it, a key file's key ID or a signing service. In the rail, last under Govern, for the project admins; anyone with a role who opens it reads it. A later setting of the project joins it ([decision](ui/decisions/2026-12-15-project-settings-page.md)) | For a system admin, rename the project (IOF-386). Require a [flag template](templates.md#the-web-ui) for every new flag, and stop. List the project's [flag fields](fields.md), each with its choices, to anyone with a role, and for a project admin create one, edit its choices and delete it. Standing exclusions are on [Standards](#standards) | No task yet: requiring a flag template or defining a flag field has no test |
| `/schedules` | Only where the [rollout schedules](rollout-schedules.md) plugin is on and granted the project, in the rail among the [plugins' places](#a-plugins-place): each schedule, its state, step, why it waits and its steps | Create, pause, resume and stop a schedule | No task yet: the schedule of a flag is created from the flag's page |
| `/schedules/templates` | Where the rollout schedules plugin is on, to whoever may read devices: each [schedule template](rollout-schedules.md#schedule-templates), its steps, share and revert limit | Create, edit and remove a schedule template, for whoever may set any flag for all devices | No task yet: a schedule template's steps are numbers, which a task does not type |
| `/p/{plugin}` | A [plugin's place](#a-plugins-place) in the project, for anyone with a role there: the plugin's name, the title and summary of its guide, and a form for each of its actions offered on the plugin's page that the person's role may run, made from what the action [describes](plugins.md#actions) with no code for any plugin. Each form says whether the action only reads or changes what the plugin holds. A string whose choices one of the plugin's reading actions lists is a picker of their labels, read once as the form opens, and a text box while they are read or where they can't be. A flag's page has the same forms for the actions offered on a flag, with the flag filled in, except a plugin's whose own pages offer its actions. The result is shown by its described shape. A plugin that is off, or not granted the project, has a note there in place of its forms | Run an action: one that changes nothing at once, one that changes something after a confirmation that lists what it sends | No task yet: what a plugin's actions do is the plugin's own |
| `/plugins`, `/plugins/{name}` | For system admins: each plugin, whether it runs and who signed it, and the [publishers](plugin-sources.md) trusted; one plugin's state, why it failed, its status, grant, limits and settings, and where it came from | Install one from its file, a URL or a release; upgrade one from a release; turn it on or off; set its settings, grant and limits; delete it; trust a publisher, once its key's fingerprint is shown, and stop trusting one | No task yet: installing a plugin has no test |
| `/projects` | For system admins: the projects, and the install's change log. A project is renamed in its settings | Create a project | No task yet: setting up a project has no test |
| `/docs`, `/docs/{name}`, `/docs/plugins/{plugin}` | For anyone, signed in or not: IoF's [guides](#guides), each with its title and a line on what it is about, then the guides of the plugins the project is granted, each marked as its plugin's; a search over them that shows where each matched; one guide. In the rail under Help | | No task yet: the guides are read, not a task |
| `/release-notes`, `/release-notes/<version>` | For anyone, signed in or not: IoF's [release notes](#release-notes), one release at a time, the one the server runs first. In the rail under Help, after Docs | | No task yet: the release notes are read, not a task |

Every page but `/projects` and the plugin pages shows one project, which its URL names as `?project=`, left out for the default one. The choice is in the URL, so choosing a project in one tab can't move a change made in another. A page asked for with no project, by a person with no role in the default one, goes to their first. Times are shown in UTC.

A page offers only the actions the person's role allows, and to an editor no change on a flag they don't own; the API checks again. A removal by ID is offered because a group or a setting can name a device that has never checked in.

### A page for each thing in a list

Every list opens the page of the thing a row names, and the changes to it are buttons on that page, as on a flag's ([decision](ui/decisions/2026-12-22-a-page-for-each-thing-in-a-list.md), IOF-59, IOF-230). A list row has no "•••" menu; its first cell is a link, so that a person, the keyboard and the palette reach the page the same way. A "•••" is only for an item that a page lists and that has no page of its own: a flag's schedules and a plugin's publishers. A page's buttons follow the permission the change needs and a person who may not make it sees no button. A key's page and a person's page show what the Access page's lists show, and so need the permission to see who has access, `keys.manage` or `people.manage`: without it the page says so and shows nothing of the key or person.

A team's page has its Edit, which sets the name, the provider group and the members in one dialog; the members are found by typing part of a name, and each chosen person or key is a chip that removes itself. A person's page and a key's page each read the change log filtered to its holder by ID (`by_kind` and `by_id`), a page at a time as History is, and a key's page says when it was last used, which the server notes at most once a minute. A person's page also lists the teams they are in and the flags they own.

### Standards

`/standards` says how the project ships flags, from top to bottom, for anyone with a role in it (IOF-404, [decision](ui/decisions/2026-12-18-standards-page.md)). It is the first page under Govern, before History. Under its heading a line says the page reads from which devices no flag reaches to how a flag rolls out. Four numbered parts follow, each a heading with where it is changed beside it in small type, a line on what the part is, and a card:

1. **Standing exclusions**, "Changed here, by the project's admins · members in Groups": a table of each group, linked to its page for whoever may read devices, with who added it and when under it, the devices it holds, why, and how many of the project's open flags it keeps from closing as kept, with a Remove button at the end of the row for whoever may remove it. The counts come from `GET /v1/standing-exclusions`, which gives them to a caller with `devices.read`. The line under the heading adds how many devices they hold together. Add exclusion is beside the heading for whoever may add one, and disabled where the project has no group. With no exclusion, the card says what one is for, or with no group, to create a group in Groups first. Adding and removing are confirmed after their previews, as the [dialogs](#changes-and-confirmation) of every change are.
2. **Flag templates**, "Changed in Flag templates": a card saying, with a Required or Not required tag, whether every new flag comes from a template, set in Project settings; then a table of each template, linked to the templates page, with when it was made, what it gives a new flag, a label in bold before each part, and, where the rollout schedules plugin is on and the person may read devices, a Rollout column. It shows the schedule template whose `chosen_in` names the template, linked to the schedule templates page, with its steps as a ladder of shares and "Attached by the plugin rollout-schedules"; one the plugin's `missing` names, marked as missing, since a schedule created for its flags is then refused; or says a schedule created for its flags is given its steps. With no template, the card says what one gives and where to create and require one, with Create flag template for whoever may manage templates.
3. **Approval**, "Changed in Decision hooks, by the project's admins": the line says how many decision hooks approve each change that can turn a flag on, and that turning one off is never held back. A table lists each hook by its URL and ID, and each plugin granted as one, as "The decision hook of the plugin" and its name, with its timeout and what happens with no answer, refusing tagged crit; under it, that all are asked at once and one refusal refuses the change. With none, the card says a change takes effect as soon as it is made, with Register decision hook. Then a card of two lists: what is asked first, and what is never asked because it only moves devices toward off or grants access, as [what is asked about](decision-hooks.md#what-is-asked-about) has them. A person who may not read the hooks sees the lists, a line that only the project's admins see which services approve changes, and no link.
4. **Schedule templates**, "Changed in Rollout schedules › Schedule templates", only where the plugin is on: each schedule template, linked to its page, its steps as a ladder with each wait, the share that must confirm and the revert limit, and Chosen in, the flag templates whose rollout chooses it, from the plugin's own answer ([rollout schedules design](rollout-schedules.md#schedule-templates)). With none, the card says to create one and choose it in a flag template, with Create schedule template for whoever may manage them. A person who may not read devices is told they can't see them.

Above the parts, a strip of four short facts counts what is set up: the devices no flag reaches and their groups, what new flags start from, how many decision hooks approve, and how many schedule templates there are, the last only where the plugin is on. It is hidden while no part has anything, and the line under the heading then adds that each part says what to do first.

### The flag list

The list is read without its device counts, which take longer on a large fleet, and the counts of the page are then read in one call. A bar says it is being counted until then, or that it could not be, and no change waits for it. A count nobody waits for any more is stopped. A flag is said to be rolled out only by counts of the rules it has now ([decision](server/decisions/2026-12-14-counts-in-the-flag-list.md)). A person without `devices.read` sees no bar, and one who may not read the change log no last change.

A flag is **rolled out** when its settings turn it on for all devices, none turns it off, at least one device has it on, and none is on trial, is yet to report it or has reverted it, so every one that has it on has confirmed it. It is then ready to close. A flag is **disabled** when an operator has disabled it.

The list shows active flags, and closed ones, as kept or as dropped, where the person asks for them.

A [frozen](freezing.md) flag has a snowflake and the word Frozen, in the list, where the snowflake is the button that unfreezes it, and on its page, and is said to be on only for the devices that had it. It is never said to be rolled out. Its settings are shown as unused, and can still be changed: the confirmation says that the change does nothing until the flag is unfrozen. Freezing says how many devices keep the flag, how many of those the settings would turn off, and how many others they would have given it to. Unfreezing says how many devices turn on and off, and the settings the flag returns to.

A person who may set limits for every device has a box on each flag of the list, and one that chooses the page's, to choose flags across pages; an editor can choose only those it owns. **Narrow limits** takes the firmware and hardware to hold the chosen flags to, and shows each flag's limits before and after and how many devices it turns off before it is confirmed. A refusal names each flag that would be left nowhere to run, and nothing is changed ([narrowing many flags](server.md#narrowing-limits), IOF-371 to IOF-373).

### Import and export

Import and Export are on the flag list ([decision](ui/decisions/2026-12-14-import-from-the-flag-list.md)). Export saves what `GET /v1/export` answers, byte for byte, as `iof-<project>.json`. Each is offered to whoever the [import design](import.md#who-may) says may use it. The file goes to the server's import routes and nowhere else.

A file is chosen or dropped, read once, and sent to the [dry run](import.md#the-dry-run). Its answer is shown before anything can be confirmed:

- **What the changes mean, and not their list.** They are grouped, what takes most away first: flags set for fewer devices, flags set for more, flags set for different ones, flags that stay disabled or frozen, new flags, other changes to flags, groups, field values and fields. Each group says how many it has, and those numbers are together at the top.
- **The changes first, then the devices.** [The counts](import.md#the-counts) are asked for as soon as the changes are shown, with nothing to press, and a line says that the devices are being counted ([decision](import/decisions/2026-12-14-counts-after-the-changes.md)). Every flag then says in the same words how many devices it turns on for or off on, a closed or reopened one too. The counts only add: nothing shown moves, goes or loses the focus, so a heading says what the file sets, which stays true where no device is reached. Flags that only their groups reach follow all the rest, and the line at the top says how many they are. The import can be confirmed at any time.
- **Why there is no number is said.** When counting fails the line above the changes says why and offers to count again. Where the project changed meanwhile the file is compared again and the dialog says so. Someone who may not see devices is told that, and nothing is asked.
- **What a flag ends as decides its group.** A setting of a flag that is disabled, frozen or closed as dropped after the import turns nothing on, and is shown as unused.
- **A fleet is counted.** A flag's setting for many devices is one line with a few of their IDs, and field values are counted by value. A group lists its first few, and a line its first few names, with the rest on request: the devices that leave a group are not in the file. Each has its line in the file.
- **The server's warnings are said where they matter:** the devices that still declare a flag about to be dropped, by firmware version, and the flags that stay disabled or frozen because an import never enables or unfreezes one.

Confirming sends the same bytes with the dry run's `digest`. On 409 nothing was imported, and the dialog shows a new dry run in place of the old and says why, also where the changes read the same and only what devices have before them is different. It does the same when no answer of the server came back, a proxy's 504 included, so the person sees whether anything is left to import. Where that dry run fails too, the dialog goes on saying that the import may have been made, and offers to compare again. It can't be closed while an import runs, so the outcome is always seen. A refused file is shown with the lines around the one at fault, and can be corrected and chosen again.

### A flag's page

Under the flag's name, the page starts with a bar of how far the flag reaches, from IoF's own states (IOF-59, IOF-319, IOF-230): no device, some groups or devices, a percentage of all devices, every device, then closed as kept or dropped. The marker sits where the flag's settings reach, with how many devices the rules turn it on for, and the bar names that stage in words as well as in colour. A frozen or disabled flag keeps the marker where its settings reach, and the bar says in one sentence who froze or disabled it, when, and what that does: a frozen bar shows the stages after the marker hatched, a disabled one strikes the reached part through. A running schedule of the flag is said on the bar, with its step and what lets it take the next, and the bar warns that a change by hand pauses it.

Beside it the bar offers the next step, each through a dialog the page has already, and only the steps the person may take: a group first, where the flag reaches no device; a schedule, where the rollout schedules plugin is on, or a share of all devices, once groups have it; a higher share, then every device; and closing it, kept first, once every device it is on for has confirmed it. Where something keeps the flag from ever being rolled out, the bar says what and offers closing as it is: a group or device set off, which the title names ("On for every device, except 1 group"), a standing exclusion, no device that declares it, or a person who can't read devices. Someone offered no step on an active flag, frozen, disabled or not, such as a viewer or an editor on another team's flag, is told who takes them, its owners and admins, not what to do next. A frozen flag offers unfreezing, a disabled one enabling, and neither a rollout step. With a schedule running, pausing it is one of the steps, and a paused one offers resuming. A closed flag gets no primary step: the bar says how many devices still run firmware with its check, and offers reopening and disabling. A closed flag that is disabled is shown as disabled, since it is off on every device however it was closed, and offers enabling. A team's own stages, such as testers then field test, are not IoF's, and are not on the bar; a plugin could add them later. The bar sits above a closed flag's banner. The header keeps its buttons, so freezing, enabling, disabling and reopening can be on both; on the bar each is named with the flag's name, as the flag list names them, and only the header's is offered to the palette. The bar's creating, pausing and resuming of a schedule are offered to the palette by the Schedules section below ([decision](ui/decisions/2026-12-18-a-reach-bar-on-a-flags-page.md)).

The bar shows one schedule, and a flag can have one for all devices and one for each group. So where the rollout schedules plugin is on and the flag is active, a Schedules section below the flag's settings lists each running or paused schedule, as the Rollout schedules page does: whom it is for, its state, its steps and the one it is at, the share that must confirm, why it waits, and Pause or Resume as a button and Stop in the row's menu, for whoever may set the flag for whom it is for, the one for all devices first. A frozen flag offers no Resume. With none, it says no schedule is running. Create asks whether a new schedule starts from a schedule template or is custom, and preselects the schedule template the flag's rollout names; the page shows the rollout no other way, and an active flag's rollout is set from `iof`, the MCP server, or once the flag is closed. Each is offered to the palette with whom it is for. Create opens the bar's dialog for another schedule, such as one for a group, and is the one the palette offers; the bar offers none of its schedule steps there. The rollout has no section of its own beside it, as the plugin's other attachments would ([decision](ui/decisions/2026-12-21-no-generic-forms-beside-a-plugins-own-controls.md)).

Below the bar is the flag's state across its devices: one bar and a count each for confirmed, on trial, not yet reported and reverted, and why devices reverted it. It says apart how many devices the rules turn the flag on for now and how many last reported it on, since a device the rules turn off goes on running the flag until it checks in. While any do, it says how many.

Below are the rules that decide what a device gets, in the order the [server design](server.md#resolving-a-devices-flags) resolves them: the project's [standing exclusions](server.md#standing-exclusions), with how many declaring devices each keeps off and a link to where they are kept, closed as dropped, disabled, unsupported devices, reverted, closed as kept, individual devices, device groups (off wins), all devices, and otherwise off. Each rule holds its own controls, so a person changes a rule where they read it. A rule that does nothing for this flag is shown as not in use.

The reverted rule says what the devices that reverted the flag have in common, so that a cause shared by many stands out however many there are: how many gave each reason, run each firmware version and are each hardware revision, the most first, from [one counting read](server.md#a-flags-reverts). A version or revision leads to those devices. The first few devices follow, each with its reason, firmware version and hardware revision, in the order of the counts above, then its last check-in and its retry, and a link to the Devices page filtered to the flag's reverted devices has the rest, a page at a time. The Devices page shows that filter as a chip that clears it ([decision](ui/decisions/2026-12-14-a-flags-reverts-at-any-scale.md)).

Each [attachment](plugins.md#attachments) a plugin on in the project declares, and each one the flag has, is a section of its own under the attachment's title, showing its value by its schema or that it is not attached. A person who may set the flag's fields attaches, edits and detaches it there; the form is made from the schema as an action's input is, and the plugin's refusal is shown in it. One whose plugin is off is marked so, and can only be detached. While rollout schedules is on, an active flag's rollout has no section of its own: Create picks it. A closed flag, which takes no schedule, has no Schedules section and keeps its Rollout section. A flag template's form has the same section for each, saved with the rest of the template (IOF-403).

### Changes and confirmation

Choosing a change opens a confirmation that says what it does and, for a change to a flag, how many devices it turns on and how many it turns off at their next check-in, or that it changes no device, from the preview route ([decision](ui/decisions/2026-12-14-what-a-change-does-to-devices.md)). It never gives the size of the change's target as what it changes. A percentage, wherever it is chosen or shown, gives the number of devices it picks of those IoF knows now, and only the share of devices that check in later, since each device's place comes from a hash of its ID: "Picks 4 of the 60 remaining devices IoF knows now. About 10% of devices that check in later get it." For all devices those are the remaining devices, which no group or device setting decides for; a group's row gives its size as the devices in the group. Only confirming calls the API. A confirmation outside the default project names the project. In a confirmation that turns something off or removes it, the focus starts on Cancel. A refusal, a decision hook's included, is shown in the confirmation with the API's message. Each change is made on its own.

A control that replaces a list or a set of values (limits, a group's conditions, a team's members, access) starts with what is there, so changing one part keeps the rest. A flag's limits and fields are read again as their dialog opens. A form of limits, a flag's, a flag template's or the new-flag form's, has a row for each firmware version or range and one for each hardware revision, with Add firmware and Add hardware revision below them; with no hardware rows it says the flag works on any hardware. An empty hardware row is dropped when saved, and a revision given twice is named and holds the form back.

A new key or secret is shown in the answer to its creation and nowhere else: it is held in memory only, and leaving the page loses it. A retry shows how many devices it was made on, since that may be none.

### Keeping pages current

While a tab is visible, the application reads what it shows again every `refresh_seconds`, set in the server's `[ui]` table, 10 when left out and never at 0, and whenever the tab gains focus. `/api/session` says how often ([decision](ui/decisions/2026-12-14-refresh-from-the-session.md)). A value that changed is updated where it stands, and nothing a person is typing is replaced. A dialog whose change replaces a set says so when that set has changed since the dialog opened, and for a flag's limits and fields holds the change until the person starts again from what is there. A read that fails leaves what the page shows.

A read that costs the server much is not made again on a timer. The stale report measures the whole fleet, so it is made when the page opens or a criterion changes. History reads again only the newest changes, unsearched and unfiltered: another page of it, a search or a filter is read when it is asked for. Neither are the names a box suggests read again.

### The keyboard

`Ctrl K` (`Cmd K` on a Mac) opens a command palette that finds flags, devices, groups and pages by part of their name, and [offers the changes](ui/decisions/2026-12-14-command-palette.md) that apply to the page. The server searches, and answers a few of each kind. A change chosen from the palette is confirmed like any other.

In a list, `/` searches, `J` and `K` move and `Enter` opens. `Escape` goes back or closes. `?` lists the shortcuts. The shortcuts of a single key do nothing while a person types or a dialog is open, and can be turned off in the account menu, as WCAG 2.2 asks. The choice is kept in the browser.

A page the person goes to takes the focus on its heading, where the link that led there is gone.

### The look

The application follows the LaunchDarkly-style mockup, `research/spikes/web-ui-mockups/launchdarkly-style.html` ([decision](ui/decisions/2026-12-13-launchdarkly-look.md)): its colours, type, rail, page header, filters, tables and controls. A dark rail on the left, in both themes, which stays in place as the page scrolls in a wide window, holds the project switcher, the pages under headings, Release, Fleet, Govern, which starts with Standards, and Help, showing only those that exist, and for a system admin an Install section, with who is signed in at its foot, as one button with their name and, in plain text below it, their role, a system admin named as one in place of their role in the project, which opens the account menu: the theme, the keyboard shortcuts, the licences and signing out; the content is beside it. Lists are dense tables in a card, a row one line, with the pages of the list at its foot. A box that suggests what to type, such as a group, a device or a flag, is a combobox of the application's own in the look of the other controls, never the browser's `<datalist>`: what is typed filters the suggestions, the list opens under its box, and it follows the ARIA combobox pattern, so the arrow keys move through it, Enter picks and Escape closes it. The mark in the rail is the logo's, and `docs/assets` stays its one source. There is a light and a dark theme: the browser's preference until the person chooses, and the choice is kept in the browser.

Colours are tokens defined once, the mockup's, with good, warn and crit for states, and the type is IBM Plex. A role's badge reuses them, with the primary colour, to tell the four roles apart wherever a page shows one: viewer, editor, project admin and system admin each have one, and a holder with no role is neutral. A system admin's is the primary colour, filled, since crit would read as an error. A state is always written in words as well as coloured, and so is a role. A test holds each text token to 4.5:1 on each background it sits on, and the edge of a field and the current page's mark to 3:1.

A button has no trailing ellipsis, and on a page about one thing does not repeat its name: a flag's page has Close, Disable and Delete.

What the [mockups](../research/2026-12-12-web-ui-mockups.md) show that IoF does not have is not specified by them.

### One set of verbs

The web UI, `iof`'s commands and help, the MCP server's tools and the documents name each action with one verb from this list ([decision](ui/decisions/2026-12-18-one-set-of-verbs.md), IOF-406):

| Verb | For |
|---|---|
| Create | a thing with a name and a page of its own: a flag, a flag template, a group, a schedule template, a schedule, a webhook, a decision hook, a field, a team, a key, a project |
| Edit | changing a thing's own parts, such as its name, its rules, its limits or a team's name, provider group and members together |
| Delete | getting rid of such a thing, a device and an installed plugin included |
| Add, Remove | putting an existing thing into a list, or taking it out, such as a group's devices, a flag's owners, a template's group settings, a field's choices and the standing exclusions |
| Turn on, Turn off, Pause, Resume, Stop, Close, Reopen | moving between states |
| Set | giving a value, or a whole list at once: a flag's setting, a key's or a person's access, a field's values, a plugin's settings, the members of a group |
| Save | the button of a dialog that submits an edit |

Other verbs name actions of their own, not another word for one of these, and stay: Enable and Disable, Freeze and Unfreeze, Import and Export, Install and Upgrade of a plugin, Revoke of a key, and Preview. New, Change, Update and Start are never the verb of an action.

The verbs part of the checks holds the web UI to the list from the sources (`scripts/check-verbs.py`): it fails naming the file, the line and the word for a label in `web/src` that starts with New, Change, Update or Start, or with Remove of a thing that has a page of its own, or Delete of what a list holds, read from `offer=`, `aria-label=`, `title=`, `placeholder=`, `label=`, an object's `label:`, and the own text of a button, a menu item and a dialog's title. A form field's `label=` names the value it takes, not an action, so it is left out. A thing named before another noun, as in "Remove a group's devices", is what a list holds. A bare Remove or Delete it cannot tell alone, so a dialog's title, which names what it acts on, carries the verb it checks, and one control, such as a dialog and its button or a button and what the palette offers for it, that says both Remove and Delete fails it. The docs part runs the same script over the documents, for a button they name, but in the BLE connector's example app, which has buttons of its own, and for an `iof` command whose verb is New, Update, Change or Start, or one `iof` no longer has.

### Keeping the UI whole

Each browser test that drives an action to its change log entry is marked with the routes the action calls, and fails if its browser made no accepted request to one of them. `tests/ui/test_routes.py` fails when the OpenAPI document has a route that changes something and neither a marked test nor a reason to have no action (`tests/ui/routes.py`), so a new route fails it until the UI has the action. The tests of each page check that a viewer is offered none of its changes. A test of the API fails when its source routes a path, or a path answers a method, that the document leaves out.

Those tests prove each action can be done; the [task tests](#tasks) prove a person can find how to do a whole task.

### Tasks

Each task below is a browser test in `tests/ui/test_web_tasks.py` that does it from start to finish with only what the pages show ([decision](ui/decisions/2026-12-18-task-tests.md), IOF-59, IOF-230). It signs in, follows links and presses buttons, and types no URL. It types only into a box that takes free text and that the test declares, such as a name, a description or a search, and chooses every other value from what the page offers: typing into any other box fails it, and so does choosing what the page does not offer (`tests/ui/journey.py`). It counts each page of the application it reaches after sign-in, the one it lands on included; a change of the query alone is the same page, and a dialog is none. Each test states its budget of pages, what the task takes once the pages it passes through have landed, and fails past it naming the pages, so a change that puts a step behind another page fails it. Each test states the pages it passes through too, in their order and as the Pages table names them, and fails at its end when it went through others. `tests/ui/test_journey.py` shows each of these failures.

| Task | Test | Pages | Through |
|---|---|---|---|
| Freeze a flag from a support case | `test_freeze_a_flag_from_a_support_case` | 2 | `/flags`, `/flags/{name}` |
| Turn a template's flags off for a group | `test_turn_a_templates_flags_off_for_a_group` | 2 | `/flags`, `/flag-templates` |
| Roll out a template's flags by a schedule template | `test_roll_out_a_templates_flags_by_a_schedule_template` | 3 | `/flags`, `/flag-templates`, `/flags/{name}` |
| Ship a flag to testers, retry a revert and roll it out | `test_ship_a_flag_to_testers_retry_a_revert_and_roll_it_out` | 2 | `/flags`, `/flags/{name}` |
| Add a standing exclusion | `test_add_a_standing_exclusion` | 3 | `/flags`, `/standards`, `/flags/{name}` |

Each row of the [Pages](#pages) table names the tasks it serves in its last column, or says why no task serves it yet. `tests/ui/test_tasks_doc.py` holds this table and that column to the tests. It fails naming the task or the page when a task here has no test or two rows, a test is of a task not here, a budget or the pages here are not its test's, a task passes through more pages than its budget, a page a task passes through does not name the task, a page names a task that does not pass through it, or a page names no task and gives no reason. So a new page says which task it serves.

### A plugin's place

Each plugin that is on and granted the project, and has actions offered on the plugin's page that the person's role may run, has a place at `/p/{plugin}` and an entry in the rail under Release, for anyone with a role in the project (IOF-230, IOF-393). Under Release the built-in pages come first: Flags, Flag templates and Stale flags. The plugins follow, sorted by title: each plugin's place, and the pages of a plugin that has its own, so Rollout schedules follows Stale flags. The palette offers each place with the pages.

A place is named by the title of the plugin's guide, its `#` heading, and by the plugin's name where it has none; it links to the guide on the Docs page. The plugin API has no title of its own, and the guide is what the Docs page already lists under that title.

A plugin whose own pages offer its actions has no place and no generic form for them. The list of such plugins is one named list in `web/src/plugin-actions/own-pages.ts`, each with the rail page whose label names it; rollout schedules is the first. Nor does a flag's page give it generic forms: the page's own controls offer what its actions do there, the reach bar and the Schedules section for rollout schedules ([decision](ui/decisions/2026-12-21-no-generic-forms-beside-a-plugins-own-controls.md)).

The entry shows only while its plugin is on in the project. A link to a place after the plugin is turned off, when it is not granted the project, or when it offers the person nothing there, shows a note that says so, not an error ([decision](ui/decisions/2026-12-18-plugin-actions-where-the-plugin-is.md)).

### Every operator action

The ui-reach part of the checks holds IOF-59 and IOF-230 from the sources, before any browser runs (`scripts/check-ui-reach.py`). It fails when `web/src` calls neither an operation of `openapi.json`, read and changing alike, nor an action a plugin under `server/plugins/` declares in `describe()`. Every plugin action goes through the one operation `actPlugin`, so the operations alone would not show a missing one. A call is a method and a path given as a string, as `operator(project).GET("/v1/flags", …)` does. An action is called with its name as a string: as the action of a call of `actPlugin`, in a file that names the plugin, or, when that call takes its action from a parameter of the exported function it is in, as that argument of a call of that function, as the rollout schedules pages call `act(…, "schedule-template-list", …)`. A call of either that gives the action any other way, such as in a variable, fails the check naming its file and line, so a page that picks among actions calls each with its own string. A test file calls nothing, and a file that only puts an action in words, as the change log does, in a type, as `schedule.ts` does, or in a comparison or a state, does not call it. The check reads a plugin's actions from the `actions` field `describe()` builds, leaving out comments and `#[cfg(test)]` items, when they are `Vec::new()` or `vec![…]` of `action("<name>", …)` and `Action { name: … }` items, and fails naming the plugin when they are made another way or changed after, so none goes unseen. The generic form reaches every action of every plugin, since each describes what it takes, where it goes and what it answers (IOF-393): the check counts every action reached when a call of `actPlugin` takes both the plugin and the action from a variable, in a file that calls `GET /v1/plugin-actions` and names no plugin as a string, as `web/src/plugin-actions/actions.ts` lists the actions and its `run` takes them from the listed action. Without that list in the same file, or in a file that names a plugin, such a call fails as any other call that gives its action in a variable.

What the web UI does not reach is listed in `scripts/checks/ui-reach/unreached.txt`, one line each, in byte order, with the reason: `operation <operationId>: <reason>`, `action <plugin>/<action>: <reason>`, or `plugin <plugin>: <reason>` for a plugin only the tests install. To add an exception, add its line; the check names any it finds without one. An entry for something the web UI calls, or for nothing, fails the check, so the list only shrinks: the change that adds the call takes the entry off.

### Not for production

On an install whose configuration sets `not_for_production`, such as the demo image's, a banner above every page, the sign-in page included, says the install is only for trying IoF. The server writes the setting into each page it serves, in the `iof-not-for-production` meta element, so the application knows it before anyone signs in. The setting is off by default, and then no banner shows ([decision](server/decisions/2026-12-21-demo-scenarios.md)).

### Guides

The Docs page reads the [guide routes](server.md#guides) (IOF-396, IOF-399). Its pages are in a frame of their own beside the rail's: a person signed in sees the rail, and anyone else a bar with the logo and a way to sign in, and is not sent to sign in, since `/api/v1/guides` and `/api/v1/guides/{name}` answer without a session. A plugin's guide is listed for a person signed in. A guide is shown from its `content` with the application's own elements, so its text is never rendered as HTML; a link to another guide opens it here, in the same project, and one to a part of a guide scrolls to it. Nothing on these pages asks another host (IOF-166).

The Docs pages and Release notes are centred beside the rail, at most 1100 pixels wide, and a guide's column is up to 860 pixels, set in 16-pixel type. In a table a word breaks only where it must and code in a cell never does, so a setting's name stays on one line; a table wider than its column scrolls by itself ([decision](ui/decisions/2026-12-19-release-notes-and-a-wider-docs-page.md)).

A guide reads as documentation ([decision](ui/decisions/2026-12-18-guides-as-documentation.md)). Its text is set for reading, the paragraph under its title says what it is for, and a paragraph of the guide's own, not in a list or a quote, that opens with a whole sentence in bold, the way a guide writes a warning, is a callout. Each heading below the title has a link to itself beside it, outside the heading's name. A guide with three or more h2 and h3 headings has an "On this page" list beside it on a window at least 1100 pixels wide, which stays in view and marks the section being read: the last whose heading has passed near the top of the window, or the last at the end of the page. Each code block shows its language and a button that copies its text, without the line break that ends it, from the guide's parts, and says it copied until it loses focus or a moment after the pointer leaves it; and its tokens are coloured by the theme: Prism, loaded for the languages the guides use, splits it into tokens that are shown as text, and code in another language is plain. A block whose language is `mermaid` is drawn by the Mermaid library at its strict security level, loaded as chunks of its own only by a guide that has one; its drawing is SVG text that is parsed as XML, kept with only the SVG elements of shapes, text, links and what they refer to, no handler and no link that runs anything, and its styles set one property at a time, as the content security policy allows. A diagram is named by its own `accTitle` and `accDescr`. The code stays shown until it is drawn and when it can't be.

The Docs page shows IoF's guides by the groups the [guide routes](server.md#guides) list, in their order, and takes each group's name, summary, goal and start guide from them, so it names no guide or group of its own but Migrate, whose card is of its own kind. It opens with "Where do you want to start?": a card for each group that has a goal, in the groups' order, with the group's name and its goal, the whole card a link to the group's start guide. Under the cards, "Coming from another flag tool? Migrate your flags" links to the Migrate group. Each group then follows under its name and summary: its start guide as a card marked Start here, with its title and its line on what it is about, then the group's other guides as a compact list, two columns on a window at least 900 pixels wide and one on a narrower one, each by its title and its line. No guide's file name is shown. Migrate is one card of links, each named by the tool its guide leaves. The plugins' guides follow under a heading of their own, each marked as its plugin's. A search lists its matches across every group, each marked with its group or its plugin, and clearing it brings the groups back.

```
Docs                                                   [ Search the guides      ]
IoF's guides, as of the version this server runs.

Where do you want to start?
+--------------+ +--------------+ +--------------+ +--------------+ +--------------+
| Group A      | | Group B      | | Group C      | | Group D      | | Group E      |
| Its goal ... | | Its goal ... | | Its goal ... | | Its goal ... | | Its goal ... |
| Start guide →| | Start guide →| | Start guide →| | Start guide →| | Start guide →|
+--------------+ +--------------+ +--------------+ +--------------+ +--------------+
Coming from another flag tool? Migrate your flags →

Group A  Its summary.
+---------------------------------------------------------------------------+
| [Start here]                                                              |
| The start guide's title                                                   |
| Its line on what it is about ...                                          |
+-------------------------------------+-------------------------------------+
| Another guide's title               | Another guide's title               |
| Its line ...                        | Its line ...                        |
+-------------------------------------+-------------------------------------+

... each other group the same ...

Migrate  Its summary.
+---------------------------------------------------------------------------+
| Each converter reads another tool's flags and writes an import file; it   |
| changes nothing in either. Pick the tool you leave:                       |
| Tool         Tool         Tool         Tool         Tool         ...      |
| ------------------------------------------------------------------------- |
| Each tool's guide says what its converter reads and what it leaves out.   |
+---------------------------------------------------------------------------+

The project's plugins' guides
+---------------------------------------------------------------------------+
| A plugin's guide's title  [The plugin]                                    |
| Its line on what it is about ...                                          |
+---------------------------------------------------------------------------+
```

### Release notes

Release notes, under Help after Docs, shows what each release of IoF changed, one release at a time, up to the version the server runs. The `iof-guides` crate builds the repository's `CHANGELOG.md`, which the release writes, into the server beside the guides and splits it into its releases, and the page reads them from the [release notes routes](server.md#guides) with no session, so it is in the Docs pages' frame and anyone may read it ([decision](ui/decisions/2026-12-19-release-notes-and-a-wider-docs-page.md), IOF-396).

It opens on the release the server runs, and `/release-notes/<version>` is each release's own address. Beside the notes, every release is listed, newest first, with its day, a mark on the one the server runs, and Breaking on each that has a breaking change, so a person upgrading over several releases sees which to read. The list scrolls by itself. On a window with no room beside the notes a box to choose from takes its place. Only the release shown is loaded, since the whole changelog grows with every release.

A release's notes are its `content`, shown as a guide's is, with its breaking changes first and a link to every change on GitHub. An entry leaves out its commit, the issue it closed and its requirement IDs, which say nothing to a person who runs IoF, and keeps the link to its change request. Nothing on the page asks another host.

### Safety of the pages

Every answer of the UI and of `/api` sets a content security policy: scripts, styles, images, fonts and connections from the server only, forms to the server only, no framing and no base URL, with a nonce made for each page for the components that add a style element. No script is inline and none is built from a string. `nosniff`, `no-referrer` and `DENY` framing headers stay.

## Alternatives considered

The [decision](ui/decisions/2026-12-12-react-app.md) says why each of these lost: server-rendered pages with htmx, a Rust front end in WebAssembly, another JavaScript framework, keys or cookies on `/v1`, saving several edits at once, and committing the built files.

## Failure modes and risks

| Failure | Effect | Handling |
|---|---|---|
| The provider is down | People can't sign in | Keys keep working (IOF-165); the page says the provider could not be reached |
| A map entry names a group that doesn't exist | The person reaches no devices through it | Safe: an unknown group holds no devices |
| A person is removed from the provider group | They keep their access until their session ends | The operator sets `session_seconds` |
| The server was built without the application | There is no web UI | `/` says so; release builds fail without it |
| A tab left open across an upgrade asks for a file that is gone | A page does not load | The application reloads itself once |
| Someone else changes a list while a person edits it | The confirmed change replaces theirs | For a flag's limits and fields, the dialog holds the change once the page has read theirs. The change log records both |
| The count shown is stale by the time of confirming | The change turns more or fewer devices on or off | The preview is read when the confirmation opens; a device that checks in later is counted next time |
| Counting what has not yet reported is slow on a large fleet | A flag's page is slow | The count is made on each read, [beside check-ins](server.md#reads-beside-check-ins), which do not wait for it; an operator can raise `refresh_seconds` |

## Security

A person reaches only what their role allows, because every call goes through the API's checks. Script running in the application's page could act as the person, so the content security policy allows only the server's own files, the application never renders a string as HTML (a lint rule), and its packages are pinned, installed without their install scripts and audited. The session cookie is `HttpOnly`, so script can't take it away. A session can make and revoke keys, so a stolen cookie of a person with `keys.manage` can make a key that outlasts it; the change log names the person and the key, and revoking the key ends it. A person's ID is never taken for a key's. Session and sign-in tokens are random 256-bit values; only session fingerprints are stored. The client secret is read from a file only its owner may read.

## Validation

- OIDC tests against a test provider on a local port: both signature algorithms, each refused token, PKCE and the authorization URL, the code exchange, retries, an endpoint over plain HTTP refused, and a redirect not followed.
- API tests of the session routes, the CSRF header, the new reads, pages and filters, and the preview, their rows in the role table, a person as caller, and each answer against the OpenAPI document.
- Browser tests of each page and change in both themes: sign-in, expiry, sign-out, each role, refusals, the keyboard alone, an accessibility check of every page, and no request to another host.
- The tests of "Keeping the UI whole", the check of "Every operator action", and the task tests of "Tasks".
- Unit tests of the application's logic.

## Rollout and back-out

The application replaced pages the server rendered itself under `/ui`, which are removed. Nothing redirects the old paths: IoF has no users yet. An install that registered `/ui/callback` with its provider registers `/callback`, and `redirect_url` changes with it. There is no migration: backing out is reverting the change, and what people did through it stays.

## Open questions

- **A comment on a change**, shown in the change log, as the mockup has. It would be a new requirement.

## References

- [IoF requirements](../requirements/iof.md)
- [Projects design](projects.md)
- [Roles design](roles.md)
- [Server design](server.md)
- [Percentage rollout design](percentage.md)
- [Web UI mockups](../research/2026-12-12-web-ui-mockups.md)
- RFC 7636, Proof Key for Code Exchange; OpenID Connect Core 1.0, ID token validation
- [Web Content Accessibility Guidelines 2.2](https://www.w3.org/TR/WCAG22/)
