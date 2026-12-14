# Lookup service: ask the consumer what a device's fields are

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all what a device gets before it is looked up and whether a check-in waits |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | None yet |
| Related | [Custom fields design](fields.md); [server design](server.md); [decision hooks design](decision-hooks.md); [webhooks design](webhooks.md); [roles design](roles.md) |

Approved by Noah Grant's decisions of 2026-12-14. Not yet built.

## Summary

A project can register one **lookup service**: an HTTP service the consumer runs, which answers what a device's fields are. A device field can be defined as **looked up**. When a device checks in and IoF has no recent answer for it, IoF sends the service the device's ID, firmware version and hardware revision, stores the values it answers, and builds the flag set from them. Groups, settings and percentages take these values as they take any other. The agent and the protocol do not change.

A device that has never been looked up gets off any flag that a group of looked-up fields turns off for someone, so a device that may be excluded is treated as excluded.

## Problem

A device commonly knows its ID, firmware version and hardware revision, and nothing about who owns it or which release channel it follows. The consumer keeps those facts in its own database, which changes as devices are made and sold. Today someone must copy them into IoF, with a job of their own that calls the API or imports a file, and until it runs, IoF does not know a new device.

## Requirements

### Goals

- IOF-337: one lookup service for a project, and nothing changes without one.
- IOF-338: looked-up fields, which only the service sets.
- IOF-339, IOF-340: when a device is asked about, and that the check-in uses the answer.
- IOF-341: the operator sets every limit.
- IOF-342, IOF-343: what happens with no answer.
- IOF-344, IOF-345: signed requests, and who may manage the service.
- IOF-346, IOF-347: trying the service, and each action on every surface.

### Non-goals

- **IoF querying a database.** It holds no database driver or credential of the consumer's.
- **Fixed fields.** IoF gives no field a meaning. A consumer names its own.
- **Several services for a project.** The one service gathers from wherever its data lives.
- **Several values of one field.** A field has one value for a device, as now.
- **Asking about a device that has not checked in.**
- **Changing what operator-set and reported fields do** before a device has a value.

## Constraints

| Constraint | Source |
|---|---|
| Off is the safe state | AGENTS.md |
| The operator sets a limit that depends on the product, with no default | AGENTS.md, "The consumer decides" |
| Flags are on or off; a field is never a flag's value | AGENTS.md |
| A check-in does not hold the database while it waits for another service | Server design, "What happens at a check-in" |
| No state is held in one server copy only | IOF-243 |
| Old agent code stays in the field | IOF-108 |

## Design

### Registration

A project has at most one lookup service:

| Member | Meaning |
|---|---|
| `url` | `https`, or `http` where the configuration says `[lookup] allow_http = true`. No user name or password |
| `timeout_ms` | How long a check-in waits, the wait for a turn included. Above 0 and under `request_timeout_seconds` |
| `refresh_seconds` | How long an answer stays good. 0 asks at every check-in |
| `retry_seconds` | How long after no answer before the same device is asked about again. Above 0 |
| `max_concurrent` | How many requests one server copy has out at once. Above 0 |

All five are required, and none has a default. Registering answers a secret, once, which signs every request.

### Looked-up fields

A device field is defined as set by operators, reported by devices or looked up, and not changed later. `POST /v1/fields` takes `looked_up` beside `reported`, and refuses both together. An operator's or an [import](import.md)'s value for a looked-up field is refused, as for a reported one, and an export leaves them out. A device shows each value's `source`, which gains `lookup`, and its time.

### When a device is asked about

At a check-in, a device of a project with a lookup service and at least one looked-up field is **due** when:

- no request for it has been answered;
- its last answer is older than `refresh_seconds`;
- a looked-up field was defined after the request that was last answered;
- its firmware version or hardware revision differs from what that request said; or
- a caller said it changed after that request was made.

A due device is asked about, unless a request for it got no answer less than `retry_seconds` ago and no caller has said since that it changed.

The check-in applies the report as now, lets the database go, asks, and then stores the values and resolves the device. So the flag set of that check-in follows the answer. If the device was removed meanwhile, the answer is dropped. Of two answers for one device, the one whose request was made later is kept.

