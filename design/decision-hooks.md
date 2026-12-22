# Decision hooks: ask another service before a change takes effect

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all which changes are asked about and what happens with no answer |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | [`decision_hooks.rs`](../server/iof-server/src/decision_hooks.rs), [`api/hooks.rs`](../server/iof-server/src/api/hooks.rs), [`0009_decision_hooks.sql`](../server/iof-server/migrations/0009_decision_hooks.sql) |
| Related | [Server design](server.md); [roles design](roles.md); [web UI design](ui.md); [webhooks design](webhooks.md); [projects design](projects.md); [percentage rollout design](percentage.md); [decision hooks guide](../docs/decision-hooks.md); [plugins design](plugins.md); [templates design](templates.md) |

Approved by Noah Grant's decisions of 2026-12-08.

## Summary

A project admin registers **decision hooks**: HTTP services, each with a timeout and a rule for when it does not answer. Before a change that can turn a flag on takes effect, IoF asks every hook of the project, and one denial refuses the change. A change that can only move devices toward off is never asked about. Requests are signed as webhooks are. The database is let go while the hooks decide, so no check-in waits for them, and a flag that changed meanwhile refuses the change that waited.

## Problem

An operator may have rules IoF does not know, such as a release freeze or a ticket that must be approved. A [webhook](webhooks.md) only tells after the fact. The requirements ask for decision hooks (IOF-221 to IOF-224).

## Requirements

### Goals

