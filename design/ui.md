# Web UI: every operator action, with confirmation

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all that the UI calls the API in-process and what it shows before a change |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | [`server/iof-server/src/ui.rs`](../server/iof-server/src/ui.rs), [`oidc.rs`](../server/iof-server/src/oidc.rs), [`people.rs`](../server/iof-server/src/people.rs) |
| Related | [Projects design](projects.md); [server design](server.md); [percentage rollout design](percentage.md); [roles design](roles.md); [Rust design](rust-client.md); [webhooks design](webhooks.md); [decision hooks design](decision-hooks.md); [custom fields design](fields.md); [plugins design](plugins.md); [rollout schedules design](rollout-schedules.md) |

## Summary

`iof-server` serves a web UI under `/ui`: HTML pages it renders itself, one stylesheet built into the binary, and no JavaScript. People sign in with OIDC single sign-on. The UI shows the flags, the groups, the devices, the change log, roles, teams and access, and does every action of the operator API that changes something, each after a page that says what the change does, and for a change to a flag how many devices it reaches. Every page reads, and every change is made, through the operator API's own routes, called in the server's process as the person signed in, so the UI can do nothing the API can't. It costs a form round trip for each change. Each page works in one [project](projects.md). This replaces version 1.8: the pages show the IoF logo, and their colours are the logo's.

## Problem

The API and `iof` cover every operator action, but reading a fleet's state through JSON is slow, and IOF-59 asks for a web UI that covers every operator action. Requirements v2 settles how: rendered by `iof-server` in Rust with little or no JavaScript and no Node build (IOF-166), people signing in with OIDC (IOF-163), their role and groups set in IoF or mapped from the identity provider (IOF-164), keys still working for scripts (IOF-165). The roles design left the sign-in flow to the web UI.

## Requirements

### Goals

- IOF-59: every operator action, and what an operator reads of flags, groups, devices and the change log.
- IOF-166: rendered in Rust inside `iof-server`, no JavaScript, no Node build; one binary and one image.
- IOF-163, IOF-164, IOF-165: OIDC sign-in, access from IoF or the provider, keys unchanged.
- IOF-194: projects, as the [projects design](projects.md) has them.
- IOF-230: webhooks and their deliveries, as the [webhooks design](webhooks.md) has them, and decision hooks, as the [decision hooks design](decision-hooks.md) has them.
- IOF-225, IOF-230: custom fields and the groups they define, as the [custom fields design](fields.md) has them.
- IOF-233, IOF-160, IOF-161, IOF-162: a person is checked by the same permission and limit rules as a key, and a refusal names the person.
- IOF-42: a person's change is logged as theirs.

### Non-goals

- **Showing the OpenAPI document** (`GET /v1/openapi.json`): it describes the API to programs, and changes nothing.
- **Disabling a person:** a person's session ends when it expires; an admin can lower their role.
- **Live updates:** a page shows the state when it was loaded.

## Constraints

| Constraint | Source |
|---|---|
| The UI uses only the public API | Unit decision, 2026-12-04 |
| One binary, one image | IOF-166; server design, "Architecture" |
| No default where a wrong one is unsafe: the operator sets the session length | AGENTS.md, "The consumer decides" |
| When IoF can't tell what a caller may do, it refuses | AGENTS.md, "Off is the safe state" |

## Design

### The API the UI calls

The UI calls `api::router_as`: the operator API's routes with the signed-in person as the caller, in place of the bearer key check. Each route checks the person's role and groups exactly as it checks a key's, so a refusal in the UI is the API's refusal, shown on the page. The OpenAPI document describes every route the UI calls, and a test checks each read's answer against the document's schema, so the UI and the Rust client read what the server sends.

The first pages needed reads the API lacked. Four routes were added, in server design v1.2:

| Route | Role | A limited caller |
|---|---|---|
| `GET /v1/flags` | viewer | Sees group settings for its own groups and device settings for the devices it reaches; the all-devices setting, kill and limits apply to every device, so it sees them |
| `GET /v1/groups` | viewer | Sees only its own groups |
| `GET /v1/people` | admin | Lists only people within its groups |
| `PUT /v1/people/{id}/access` | admin | Only a person within its groups, given groups within its own |

The roles design's "Each route" table gives what each route needs. `iof-client` gains `flags`, `groups`, `people` and `set_person_access`, and `iof` gains `flag list`, `group list`, `person list` and `person set`.

### Sign-in

