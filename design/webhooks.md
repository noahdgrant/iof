# Webhooks: tell other systems what IoF did

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all what a receiver can rely on and where IoF may send |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | [`webhooks.rs`](../server/iof-server/src/webhooks.rs), [`webhooks/delivery.rs`](../server/iof-server/src/webhooks/delivery.rs), [`api/webhooks.rs`](../server/iof-server/src/api/webhooks.rs), [`0008_webhooks.sql`](../server/iof-server/migrations/0008_webhooks.sql) |
| Related | [Server design](server.md); [roles design](roles.md); [web UI design](ui.md); [projects design](projects.md); [webhooks guide](../docs/webhooks.md) |

Approved by Noah Grant's decisions of 2026-12-08.

## Summary

A project's admins register **webhook endpoints**: a URL and the events it gets. IoF writes each event to a queue in its database, in the same transaction as what caused it, and a task of its own sends the queue, so a change or a check-in never waits for a receiver. A delivery is an HTTP POST of JSON, signed with the endpoint's own secret in the [Standard Webhooks](https://www.standardwebhooks.com) headers. A failure that can pass is retried with a doubling wait. Each event has an ID that stays the same across retries, and the last deliveries of each endpoint can be read. A receiver can get an event twice and out of order.

## Problem

Another system that wants to know that a flag was disabled or reverted has to poll the API and compare. The requirements ask for webhooks (IOF-216 to IOF-220, IOF-240).

## Requirements

### Goals

- IOF-216, IOF-240, IOF-231, IOF-187: a project's admins, not limited to groups, register endpoints and choose their events; an endpoint gets only its project's.
- IOF-217: each delivery is signed with the endpoint's secret.
- IOF-218: each event has an ID.
- IOF-219: a failed delivery is retried with backoff.
- IOF-220: each endpoint's recent deliveries and failures can be read.
- IOF-351: an event for a device's first check-in.
- IOF-59, IOF-166, IOF-230: through the API, `iof` and the web UI.

### Non-goals

- **Decision hooks** (IOF-221 to IOF-224): a webhook is told, and is never asked.
- **Plugin events' sources:** IoF has no plugins yet. The event type and the function they call exist.
- **Changing a secret:** remove the endpoint and register it again.
- **Sending a failed event again by hand**, and events of the install, such as a new project.

## Constraints

| Constraint | Source |
|---|---|
| A slow or failing endpoint never delays a flag change or a check-in | This feature |
| One program and one data file | Server design, "Architecture" |
| Every request that changes something takes the server's one database connection in turn | Server design, "State and data" |
| The operator sets a value that depends on the product, such as a timeout | AGENTS.md, "The consumer decides" |

## Design

### Turning it on

Webhooks are off until the server's configuration has a `[webhooks]` table. Every value but the last is required and above 0.

| Key | Is |
|---|---|
| `timeout_seconds` | How long one attempt waits for the receiver's answer |
| `attempts` | How many times a delivery is tried |
| `first_retry_seconds` | The wait before the second attempt; each later wait doubles |
| `keep_seconds` | How long a finished delivery stays readable |
| `allow_http` | Whether an endpoint may be `http`; `false` when left out |

Without the table, registering or changing an endpoint is refused with 409. Endpoints registered before the table was taken out keep their queue, which is sent once the table is back; the server says so when it starts.

### Events

| Type | When | `data` |
|---|---|---|
| `flag.created` | A flag is created | `flag`, `name`, `description`, `created_at`, and `attachments` where a [template](templates.md) gave any |
| `flag.deleted` | A flag is deleted | `flag` |
| `flag.limits_set` | A flag's limits are replaced | `flag`, `firmware`, `hardware` |
| `flag.setting_set` | A flag is set or unset at a level | `flag`, `scope`, `value`, and `group` or `device` |
| `flag.retried` | A flag is retried | `flag`, `device`, `retried` |
| `flag.disabled` | A flag is disabled | `flag` |
| `flag.enabled` | A disabled flag is enabled | `flag`, `settings_kept`, `settings_cleared` |
| `flag.frozen` | A flag is [frozen](freezing.md) | `flag` and `devices`, how many keep it |
| `flag.unfrozen` | A flag is unfrozen | `flag` |
| `flag.state_set` | A flag is [closed or reopened](lifecycle.md) | `flag`, `state`, `from` and `devices` |
| `flag.attachment_set` | A plugin's [attachment](plugins.md#attachments) of a flag is set or removed | `flag`, `plugin`, `attachment` and `value`, null once removed |
| `device.flag_confirmed` | A report first shows a flag confirmed | `device`, `flag` |
| `device.flag_reverted` | A report first shows a revert | `device`, `flag`, `reason`, `revert_number` |
| `device.set_refused` | A report first refuses the device's set for a reason | `device`, `set`, `reason` |
| `device.first_check_in` | A check-in first records the device, a removed one included | `device` |
| `plugin.<name>` | A plugin says so, such as a schedule's step or pause | The plugin's own |

An endpoint chooses types from this list, and `plugin` for every `plugin.<name>`. The events of an operator's change also carry `by` and `by_kind`, as the change log has them. The `flag.` events are made where the change log entry is written, so a change made through the API, `iof`, the web UI or anything later makes its event. A device repeats what it holds in later reports; only the first report of a new state makes an event. `device.first_check_in` comes before the events of the report that check-in carries, and is for what may follow a new device: what its flag set depends on is a [field source](lookup.md#from-a-plugin)'s.

### A delivery

```
POST <the endpoint's URL>
content-type: application/json
webhook-id: evt_<32 hex>
webhook-timestamp: <Unix seconds of this attempt>
webhook-signature: v1,<base64 HMAC-SHA256>

{"id":"evt_…","type":"flag.disabled","created_at":<Unix ms>,"project":"default","data":{…}}
```

The signature is over `<webhook-id>.<webhook-timestamp>.<body>`, keyed with the bytes of the endpoint's secret. The secret is 32 random bytes, shown once as `whsec_<base64>`. This is the Standard Webhooks scheme, so a receiver can use one of its libraries.

A 2xx answer delivers it. A connection that fails or drops, a timeout, a 408, 425, 429 or 5xx can pass, and is retried after `first_retry_seconds`, then twice that, until `attempts` are spent. Any other answer fails the delivery at once, a redirect included, which IoF does not follow. After a failed attempt the endpoint is sent nothing for `first_retry_seconds`, so a dead receiver is not hit once per queued event.

One delivery is under way per endpoint at a time, the oldest that is due. Endpoints are independent. A retried event can arrive after a later one, so a receiver orders by `created_at` if it needs to. IoF records an attempt after it ends, so a server that stops in between sends the event again with the same ID. When the record can't be saved, as on a full disk, the delivery stays queued and the server, in memory, leaves its endpoint alone for `first_retry_seconds`. Such an attempt is not counted, so the event is sent that often until a result is saved.

### State

| Table | Holds |
|---|---|
| `webhooks` | The project, URL, chosen types, secret and the time until which a failing endpoint is left alone |
| `webhook_deliveries` | One row for each event and endpoint: the ID, type, body, state (`pending`, `delivered` or `failed`), attempts, times, the status answered and the error |

A finished delivery is dropped `keep_seconds` after its last attempt. Removing an endpoint removes its queue.

### Operator API

| Route | Does |
|---|---|
| `GET /v1/webhooks` | The project's endpoints, without secrets |
| `POST /v1/webhooks` | Registers `{url, events}` and answers the secret, this once |
| `PUT /v1/webhooks/{id}` | Replaces the URL and events; the secret stays |
| `DELETE /v1/webhooks/{id}` | Removes it and its queue |
| `GET /v1/webhooks/{id}/deliveries` | Its latest 100 deliveries, newest first |

A project has one endpoint for each URL, compared as written: registering or changing to a URL another has is refused with 409. So a registration sent twice, as by reloading the page that shows the secret, makes no second endpoint. A lost secret is replaced by removing the endpoint and registering it again.

Each needs the admin role in the project, not limited to groups (IOF-216, IOF-240). No permission grants it, so a custom role can't have it. A limit to owned flags does not refuse it, since it changes no flag. Registering, changing and removing are in the change log, which every role reads, so an entry holds the URL's scheme, host and port only: a path or query often carries a token.

`iof` has `webhook list`, `new`, `set`, `remove` and `delivery list`. The web UI has `/webhooks` and a page for each endpoint with its deliveries.

## Alternatives considered

- **Sending from the request that made the change:** a slow receiver would slow an operator disabling a flag, and a stopped server would lose the event.
- **A permission `webhooks.manage`:** a custom role could then hold it, and the requirements keep this to a project's admins.
- **A header of IoF's own:** Standard Webhooks has receiver libraries and signs the ID and time with the body.

## Security

A project's admin chooses where the server sends, an internal address included, and IoF does not filter addresses: a receiver inside the operator's network is a normal setup. IoF reads only the status of an answer, follows no redirect and never shows an answer's body, which limits what an admin learns by pointing an endpoint inward. An operator who hosts projects for people they don't trust limits the server's outbound network. URLs with a user name or password are refused. Secrets are stored as they are, since signing needs them: the database and its backups hold them. Device IDs and flag names leave the server in events.

A receiver checks the signature, refuses an old `webhook-timestamp` and drops an ID it has seen.

## Validation

- API tests register, change and remove endpoints as each role, and refuse a group-limited admin (IOF-216, IOF-240).
- Delivery tests run a receiver on a local port and a clock the test sets: signature, event types, projects apart, backoff, permanent failures and the same ID on a retry (IOF-217 to IOF-219).
- A test holds one receiver silent and makes a change and a check-in meanwhile.
- API, `iof` and web UI tests read deliveries after a success and a failure (IOF-220).

## Rollout and back-out

The migration adds two tables. An install without `[webhooks]` sees no change but a page that says webhooks are off. Backing out is removing the table from the configuration; going back to an earlier version means restoring a backup, since migrations only go forward.

## Open questions

None.

## References

- [IoF requirements](../requirements/iof.md)
- [Standard Webhooks](https://www.standardwebhooks.com)