- IOF-221, IOF-240, IOF-231: a project admin registers and manages the project's hooks, which are asked before a change takes effect.
- IOF-222: a denial refuses the change, and its reason is shown and recorded.
- IOF-223: each hook has an operator-set timeout and rule, with no default.
- IOF-224, IOF-372: a change that can only move devices toward off, narrowing many flags' limits among them, is never asked about.
- IOF-390: a setting given to many flags is asked about flag by flag, and one denial refuses it whole.
- IOF-59, IOF-166, IOF-230: through the API, `iof` and the web UI.
- IOF-404: the hooks, plugins among them, and what is asked and never asked, on the [Standards page](ui.md#standards).

### Non-goals

- **Schedules** (IOF-215): IoF ships none yet. A plugin that changes a flag is asked about like any caller (IOF-205).
- **Approvals that wait for a person:** a hook answers within its timeout.
- **Changing a secret:** remove the hook and register it again.

## Constraints

| Constraint | Source |
|---|---|
| Every request that changes something takes its turn at the database: on SQLite the server's one connection, on PostgreSQL its project's turn or the install's ([decision](server/decisions/2026-12-21-turns-by-project-and-refusing-overload.md)) | Server design, "State and data" |
| Off is the safe state | AGENTS.md |
| The operator sets a timeout, and there is no default where a wrong one would be unsafe | AGENTS.md, IOF-223 |
| A request is given up after `request_timeout_seconds` | Server design, "The edge" |

## Design

### What is asked about

Only a change that can turn a flag on is asked about. One that can only move devices toward off never is (IOF-224).

| Change | Asked when | Type |
|---|---|---|
| Set a flag `on` or to a percentage | The share is above the target's own setting, or, with none there, above what its devices get without it. A group's `off` replaced by a percentage, `0%` included, also counts the settings of the other groups that hold one of its devices as its share, since a percentage leaves a device it does not take in to them (IOF-57; [decision](decision-hooks/decisions/2026-12-17-an-import-is-judged-by-what-it-leaves.md)) | `flag.setting_set` |
| Remove a setting (`unset`) | The removed share is under 100% and under what the target's devices get once it is gone | `flag.setting_set` |
| Remove a device, which removes its own settings | One of them is `off` and the all-devices setting takes the device in. One question for each such flag | `flag.setting_set`, as an `unset` |
| Replace a flag's limits | The new limits admit a firmware version or hardware revision the old ones did not, or an agent before protocol version [2, 1] can be sent the new firmware limits and not the old ([decision](server/decisions/2026-12-16-limits-older-agents-cannot-be-sent.md), IOF-98) | `flag.limits_set` |
| Enable a flag | Always | `flag.enabled` |
| Retry a flag | Always | `flag.retried` |
| [Close a flag as kept](lifecycle.md), or reopen one closed as dropped | Always | `flag.state_set` |
| Unfreeze a [frozen flag](freezing.md) | Always | `flag.unfrozen` |
| Remove a [standing exclusion](server.md#standing-exclusions) | For each flag it turns on for some device, all in one round as an import's changes are, with `group` and `turns_on`, the devices it turns on; one denial refuses it, and a removal that turns nothing on asks nothing (IOF-400) | `standing_exclusion.removed`, a question that is no webhook event |
| Let a device out of a [standing exclusion](server.md#standing-exclusions)'s group, through its listed devices, its match or a device's operator-set values | For each flag it turns on for some device it lets out, all in one round, with `groups`, the `change` that lets them out and `turns_on`; one denial refuses it, and an import asks about the settings it brings to turn a flag on, as for any change of who its groups hold (IOF-400) | `standing_exclusion.left`, a question that is no webhook event |
| Edit a [field that must be known](fields.md#a-field-that-must-be-known) so that it need not be | For each flag it turns on for some device with no value, all in one round, with `field` and `turns_on`; one denial refuses the edit, and one that turns nothing on asks nothing (IOF-407) | `field.may_be_unknown`, a question that is no webhook event |
| Add a standing exclusion | Never (IOF-224, IOF-400): it only turns devices off | |
| Set `off`, set `0%` other than in place of a group's `off`, lower a percentage, freeze, disable or delete a flag, close it as dropped, reopen one closed as kept | Never (IOF-224) | |
| [Narrow the limits of many flags](server.md#narrowing-limits) | Never (IOF-224, IOF-372): it only narrows, so it can only move devices toward off | |
| [Give many flags one setting](server.md#setting-many-flags) | For each flag, when setting it alone would be asked, all in one round as an import's changes are; one denial refuses the whole change (IOF-390) | `flag.setting_set` |
| Create a flag [from a template](templates.md) | For each setting of the template that turns devices on, as on a flag with none, before the flag exists (IOF-357) | `flag.setting_set` |
| Create a flag that is off everywhere | Never | |
| Any other edit of a field, marking it as one that must be known among them | Never (IOF-224): it turns no flag on, or changes only who groups hold | |
| Keys, people, roles, teams, owners, groups and their devices, projects, webhooks, decision hooks | Never (IOF-221) | |

`on` counts as 100%. A percentage takes in the same devices at every target, so shares can be compared. What a target's devices get without its setting is:

| Target | Without a first setting | Once a setting is removed |
|---|---|---|
| All devices | Off | Off |
| A group | The all-devices setting when every other group that holds one of its devices sets the flag `on`, and else none: another group's `off`, or a percentage that leaves a device out, keeps it off whatever all devices say (IOF-57; [decision](decision-hooks/decisions/2026-12-17-an-import-is-judged-by-what-it-leaves.md)) | The highest of the all-devices setting and the settings of the other groups that hold one of its devices |
| A device | What its groups and then the all-devices setting give it, or nothing when a standing exclusion holds it | The same |

A [field that must be known](fields.md#a-field-that-must-be-known) holds devices off that no group is known to hold. So a device it holds off gets nothing without its own setting, and once the setting of a group using such a field is removed, any other group's setting may turn one on: the removed share counts as 0, and every other group's setting is among what its devices get.

So a first 50% on a group is not asked about where all devices are `on` and no other group of its devices sets the flag otherwise, and removing an all-devices setting never is. A removed device is in no group afterwards, so only the all-devices setting counts for it. A device that only its group held off comes back with what all devices get: group membership is access, which is never asked about.

An [import](import.md) is asked about as the changes it makes, and one denial refuses all of it (IOF-277). It is one change, so it is also judged by what it leaves ([decision](decision-hooks/decisions/2026-12-17-an-import-is-judged-by-what-it-leaves.md)). Where the project has a hook and the file changes who a group holds, by its members, its conditions or the field values that meet them, each device's answer for each flag is worked out with the project as it is and as the file leaves it, as [the counts](import.md#the-counts) do, as if the device declared every flag: for the devices the file lists in a group or gives values, or for every device when it changes a group's conditions, which can also let go a device that a [field that must be known](fields.md#a-field-that-must-be-known) held off. A setting that turns a flag on for a device that had it off is asked about, where its own change is not: one the file changes at its line, and one it leaves as it stands, at the line that changes who its group, or else the device, holds. Its question has `regrouped: true`. Where several of a device's groups turn the flag on, the first by name is asked about, since any one of them is enough to turn it on. A device that the flag's own changes in the file, such as wider limits or a reopening, turn on with its groups and values as they are, and through the same setting, is asked about as those changes, which are asked about themselves. A hook registered while the file is compared, so not asked about this, refuses with 409 any import that changes who a group holds, whether or not it turns a device on. A file that turns no device on asks nothing of this (IOF-224), and a change of members made alone, through the API, is never asked about (IOF-221).

A hook is asked only about a change that IoF would otherwise make: the caller's access and the request are checked first.

### The question

```
POST <the hook's URL>
content-type: application/json
webhook-id: dec_<32 hex>
webhook-timestamp: <Unix seconds of this attempt>
webhook-signature: v1,<base64 HMAC-SHA256>

{"id":"dec_…","type":"flag.setting_set","created_at":<Unix ms>,"project":"default","data":{"flag":"new-radio","scope":"all","value":"on","by":"alice","by_kind":"key"}}
```

The headers and the signature are those of a [webhook delivery](webhooks.md#a-delivery), keyed with the hook's own secret. `data` has the fields of the webhook event of the same type, but for what is known only once the change is made: `settings_cleared` of an enabled flag and `retried` of a retry. A question about a flag created from a [template](templates.md) also has `template`, its name (IOF-356). A question about a flag that has plugins' [attachments](plugins.md#attachments), or would get them from its template, also has `attachments`, each `{plugin, name, value}` (IOF-403). A question about a setting that an import's changes of who groups hold bring to turn a flag on also has `regrouped: true`: its value may be what is stored, and the devices the import gives it are why it is asked.

The answer is a 2xx whose body is `{"allow": true}`, or `{"allow": false, "reason": "…"}`. Other fields are ignored. A reason is cut to 500 characters and its control characters become spaces.

Anything else is **no answer**: no connection, no response within `timeout_ms`, another status, a redirect (which IoF does not follow), a body that is not a decision or is over 64 KiB. A dropped connection, a 408, 425, 429 or 5xx is asked again with the same ID, up to three attempts in all, with a short doubling wait, all within `timeout_ms`.

### The verdict

The project's hooks are asked at once, so a change waits no longer than the longest timeout. The whole server has at most 16 questions out at a time, plugins' included, so that they can't run it or a hook out of sockets; the others wait their turn, and a hook's timeout starts when its question has one. A request that makes many changes, such as an import, asks about a few at a time, and the first denial ends the asking. An import that the hooks can't decide whole within the request is refused with 408: a change that was never asked about is not one without an answer, so no rule applies to it. Nor does one apply when the server could not ask: it had no file, buffer, port or memory for a connection in any attempt, or the database did not give it the plugin. That says nothing of the hook, so any such change, an import's or not, is refused with 503 whatever the rule, and the change log records no denial. The change is refused if any hook denies it, or gives no answer and has the rule `deny`. The API answers 403 with each such hook's ID, the origin of its URL and why:

```
the decision hook 1 (https://decide.example.net) denied the change: release freeze
```

`iof` prints it and exits 1, and the web UI shows it in the confirmation. The change log records `deny_change`, with the flag, the change and each hook's reason, under the caller's name (IOF-222). A change that goes through while a hook with the rule `allow` gave no answer records `hook_unanswered` the same way.

### Plugins as hooks

A [plugin](plugins.md) granted as a decision hook is asked beside the registered hooks, with the same question, and its denial refuses the change the same way (IOF-206). It has no URL, secret or signature: the server calls it. Its `on_no_answer` rule, with no default, stands for its answer while it has failed. A refusal names it as `the decision hook of the plugin "<name>"`, and the change log's `hooks` entry has its `plugin` name where an HTTP hook has `id` and `url`.

### While the hooks decide

The request reads what it needs, ends its transaction, asks, and starts another. In the new one it loads the caller again and repeats the route's checks, so a key revoked, a session ended, or a role, device or ownership lost while the hooks decided refuses the change (IOF-73, IOF-173). If the flag was set, limited, disabled, enabled, retried, closed, reopened, deleted or created again in between, or the template it is created from was changed or deleted, or the device the change is for was removed, the change is refused with 409 and the caller tries again. So an approved `on` never lands after, and undoes, an `off` made while it waited. A device removal is also refused with 409 when a setting made meanwhile would turn on a flag no hook was asked about. A hook registered, changed or removed meanwhile counts from the next change.

### State

| Table | Holds |
|---|---|
| `decision_hooks` | The project, URL, secret, `timeout_ms`, `on_no_answer` and when registered |

### Operator API

| Route | Does |
|---|---|
| `GET /v1/decision-hooks` | The project's hooks, without secrets, and as `plugins` each plugin turned on and granted as one of its decision hooks, with its `timeout_ms`, the time limit of one of its calls, and `on_no_answer` (IOF-206, IOF-404) |
| `POST /v1/decision-hooks` | Registers `{url, timeout_ms, on_no_answer}` and answers the secret, this once |
| `PUT /v1/decision-hooks/{id}` | Replaces the three; the secret stays |
| `DELETE /v1/decision-hooks/{id}` | Removes it |

Each needs a project admin (IOF-221, IOF-240). The three fields are required. `on_no_answer` is `allow` or `deny`, and `timeout_ms` is above 0 and under the server's `request_timeout_seconds`, or the request would be given up before the rule could apply. The server warns at start when a registered hook no longer fits under it. A project has one hook for each URL. The change log records `create_decision_hook`, `edit_decision_hook` and `delete_decision_hook`, with the URL's origin only.

A URL is `https`, or `http` where the configuration says so. Decision hooks have no off switch: one that is registered is asked.

```toml
[decision_hooks]
allow_http = false   # the default
```

`iof` has `decision-hook list`, `new <url> <timeout-ms> <allow|deny>`, `set` and `remove`.

### In the web UI

`/decision-hooks` lists the hooks, and registers, changes and removes them, for a project admin. The [Standards page](ui.md#standards) lists them for the same people with the plugins granted as one, beside what is asked about and what never is. The form for a new hook has no timeout or rule filled in.

## Alternatives considered

- **Asking inside the change's transaction:** every check-in would wait for the slowest hook, since there is one database connection.
- **Queueing the change until the hook answers:** the caller would not learn the outcome, and a late `on` could follow the flag being disabled.
- **Applying an approved change over a newer one:** the last write would win, which is not safe when the newer one turned the flag off.
- **A config table that turns hooks off:** a rule the project admins set would stop applying without anyone seeing it.

## Security

A hook can stop a project's flags from being turned on, and never stops them being turned off. A project admin chooses where the server sends, an internal address included, as for webhooks. IoF reads at most 64 KiB of an answer and follows no redirect. The status and the reason of an answer are shown to the caller of the change and kept in the change log, which every role reads, so a hook should put no secret in a reason. URLs with a user name or password are refused, and only a URL's origin is shown in errors and the change log. Secrets are stored as they are, since signing needs them. A service verifies the signature and refuses an old `webhook-timestamp`.

Whoever can manage a project's hooks can remove them, which needs a project admin.

## Validation

- API tests ask a local service about each kind of change in the table, and about none of the others, with a service that denies everything and one that never answers (IOF-221, IOF-224).
- An API test narrows many flags' limits with a hook that denies everything: it is not asked and the narrowing is made (IOF-372).
- An API test sets a group off on many flags with a hook that denies everything, which is not asked, and on, which is asked about each flag it can turn on and changes none (IOF-390).
- With a hook that denies everything, an import that adds a device to a group set `on`, in the file or as stored, or gives it a value that puts it in one, or takes it out of a group set `off` where all devices are `on`, or changes a condition so that a field that must be known no longer holds it off, is refused whole, each asked about the setting that turns it on, at its line; one that widens a flag's limits is asked about the limits only, but about a group's setting too where the device's new group turns it on, as when it leaves one group set `on` for another; one that adds a device only to a group set `off`, or to one with no setting where all devices are off, is made unasked; and one whose group's new condition a device comes to meet while the hooks decide is refused with 409 (IOF-221, IOF-224, IOF-277).
- Tests cover allow, deny with a reason, a timeout and an unreachable service under each rule, an answer that is no decision, retries and signatures (IOF-222, IOF-223).
- Tests hold a hook open, then turn the flag off, remove the device, or take away the caller's key, session, permission, group, device or ownership, and then allow.
- API, `iof` and web UI tests manage hooks and refuse a viewer and an editor (IOF-240).

## Rollout and back-out

The migration adds one table, and a project with no hook sees no change. Backing out is removing the hooks; going back to an earlier version means restoring a backup, since migrations only go forward.

## Open questions

None.

## References

- [IoF requirements](../requirements/iof.md)
- [Standard Webhooks](https://www.standardwebhooks.com)