The authorization code flow with PKCE (S256), configured by `[oidc]` as the roles design names it: `issuer` (https), `client_id`, `client_secret_file` (only its owner may read it), `redirect_url` (the server's `/ui/callback`; https, or http on a server with `insecure_http`), `session_seconds` (above 0, no default), and optionally `groups_claim` and `[[oidc.map]]` entries. A map needs a groups claim. Without `[oidc]`, the sign-in page says sign-in is off.

1. `/ui/sign-in/start` reads the provider's discovery document, makes a random state, nonce and verifier, stores them in `sign_ins` until a session's length has passed, sets the state in a cookie, and sends the browser to the provider.
2. `/ui/callback` needs the state in the query to equal the cookie's, takes the stored sign-in (so it is used once), exchanges the code with the client secret (HTTP basic), reads the provider's keys, and checks the ID token: RS256 or ES256 only, signed by a published key, the configured issuer, an audience holding the client ID (and `azp` equal to it when there are several), not expired, the stored nonce, and a subject.
3. The person is found by issuer and subject or added, their name taken from `name`, `preferred_username`, `email` or the subject. With `access_from = provider`, in each project the first map entry for it whose provider group the person is in sets their role and limits there; none leaves them with no role. A new person is `provider` when a map is configured, otherwise `iof` with no role. An admin's `PUT /v1/people/{id}/access` makes them `iof`.
4. A random session token goes in a cookie that is `HttpOnly`, `Secure`, `SameSite=Lax`, for `/ui` only, for `session_seconds`; `sessions` holds its SHA-256 fingerprint and expiry.

The discovery document and the keys are read at each sign-in, retried after a dropped connection, a timeout, a 5xx or a 429, with a doubling wait; the code exchange is made once. Each call is bounded by the server's `request_timeout_seconds`.

### Pages

| Page | Shows | Changes it makes | Reads |
|---|---|---|---|
| `/ui/flags` | Each flag: description, lifecycle state, kill, all-devices, group and device settings, limits and owners | Create a flag; set it for all devices, a group or a device, or to a [percentage](percentage.md) of all devices or a group; kill it and lift the kill; retry it on one device or on every device that reverted it; set its limits; delete it; add and remove owners; move it between [lifecycle states](lifecycle.md) and retire it | `GET /v1/flags` |
| `/ui/stale` | Each flag measured against what the person types in as [stale](lifecycle.md#stale-report) | | `GET /v1/stale-flags` |
| `/ui/groups` | Each group, its device count and devices | Make a group; set its devices | `GET /v1/groups` |
| `/ui/devices` | Each device: firmware, hardware, last check-in, held set, refusal, flags on, flags reverted and why, pending changes and those waiting for a restart | Remove a device by its ID | `GET /v1/devices` |
| `/ui/devices/{id}` | One device: also its first check-in, protocol version, key IDs, whether a full report is asked for, the flags it declares that IoF lacks, and how each flag resolves for it | Ask for a full report; remove the device | `GET /v1/devices/{id}` |
| `/ui/change-log` | Every change, newest first, with who (key or person) | | `GET /v1/change-log` |
| `/ui/roles` | Each role and its permissions | Make, edit and delete custom roles | `GET /v1/roles` |
| `/ui/teams` | Each team, its provider group and members | Make, rename, link, fill and delete teams | `GET /v1/teams` |
| `/ui/access` | People, and live keys, connector keys among them | Set a person's or key's role and limits; make and revoke keys; for an install admin, make people install admins and make install admin keys | `GET /v1/people`, `GET /v1/keys` |
| `/ui/decision-hooks` | For a project's admins not limited to groups: each decision hook, its timeout and its rule | Register, change and remove a hook; a new one's secret is shown once, as a new key is | `GET /v1/decision-hooks` |
| `/ui/webhooks` | For a project's admins not limited to groups: each endpoint and the events it gets | Register, change and remove an endpoint; a new one's secret is shown once, as a new key is | `GET /v1/webhooks` |
| `/ui/webhooks/{id}` | An endpoint's latest deliveries: state, attempts, answer, error and next attempt | | `GET /v1/webhooks/{id}/deliveries` |
| `/ui/fields` | The [custom fields](fields.md) of devices and flags | For a project's admins: define and remove fields | `GET /v1/fields` |
| `/ui/schedules` | Only where the [rollout schedules](rollout-schedules.md) plugin is on and granted the project: each schedule, its state, step, why it waits and its steps | Start a schedule; pause, resume and stop one. No form for a person who may set no flag | `POST /v1/plugins/rollout-schedules/actions/list` |
| `/ui/plugins` | For install admins: each plugin and whether it runs | Install one from its file, with its two limits | `GET /v1/plugins` |
| `/ui/plugins/{name}` | For install admins: one plugin's state, why it failed, its status, grant, limits and settings | Turn it on or off; set its settings, grant and limits; remove it | `GET /v1/plugins/{name}` |
| `/ui/projects` | For install admins: the projects, and the install's change log | Create a project | `GET /v1/projects`, `GET /v1/install/change-log` |

Every page but `/ui/projects` and the plugin pages shows one project, which its URL names as `?project=`, left out for the default one; forms post to the same project. The navigation lists the person's projects when there is one besides the default. A page asked for with no project, by a person with no role in the default one, goes to their first. See "In the web UI" in the [projects design](projects.md).

The Flags, Devices and device pages also show each [custom field](fields.md) value, and set them on the Flags and device pages; the Groups page shows a group's match and sets it. A group is offered the form for its devices or for its match, whichever defines it, and an empty one both.

Every page escapes what it shows. Times are shown in UTC.

The navigation links the Schedules page only where the plugin is on and granted the project, and the page answers 404 elsewhere, so with the plugin off nothing about schedules appears.

A page offers only the forms the person's permissions and limits allow, and the API checks again. A removal by ID is offered because a group or a setting can name a device that has never checked in. A role may allow a change to a group or device without `devices.read`; its page then offers the forms with the group or device typed in, and shows nothing it may not read.

### The look

The pages are the same HTML from the server, with no script and no font, and no file beyond `style.css`, the logo and the favicon. Every page is laid out in a shell: a navigation rail on the left (the project switcher, then the links, and for an install admin an Install section), a top bar with the IoF logo, the signed-in person, the light and dark switch and Sign out, and the content on a white sheet over a tinted canvas. A page with no one signed in is the sheet under the logo. The rail marks the page the person is on with `aria-current`.

`style.css` defines the colours once, as custom properties: canvas, surface, surface-muted, surface-raised, line, outline, ink, ink-muted, ink-faint, primary, on-primary, and good, warn and crit each with a soft background. No rule names a colour of its own. Each token is set for light under `:root`, and for dark under `.dark` and, for a browser that prefers dark and has made no choice, under `prefers-color-scheme`.

The colours are the logo's, as the site's (`site/static/style.css`) are, and they are listed in [`docs/assets/NOTICE.md`](../docs/assets/NOTICE.md): slate, silver, light grey, cream, near-black, and the flag green. Primary is that green, `#0b7048` on light and `#19c37d` on dark, for links, focus and primary buttons, with the text on it chosen to reach 4.5:1 (the flag green itself is only 2.30:1 on white). Slate and cream make up the canvas, surfaces, lines and muted text. Good, warn and crit are the only colours from no palette; good is blue, so that "on" is not mistaken for a primary button or a link.

The top bar shows `logo-light.svg` or `logo-dark.svg`, both in the page, and two tokens, `--logo-light` and `--logo-dark`, set with the others, say which one is displayed, so the logo follows the theme switch and the browser's preference alike. The server embeds the logo files and `favicon.ico` from `docs/assets` at build time, through a link `server/iof-server/assets` to that folder, and serves them at `/ui/logo-light.svg`, `/ui/logo-dark.svg` and `/ui/favicon.ico`; the content security policy gains `img-src 'self'`. The rail does not collapse, so `logo-mark.svg` is not used.

The switch posts `/ui/theme` with `auto`, `light` or `dark`, which sets a cookie (`iof_theme`, for `/ui`, a year) and returns to the page it came from, only when that is a path under `/ui`. The server puts `dark` or `light` on the page's `html` element from the cookie, so the choice is kept without script. A choice changes nothing but the look, so the post needs no session or form token. A page that answers a post, where a change is confirmed (the plugin install, which holds the file, included) or a key or secret is shown once, has no page to return to and holds what would be lost, so it offers no switch; the cookie's look still applies there. Pages with no one signed in follow the browser's preference.

A flag's state (on, trial, confirmed, reverted, killed, off) and a device's health (healthy, pending, reverted, refused) are small badges, text on the soft colour, with the state also in words. A test holds each text token to a contrast of 4.5:1 on each background it sits on, in both themes, and the browser tests take each page's screenshot in both.

### Changes

A form posts the change. The server answers with a page that says what it does; only a second post with `confirmed=yes` makes the API call. Nothing is changed by a GET. A confirmation outside the default project names the project.

A change to a flag that exists (`on`, `off`, `unset`, `kill`, `lift`, `limits`, `retry`, `delete`, `state` or `retire`) posts to `/ui/flags/{name}/change`, and its confirmation also says how many devices it reaches: every device that has checked in for an all-devices setting, a kill, a lift, limits or a delete; the group's devices for a group; one for a device; those that reverted the flag for a retry on all of them. Without `devices.read` it names the reach and gives no count. Every other change posts to `/ui/change` with its `action`.

A form that replaces a list or a set of values (limits, a group's devices, a role's permissions, a team's members, access) starts with what is there, so changing one part keeps the rest. Lists are one value a line, and a firmware range is `min..max` with either end left out.

Two answers are shown rather than passed over. A retry shows how many devices it was made on, since that may be none. A new key is shown on the page that answers the confirmation and nowhere else: it is not put in a URL or a cookie, the page is not cached, and posting it again is refused because the name is in use.

A plugin's file is posted to `/ui/plugins` as `multipart/form-data`, the one form that is not URL-encoded. The server checks the token and answers with the same confirmation page as any change, holding the file, so installing is confirmed like the rest (IOF-230).

### Keeping the UI whole

A test holds a table from each route of the OpenAPI document that changes something to its UI form, or to a reason it has none. It fails when the two lists differ, drives each form off the real page to its change log entry, and checks that a viewer is refused. A second test fails when the API's source routes a path, or a path answers a method, that the document leaves out.

### Safety of the pages

Each form carries a token derived from the session token (SHA-256), which another site cannot read; a post without it is refused. The session cookie is `SameSite=Lax`, so another site's post carries no session. Each answer sets a content security policy that allows only the server's own stylesheet and forms, forbids framing, and is not cached.

## Alternatives considered

- **The UI calls the API over HTTP with a key per person:** the same guarantee, but a second network hop and a key to mint and store for each session.
- **A single-page app on the API:** a Node build and JavaScript, which IOF-166 rules out.
- **htmx for partial updates:** a JavaScript file to ship and a policy to loosen, for pages that are fast to reload whole.
- **Forms generated from the OpenAPI document:** the UI would keep up by itself, but a form from a schema can't say what a change does or whom it reaches.
- **A template engine crate:** compile-time escaping, but a new dependency for a handful of pages; one escaping function, tested, does the same here.
- **Counting only the devices a change turns on:** exact, but it needs resolution for every device before the person has decided; the count of devices the change can reach is what a person weighs.

## Failure modes and risks

| Failure | Effect | Handling |
|---|---|---|
| The provider is down | People can't sign in | Keys keep working (IOF-165); the page says the provider could not be reached |
| A map entry names a group that doesn't exist | The person reaches no devices through it | Safe: an unknown group holds no devices |
| A person is removed from the provider group | They keep their access until their session ends | The operator sets `session_seconds` |
| Someone else changes a list while a person edits it | The confirmed form replaces their change | The confirmation names the whole new value, and the change log records both |
| The number shown is stale by the time of confirming | The change reaches more or fewer devices | The confirmation page is read just before the change; a device that checks in between is counted at the next look |

## Security

A person reaches only what their role and limits allow, because every call goes through the API's checks. A session can now make and revoke keys, so a stolen cookie of a person with `keys.manage` can make a key that outlasts it; the change log names the person and the key, and revoking the key ends it. A person's ID is never taken for a key's, so a person can't revoke a key that shares their ID. Session and sign-in tokens are random 256-bit values; only session fingerprints are stored. The client secret is read from a file only its owner may read. A stolen session cookie is good until it expires.

## Validation

- OIDC tests against a test provider on a local port: both signature algorithms, each refused token, PKCE and the authorization URL, the code exchange, and retries.
- UI tests drive the pages as a browser does: sign-in, a callback from another browser or used twice, expiry, sign-out, each page, limited people, the confirmation and each change, forged forms and refusals.
- The tests of "Keeping the UI whole".
- API tests of the new routes, their rows in the role table, a person as caller, and each read's answer against the OpenAPI document.

## Rollout and back-out

Version 1.9 changes the colours and the top bar, and adds three routes for the logo and the favicon, with no migration; reverting it restores version 1.8. Version 1.8 changes the markup and the stylesheet and adds the `/ui/theme` post, with no migration; reverting it restores version 1.7. Version 1.7 adds the schedules page, with no migration of its own. Version 1.6 adds the plugin pages; they need migration 0011, the [plugins design's](plugins.md). Version 1.4 adds the decision hooks page, whose migration is the [decision hooks design's](decision-hooks.md); a change a hook denies is answered with the page that shows the reason. Version 1.3 added the webhook pages; their migration is the [webhooks design's](webhooks.md). Backing it out is reverting the change; what people did through it stays, as it would from `iof`.

## Open questions

None.

## References

- [IoF requirements](../requirements/iof.md)
- [Projects design](projects.md)
- [Roles design](roles.md)
- [Server design](server.md)
- [Percentage rollout design](percentage.md)
- RFC 7636, Proof Key for Code Exchange; OpenID Connect Core 1.0, ID token validation