`POST /v1/lookup-service/changed` takes `{"devices": [id]}` or `{"all": true}` and marks them. It sets no value and asks nothing itself: each device is asked about at its next check-in. Changing the service's URL marks every device. An ID that has not checked in needs no mark and is ignored.

### The request and the answer

```
POST <the service's URL>
content-type: application/json
webhook-id: lkp_<32 hex>
webhook-timestamp: <Unix seconds>
webhook-signature: v1,<base64 HMAC-SHA256>

{"project":"default","device_id":"SN-004211","firmware_version":"1.0.0","hardware_revision":"B"}
```

The headers and signature are those of a [webhook delivery](webhooks.md#a-delivery), keyed with the service's secret. `firmware_version` and `hardware_revision` are left out when IoF does not know them.

```
200
{"fields": {"channel": "stable", "tier": "vip"}}
```

The answer replaces every looked-up value of the device. A field it leaves out has no value, so `{"fields": {}}` says the device has none. A name that is not a looked-up field is ignored, so one service can answer more than one project uses.

Everything else is **no answer**: no connection, no response within `timeout_ms`, a status other than 200, a redirect (not followed), a body that is not this shape or is over 64 KiB, or a looked-up field whose value is not text a field holds. Taking the rest of such an answer could drop the one value that excludes the device. A service that does not know a device yet should answer 404, not an empty `fields`.

There is one attempt. A check-in that gets no turn within `timeout_ms` asks nothing and records no failure, so the next one asks.

### With no answer

The check-in succeeds. A device keeps the values of its last answer (IOF-342), however old, and IoF records when and why the latest request failed.

A device **has no answer for a field** until a request made after the field was defined is answered. For such a device, IoF cannot tell whether it belongs to a group whose conditions use the field. So resolution gains a step between the device's own setting (step 6) and its groups' settings (step 7) in the [server design](server.md#resolving-a-devices-flags):

| Step | Rule | Result |
|---|---|---|
| 6a | A group whose conditions use a looked-up field that the device has no answer for sets the flag off, or to a percentage under 100% | Off |

With `channel` and `tier` looked up, a flag on for all devices and off for the group `tier=vip`:

| Device | Gets |
|---|---|
| Looked up, `tier=vip` | Off |
| Looked up, `tier=standard` | On |
| Never looked up, or the service down since it first checked in | Off |

The device's own setting still decides for it (IOF-9), and a flag closed as kept is still on (IOF-265). A [frozen flag](../requirements/iof.md) keeps the devices it stored (IOF-270). The device's page and `GET /v1/devices/{id}` say that the device has not been looked up, and why the last request failed.

### Who may do what

| Action | Needs |
|---|---|
| Register, change, remove, read and try the service | The `admin` role, not limited to groups, as for decision hooks |
| Say that devices changed | `groups.manage`, not limited to groups, since it changes which devices a group holds |

A connector's key is refused both (IOF-301). Removing the service is refused while a looked-up field is defined. The change log gains `create_lookup_service`, `set_lookup_service` and `delete_lookup_service`, with the URL's origin only. A looked-up value, like a reported one, is not in the change log, and no [decision hook](decision-hooks.md) is asked about it.

### Operator API

| Route | Does |
|---|---|
| `GET /v1/lookup-service` | The registration without its secret, how many devices have no answer, and the latest failure |
| `POST /v1/lookup-service` | Registers the five members and answers the secret. 409 when there is one |
| `PUT /v1/lookup-service` | Replaces the five; the secret stays |
| `DELETE /v1/lookup-service` | Removes it. 409 while a looked-up field is defined |
| `POST /v1/lookup-service/test` `{"device_id"}` | Asks about one device and answers the status, what IoF would take and the names it would ignore, storing nothing |
| `POST /v1/lookup-service/changed` | Marks devices |

`iof` has `lookup-service show`, `new`, `set`, `remove`, `test <id>` and `changed <id>... | --all`, and `field new device <name> --looked-up`. `iof-client` and the MCP server have each route. The web UI registers and tries the service on its `/fields` page, and offers the three sources when a device field is defined.

### State

| Table | Holds |
|---|---|
| `lookup_services` | The project, the five members and the secret |
| `device_lookups` | For each device, the request last answered (when it was made and what it said), the last failure and when a caller said it changed |

A looked-up value is stored with the other field values, so `group_members` reads it with no change.

### What else changes when this is built

The [server design](server.md) takes step 6a and the wait at a check-in, the [fields design](fields.md) the third source, the [roles design](roles.md) the routes, and a guide in `docs/` shows a service that verifies a request and answers it. The [connector guide](../docs/connector.md) says that a connector's own request timeout must be longer than `timeout_ms`.

## Alternatives considered

- **Do nothing: the consumer pushes with the API or an import.** It stays possible. Every consumer writes a job, and a new device is unknown until it runs.
- **IoF queries the consumer's database.** No service to write. IoF would need a driver for each kind of database, hold its credentials and depend on its schema.
- **The connector adds the values to a check-in.** No new call from IoF. Every consumer would change its connector, and whoever took over a connector could move any device into any group.
- **A plugin that fetches the values.** It needs no server change, but every consumer would write one, and it can't run before a new device's first set is built.
- **Answer the check-in at once and look up afterwards.** No wait. A new device would get a set built without its values, and a device that checks in rarely would be one check-in behind.
- **Wait only for a device with no answer,** and refresh an old one for the next check-in. Faster for a known device, and every change would then take two check-ins to reach it.
- **Drop values when the service is down.** Nothing stale is used, but an outage would turn flags off across the fleet.
- **Let the operator set allow or deny for no answer,** as for decision hooks. A wrong choice would turn a flag on for a device meant to be excluded.
- **Tell the operator to target only the devices known not to be excluded,** with no step 6a. It works today, and is easy to get wrong: "all devices on, VIP off" is the plain way to say it.

## Failure modes and risks

| Failure | Effect | Handling |
|---|---|---|
| The service is down | New devices are off for flags a looked-up group turns off; others keep their values | `GET /v1/lookup-service` shows the failure and the count with no answer |
| The service is slow | A due check-in waits up to `timeout_ms` | Answers are kept for `refresh_seconds`, and a failure waits `retry_seconds` |
| Many devices fall due at once, as after registration | Requests queue for `max_concurrent`, and some check-ins ask nothing | Those devices ask at a later check-in |
| The service answers `{"fields": {}}` for a device it does not know | The device counts as looked up and is not excluded | The guide says to answer 404 |
| The service misspells a field's name | It is ignored, and the device has no value | `test` lists ignored names |
| A device becomes a VIP | It keeps a flag until it is asked about again and checks in | `changed` asks at its next check-in |
| A lookup at check-in runs past a connector's timeout | The connector gives up, and the report is already applied | The connector guide; the next check-in asks or uses the answer |

## Security

The service decides which looked-up groups a device is in, so whoever controls it can turn on, for any device, a flag an operator has set on for such a group. It can create no flag and change no setting. A caller limited to groups that are defined by looked-up fields reaches the devices the service puts in them.

A project's admin chooses where the server sends device IDs, an internal address included, as for webhooks. IoF reads at most 64 KiB of an answer and follows no redirect. The service verifies the signature and refuses an old `webhook-timestamp`, or anyone who can reach it could read a device's fields. The secret is stored as it is, since signing needs it. Field values are shown to every reader of a device, so they are no place for secrets or personal data.

## Validation

- Check-in tests with a local service: a new device's first set follows the answer; each reason a device is due, and none other; refresh, retry and `changed`.
- Each kind of no answer keeps the last values and lets the check-in succeed.
- Resolution tests of step 6a: off and percentage settings, the device's own setting, a closed and a frozen flag, a field defined later, and a project with no service.
- A test holds the service open while other check-ins and a device removal go through.
- API, `iof`, web UI and MCP tests of each action, each role and limit, and two projects.
- The signature checked as a webhook's is.

## Rollout and back-out

A migration adds two tables and the looked-up mark, and a project with no lookup service behaves as before. Going back to an earlier version means restoring a backup, since migrations only go forward.

## Open questions

None.

## References

- [IoF requirements](../requirements/iof.md)
- [Custom fields design](fields.md)
- [Standard Webhooks](https://www.standardwebhooks.com)
