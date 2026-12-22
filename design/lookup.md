# Field values at a check-in: from the connector or a plugin

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all what a device with no value gets and what a plugin may do during a check-in |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | [`connector_fields.rs`](../server/iof-server/src/connector_fields.rs), [`field_source.rs`](../server/iof-server/src/field_source.rs), [`plugins/lookup`](../server/plugins/lookup) |
| Related | [Custom fields design](fields.md); [server design](server.md); [plugins design](plugins.md); [webhooks design](webhooks.md); [access levels design](roles.md) |

Approved by Noah Grant's decisions of 2026-12-14 and 2026-12-15. Built so far: the [mark of a field that must be known](fields.md#a-field-that-must-be-known), [fields the connector sets](fields.md#fields-the-connector-sets) with the check-in, where this design's rules for them now live, the place in each connector under `connectors/` to give them, [groups such a field makes](fields.md#groups-a-field-makes), [the event of a first check-in](webhooks.md#events), and the [fields a plugin sets](fields.md#fields-a-plugin-sets) with the field source that sets them at a check-in, interface 0.4.0's `supply`, `timeout-ms` and `managing-groups`, and the [decisions that build left open](lookup/decisions/2026-12-18-field-source-at-check-ins.md), one of them [amended](lookup/decisions/2026-12-21-unchanged-answers-and-plugin-reads.md); and [the lookup plugin](#the-lookup-plugin), with its settings, when it asks, the signed request, the answer and each kind of no answer, the [guide](../docs/lookup.md) with its sample service, the [decisions its build made](lookup/decisions/2026-12-20-lookup-plugin.md), and its `try` and `changed` actions with the [decisions their build made](lookup/decisions/2026-12-20-lookup-actions.md). It replaces the lookup service that was part of the server, approved the same day and never built.

## Summary

A device commonly knows its ID, firmware version and hardware revision. What an operator wants to target by, such as a release channel or a customer's tier, is in the consumer's own systems. IoF takes such values at the check-in, two ways:

- **The connector sends them** with the check-in, where the device server or gateway already knows them.
- **A plugin supplies them.** IoF calls it during the check-in. A first-party **lookup plugin** asks an HTTP service the consumer runs.

Either way that check-in's flag set follows the values, and a field either sets can be marked as one that [makes a group of each value](fields.md#groups-a-field-makes). A field can be marked as one that **must be known**: a device with no value for it gets off any flag that a group of that field turns off for someone, so a device that may be excluded is treated as excluded. The agent and the device messages do not change.

## Problem

Today someone must copy these facts into IoF with a job of their own that calls the API or imports a file, and until it runs, IoF does not know a new device's values. A flag turned on for all devices and off for VIPs reaches a new VIP.

## Requirements

### Goals

- IOF-348, IOF-349: values sent by the connector, and who sets them.
- IOF-343: a device with no value for a field that must be known.
- IOF-350: each connector IoF includes has a place to give them.
- IOF-337, IOF-338, IOF-339: values supplied by a plugin at the check-in.
- IOF-340, IOF-341, IOF-342: telling the plugin a device changed, the operator's limits, and no answer.
- IOF-344 to IOF-347, IOF-352: the lookup plugin.
- IOF-351: an event for a device's first check-in.
- IOF-363 to IOF-366: groups made from the values of a `connector` or `plugin` field.

### Non-goals

- **IoF querying a database.** It holds no database driver or credential of the consumer's.
- **Fixed fields.** IoF gives no field a meaning. A consumer names its own.
- **A field with two sources.** One source sets each field.
- **Several plugins supplying one project.** One plugin gathers from wherever the data lives.
- **Values for a device that has not checked in**, from a connector or a plugin. An [import](import.md) still brings operator-set ones.

## Constraints

| Constraint | Source |
|---|---|
| Off is the safe state | AGENTS.md |
| No default where a wrong one would be unsafe | AGENTS.md, "The consumer decides" |
| Flags are on or off; a field is never a flag's value | AGENTS.md |
| Nothing holds the database while a plugin's code runs or a check-in waits for another service | [Plugins design](plugins.md), [server design](server.md) |
| A plugin that traps, errs, hangs or passes its limits is stopped | IOF-202 |
| Old agent code stays in the field | IOF-108 |

## Design

### Where a value comes from

A device field has one source at a time, chosen when it is defined, which an [edit](fields.md#edit-a-field) can change: each device then keeps its value until the new source gives one.

| Source | Set by | In `POST /v1/fields` |
|---|---|---|
| `operator` | The API or an import | Neither member |
| `device` | The device's report ([fields design](fields.md#fields-a-device-reports)) | `"reported": true` |
| `connector` | The connector's check-in | `"connector": true` |
| `plugin` | The project's field plugin | `"plugin": true` |

At most one of the three members may be true. For a `connector` or `plugin` field, only its source sets values: an operator's or an import's value is refused, and an export leaves them out. A device shows each value's source and time, as now. Values from a connector or a plugin are not in the change log, and no [decision hook](decision-hooks.md) is asked about them, as for reported ones.

### A field that must be known

`POST /v1/fields` takes `"must_be_known": true|false` for a device field. A `connector` or `plugin` field must say which: either answer is wrong for some fields, and one of them is unsafe. For an `operator` or `device` field it is false when left out.

Resolution gains a step between the device's own setting (step 6) and its groups' settings (step 7) in the [server design](server.md#resolving-a-devices-flags):

| Step | Rule | Result |
|---|---|---|
| 6a | A group whose conditions use a field that must be known, which the device has no value for, sets the flag off, or to a percentage under 100% | Off |

With `tier` marked, and a flag on for all devices and off for the group `tier=vip`:

| Device | Gets |
|---|---|
| `tier=vip` | Off |
| `tier=standard` | On |
| No value for `tier` | Off |

So whoever supplies `tier` gives every device one, `standard` included. A field where no value means "none of these", such as a tag only testers carry, is left unmarked. The step looks only at the field: a group of `tier=vip` and `site=oslo` holds off a device with no tier, wherever it is.

The device's own setting still decides for it (IOF-9), a flag closed as kept is still on (IOF-265), and a [frozen flag](freezing.md) keeps the devices it stored (IOF-270). A [standing exclusion](server.md#standing-exclusions) that holds the device still keeps it off before all three (IOF-400). Every count and preview of what devices get applies the step. A device's page says which field that must be known it has no value for.

### From the connector

The check-in body gains an optional `fields`:

```
POST /connector/v1/devices/SN-004211/check-ins

{"report": "<base64>", "fields": {"channel": "stable", "tier": "standard"}}
```

What IoF takes from `fields`, and when, is in [fields the connector sets](fields.md#fields-the-connector-sets): it replaces what the connector set before, its absence keeps it, a name that is not such a field is ignored, and one that does not fit takes none of them without refusing the check-in.

A server without this ignores `fields`, so a connector may send them before the server is upgraded.

Each connector under `connectors/` has a place where the integrator returns a device's fields, and the [connector guide](../docs/connector.md) says when to send what (IOF-350). It is a function of the device ID that returns a map of name to value, or none when the integrator can't find them out, and returns none until they write it: `device_fields` in the Python and Rust connectors, `DeviceFields` in the Java ones. The connector asks it before each call to IoF, retries included, so the values are current when IoF applies them. When it returns none, or fails, the call leaves `fields` out; an empty map sends `{}`. It may block, so it runs off the connector's other work: on the device's own thread in the Python ones, on a blocking thread in the Rust ones, and on the calling thread in the Java ones.

### From a plugin

A plugin granted as a project's **field source** is asked at its check-ins:

```wit
variant supplied {
    /// Every value the plugin sets for the device: the server replaces them with these.
    values(list<tuple<string, string>>),
    /// The device keeps what it has.
    unchanged,
}

export supply: func(question: string) -> result<supplied, string>;
```

```
{"project":"default","device":"SN-004211","firmware_version":"1.0.0","hardware_revision":"B",
 "fields":["channel","tier"],"supplied_at":null}
```

`fields` names the project's `plugin` fields, and a project with none asks nothing. `supplied_at` is when the plugin last answered `values` for this device, or null when it never has, a removed device included. `firmware_version` and `hardware_revision` are left out when IoF does not know them. A name in the answer that is not a `plugin` field is ignored, and a value that is not text a field holds, or a name given twice, takes none of them.

**The grant** gains `field_source` with two members, both required with no default:

| Member | Meaning |
|---|---|
| `timeout_ms` | How long a check-in waits, the wait for a turn included. Above 0 and under `request_timeout_seconds` |
| `max_concurrent` | How many of these calls one server copy runs at once. Above 0 |

A project has at most one field source. A second grant naming it is refused.

**At a check-in** the server applies the report, lets the database go, calls `supply`, stores the answer, makes the groups a `plugin` field that [makes groups](fields.md#groups-a-field-makes) needs, as for a `connector` field, and resolves the device. So the set of that check-in follows the answer. If the device was removed meanwhile, or the plugin is no longer the project's field source under the grant it was asked under, the answer is dropped. Of two answers for one device, the one whose call started later is kept. For that an `unchanged` is written only while a call for the device that started earlier may still answer, which one server on SQLite knows; on PostgreSQL, where another copy may have such a call, it always is ([decision](lookup/decisions/2026-12-21-unchanged-answers-and-plugin-reads.md)). Calls for different devices run side by side, up to `max_concurrent`, each in its own instance.

**No answer is not a failure.** When `timeout_ms` passes, the server drops the call and the check-in goes on with the values the device has. The plugin is not stopped. A plugin that traps, returns an error, or passes its own `call_timeout_ms` or memory limit is stopped, as ever (IOF-202), and check-ins go on. While it is off or failed, nothing is asked and devices keep their values.

`supply` may read the operator API, `GET` routes only, and use `fetch`, storage, the clock, its settings and the log. It changes nothing but the values it answers. `status` is not asked after it.

The interface becomes version 0.4.0, with:

- the `supply` export, which [`iof-plugin`](../server/iof-plugin) answers `unchanged` unless a plugin writes it;
- `timeout-ms: option<u32>` on an HTTP request, so that a plugin can give up on a service and remember that it did;
- an action access `managing-groups`: `groups.manage`, which only a project admin has.

### The first check-in

The check-in that first records a device queues `device.first_check_in`, with the data `{"device"}`, for [webhooks](webhooks.md) and plugins that chose it. A removed device that checks in again is new again. Events are sent after the check-in, so this is for what may follow it, and `supply` is for what its flag set depends on.

### The lookup plugin

A first-party plugin, `lookup`, shipped with each release as [rollout schedules](rollout-schedules.md) is and off until a system admin installs, grants and enables it. Its settings:

| Setting | Meaning |
|---|---|
| `url` | The consumer's service: `https`, or `http` with `allow_http` |
| `secret` | Signs each request |
| `timeout_ms` | How long one request to the service may take. Set under the grant's `timeout_ms`, or the server drops the call before the plugin can record the failure |
| `refresh_seconds` | How long an answer stays good. 0 asks at every check-in |
| `retry_seconds` | How long after no answer before the same device is asked about again |
| `allow_http` | `false` when left out |

All but the last are required. Until they are set it asks nothing and its status says so. A project that needs another service takes a second copy, installed under another name.

It asks the service about a device when:

- `supplied_at` is null;
- the answer is older than `refresh_seconds`;
- `fields` names one the last request did not;
- the firmware version or hardware revision differs from what the last request said; or
- a caller said the device changed after the last request was sent;

unless a request got no answer less than `retry_seconds` ago and no caller has said since that it changed. Otherwise it answers `unchanged`.

```
POST <url>
content-type: application/json
webhook-id: lkp_<32 hex>
webhook-timestamp: <Unix seconds>
webhook-signature: v1,<base64 HMAC-SHA256>

{"project":"default","device_id":"SN-004211","firmware_version":"1.0.0","hardware_revision":"B"}
```

The headers and signature are those of a [webhook delivery](webhooks.md#a-delivery), keyed with `secret`.

```
200
{"fields": {"channel": "stable", "tier": "standard"}}
```

The plugin answers `values` with these. Everything else is **no answer**, and it answers `unchanged`: no connection, no response in time, a status other than 200, a redirect, a body that is not this shape or is over 64 KiB, or a value that is not text a field holds. A service that does not know a device yet answers 404, not an empty `fields`. There is one attempt.

Its storage keeps, for each device, what the last request said and the marks it saw, and when a request failed and the marks that one saw. A caller's mark is a new random ID in a key of the device's, or of the project's for every device, which only `changed` writes. Changing `url` marks every device.

| Action | Body | Does |
|---|---|---|
| `try` | `{"device"}` | Asks about one device and answers the status and what IoF would take and ignore, storing nothing |
| `changed` | `{"devices": [id]}` or `{"all": true}` | Marks them, each a device IoF knows, to be asked about at their next check-in |

Both need `managing-groups`, since what the service says decides which devices a group holds. A connector's key has no level and is refused (IOF-301). The web UI has both when the plugin is on; `iof plugin act` and the MCP server call them as they call any action.

The plugin is granted the projects, `field_source`, a level that reads devices, `viewer`, storage, the clock and the service's host. A guide in `docs/` sets it up and has a sample service.

### What else changes when this is built

The [server design](server.md) takes step 6a, `fields` and the wait at a check-in; the [fields design](fields.md) the sources, the mark and the groups a field makes, which takes a `plugin` field too; the [plugins design](plugins.md) the field source, interface 0.4.0 and the access; the [webhooks design](webhooks.md) the event; the [protocol design](protocol.md#connector-interface) `fields` in the connector interface.

## Alternatives considered

- **A lookup service built into the server**, as first approved. Less to install, and no plugin in the check-in's path. It puts an HTTP client, its settings, its state and six routes in the core for one way of finding values, and IOF-197 says an optional feature that can be a plugin is one.
- **Only the connector.** Little to build, and enough for a gateway that knows. A consumer whose gateway does not would have to change it to query their systems.
- **Only events:** a plugin hears of a new device and calls the API. No plugin call in a check-in, and a new device's first set is built without its values.
- **A plugin's events and storage alone**, with no call at the check-in. It can't tell a device is due before the set is built.
- **One source kind for connector and plugin.** A consumer could move between them without redefining a field, but two writers would need an order of precedence.
- **The mark on every `connector` and `plugin` field, with no choice.** Safest, and a field that only some devices have would turn flags off across the rest.
- **Drop values when the plugin gives no answer.** Nothing stale is used, but an outage would turn flags off across the fleet.
- **Stop the plugin when a check-in's wait runs out**, as for its other limits. One slow service would end lookups for every device until a system admin noticed.

## Failure modes and risks

| Failure | Effect | Handling |
|---|---|---|
| The service is down | New devices are off for flags a group of a marked field turns off; others keep their values | The plugin logs it and its status shows the last failure; `try` |
| The service is slow | A due check-in waits up to `timeout_ms` | Answers kept for `refresh_seconds`, failures wait `retry_seconds` |
| The plugin is stopped, turned off or removed | Nothing is asked; devices keep their values, however old, and new ones have none | The plugin's page shows why |
| Every check-in of the project now runs a plugin call | Slower check-ins: little when the answer is fresh, three commits instead of one when the service is asked, and one more for each new set, which every device needs at a fleet-wide change | Measured with the load harness, and published |
| A field is not marked, and its value is missing | A device that should be left out is not | The mark must be chosen |
| The service answers `{"fields": {}}` for a device it does not know | Its values are cleared | The guide says to answer 404 |
| The connector sends `{}` when it could not find out | Its values are cleared | The guide says to leave `fields` out |
| A misspelt field name | It is ignored, and the device has no value | The device's page shows what it has; `try` names what was ignored |
| The plugin's storage is full | It can't remember a failure, so it asks again at each check-in | The status shows usage against the grant |

## Security

A connector already delivers reported values; now it also sets `connector` fields, so whoever takes it over can move devices between the groups that match those, and so turn on a flag an operator set on for such a group. It can create no flag, change no setting and set no `operator` field (IOF-301). The same holds for whoever controls the service or the field plugin.

A field source runs in a check-in's path. It is installed and granted by a system admin, reaches only the hosts granted, and is held to its limits and the check-in's `timeout_ms`. The `secret` setting is readable by system admins. Field values are shown to every reader of a device, so they are no place for secrets or personal data.

## Validation

- Resolution tests of step 6a: off and percentage settings, the device's own setting, a closed and a frozen flag, a field defined later, counts and previews.
- Check-in tests of `fields`: replace, absent, cleared, ignored names, bad values, a repeated report, a removed device and each refusal of another source.
- Plugin tests with a test plugin: values, unchanged, a timeout that does not stop it, each failure that does, concurrent check-ins and a device removal while a call is held open.
- The lookup plugin against a local service: a new device's first set follows the answer; each reason to ask and no other; each kind of no answer; both actions; the signature.
- The load harness with and without a field source.

## Rollout and back-out

A migration adds the two sources, the mark and each device's `supplied_at`; existing fields keep their source and are not marked. A project that sends no `fields` and grants no field source behaves as before. Interface 0.4.0 stops each plugin built for 0.3.0 until a version built for it is installed. Going back to an earlier version means restoring a backup, since migrations only go forward.

## Open questions

None.

## References

- [IoF requirements](../requirements/iof.md)
- [Custom fields design](fields.md)
- [Plugins design](plugins.md)
- [Standard Webhooks](https://www.standardwebhooks.com)
