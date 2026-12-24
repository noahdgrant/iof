# IoF server: resolve, sign and deliver each device's flags

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all resolution order and the signer |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | [`server/iof-server`](../server/iof-server) |
| Related | [Percentage rollout design](percentage.md), [projects design](projects.md), [protocol design](protocol.md), [agent design](agent.md), [research](../research/2026-11-18-iot-feature-flags.md), [roles design](roles.md), [web UI design](ui.md), [webhooks design](webhooks.md), [decision hooks design](decision-hooks.md), [MCP server design](mcp.md), [custom fields design](fields.md), [import design](import.md), [plugins design](plugins.md), [templates design](templates.md) |

Approved by Noah Grant's decisions of 2026-12-08 and 2026-12-09.

## Summary

One Rust program holds flags, groups, settings and each device's reported state. At each check-in it works out the device's flags, signs a new set only when the result changed, and returns it. It uses SQLite, so a self-hosted install is one program and one data file, and it runs as a single copy. Disabling a flag waits for the signer, and a busy fleet will eventually need PostgreSQL.

## Problem

IoF's requirements need a service that decides, for each device, which flags are on, and that explains what each device is doing (IOF-5 to IOF-14, IOF-20 to IOF-22). The [protocol design](protocol.md) fixes the messages and says nothing about how the server decides, stores, signs or exposes them. No flag platform found in the [research](../research/2026-11-18-iot-feature-flags.md) does per-device signed delivery, so the server is new.

## Requirements

### Goals

- IOF-1, IOF-4, IOF-5 to IOF-11, IOF-94: flags, groups and settings at three levels, with a fixed order of precedence.
- IOF-34, IOF-35, IOF-70 to IOF-72: disable, enable and the restore option ([why they are called that](../requirements/iof/decisions/2026-12-14-disable-and-enable.md)).
- IOF-74 to IOF-81, IOF-98, IOF-99: version and hardware limits.
- IOF-368 to IOF-373: limits given when a flag is created, [narrowing](#narrowing-limits) one set of limits by another, and narrowing the limits of many flags in one change.
- IOF-389 to IOF-391: [setting many flags](#setting-many-flags) in one change, chosen as narrowing chooses them.
- IOF-400: [standing exclusions](#standing-exclusions), groups every flag of a project is off for.
- IOF-404: the counts the [Standards page](ui.md#standards) shows of each standing exclusion.
- IOF-30, IOF-116, IOF-117: a flag IoF knows was reverted stays out of that device's set until retried.
- IOF-12, IOF-13, IOF-14, IOF-95, IOF-96: devices appear at first check-in and can be removed.
- IOF-15, IOF-19, IOF-113, IOF-114, IOF-126: new sets only when the content changed, and a full report on request.
- IOF-20 to IOF-22, IOF-88, IOF-111, IOF-112: operators see each device's state, what is pending, and why a flag is off or refused.
- IOF-36 to IOF-39, IOF-134, IOF-135: sets are signed, by a key file or a signing service.
- IOF-40 to IOF-42, IOF-73, IOF-120: operator and connector keys, a change log.
- IOF-43, IOF-44: everything is available through an API and a command-line tool that uses only that API.
- IOF-53, IOF-54, IOF-56: at least 100 devices, no fixed maximum, self-hosted.
- IOF-414, IOF-415: a [health check](#health) for a load balancer.
- IOF-416, IOF-417: [stopping](#stopping) without failing a request.
- IOF-248 to IOF-250: a load harness, whose results each release publishes.
- IOF-55, IOF-121: Apache-2.0, in Rust.
- IOF-186 to IOF-194: projects, as the [projects design](projects.md) has them.
- IOF-57, IOF-180 to IOF-185: percentage rollout, as the [percentage rollout design](percentage.md) has it.
- IOF-216 to IOF-220: webhooks, as the [webhooks design](webhooks.md) has them.
- IOF-221 to IOF-224: decision hooks, as the [decision hooks design](decision-hooks.md) has them.
- IOF-227 to IOF-229: an MCP server, as the [MCP server design](mcp.md) has it.
- IOF-225, IOF-226, IOF-237, IOF-238, IOF-240: custom fields, as the [custom fields design](fields.md) has them.
- IOF-275 to IOF-278: import and export, as the [import design](import.md) has them.
- IOF-353 to IOF-359: flag templates, as the [templates design](templates.md) has them.

### Non-goals

- **A web interface** (IOF-59), which the [web UI design](ui.md) has.
- **Health gates** (IOF-58) and **a hosted service** (IOF-63): planned after the MVP.
- **Running several copies of the server:** needs PostgreSQL, which comes later.
- **Roles**: the [roles design](roles.md).
- **Message formats and connector rules:** the protocol design.
- **Anything on the device:** the agent design.

## Constraints

| Constraint | Source |
|---|---|
| A flag set is built per device and signed with one key | Protocol design, IOF-37 |
| Set numbers only increase: on SQLite from the server's clock and the last number issued, on PostgreSQL from a sequence started at the clock ([decision](server/decisions/2026-12-21-turns-by-project-and-refusing-overload.md)) | Protocol design |
| A change reaches a device only at its next check-in | IOF-35 |
| Operators run IoF themselves, with no outside service | IOF-56 |
| A signing service may be slow or unreachable | IOF-134 |

## Architecture

```mermaid
flowchart LR
    O[Operator or CLI] -->|operator API| S[IoF server]
    C[Connector] -->|check-in| S
    S --> D[(SQLite)]
    S -->|sign| G[Signer: key file or signing service]
```

| Part | Responsible for |
|---|---|
| IoF server (`iof-server`) | Both APIs, resolution, set building, report handling |
| Command-line tool (`iof`) | Calling the operator API, nothing else |
| Signer | Listing key IDs and signing bytes |
| SQLite file | All state |

## Design

### Projects

Everything below happens within one project, as the [projects design](projects.md) says: the flags, groups, settings and devices a route or a check-in reads and changes are that project's, and no other's.

### Resolving a device's flags

For one device and one flag, the first matching step decides:

| Step | Rule | Result |
|---|---|---|
| 1 | The flag isn't declared by the device's firmware | Unsupported, left out (IOF-13, IOF-14) |
| 1a | A [standing exclusion](#standing-exclusions) of the project holds the device | Off, left out (IOF-400) |
| 2 | The flag is [closed as dropped](lifecycle.md#a-closed-flag) | Off, left out (IOF-265) |
| 3 | The flag is disabled | Off, listed as disabled |
| 4 | The device's hardware revision isn't in the flag's limits | Off, left out |
| 5 | IoF knows the device reverted the flag, and no retry exists | Off, left out |
| 5a | The flag is [closed as kept](lifecycle.md#a-closed-flag) | On (IOF-265) |
| 5b | The flag is [frozen](freezing.md) | On for a device the freeze keeps, off for any other (IOF-269) |
| 6 | The device has its own setting | That setting (IOF-9) |
| 6a | A group whose conditions use a [field that must be known](fields.md#a-field-that-must-be-known), which the device has no value for, sets the flag off, or to a percentage under 100% | Off (IOF-343) |
| 7 | Any group of the device, listed or defined by fields, sets it off | Off. Otherwise any group sets it on, or to a percentage that takes the device in: on. Otherwise any group sets a percentage: off (IOF-10, IOF-11, IOF-57) |
| 8 | The all-devices setting | That setting |
| 9 | Nothing | Off |

A setting is on, off or unset, or for all devices and a group a percentage, which is worked out for each device before these steps run: on or off for all devices, and for a group on, or not taken in, which step 7 counts as neither on nor off (IOF-57; see the [percentage rollout design](percentage.md#resolution)). A flag that comes out on is listed in the set with its firmware version limits, and the device enforces them, including after an offline firmware change (IOF-80). If the device's version is outside them, the flag stays off whatever its own setting says (IOF-78, IOF-79), and IoF shows that to operators (IOF-81). The result is the **desired content**: flags listed on, with limits and any retry, plus disabled names.

Step 1a comes before every step that can turn the flag on, so only removing the exclusion does (IOF-400). Its level is `standing`, and what keeps a device off, in every count and preview, gains `standing` with the group, first in the order of the steps.

Step 6a looks at the field and not at who the group holds: the device may be one the group turns the flag off for, so it is treated as one. Every count and [preview](#operator-api) of what devices get applies it.

The same function answers API reads. "Pending" (IOF-21) is the desired content compared with the set number the device last reported holding and its reported states. Deleting a flag removes its settings, limits and retries, disabled or not.

### Narrowing limits

A flag's limits are an allow-list: it may run on any firmware version and any hardware revision they name, and an empty list allows any. **Narrowing** one set of limits by another keeps only what both allow (IOF-369, IOF-370), and one server function does it for every change that narrows:

- Firmware: each part of one side is met with each part of the other. Two ranges keep their overlap, the higher lowest end and the lower highest end. A single version stays where the other side's part admits it as a device's check-in would, so a version in a form a range does not compare (IOF-99) stays only where both sides name it exactly. A part another part of the result already allows is dropped.
- Hardware: the revisions both name.
- A side with no limits of a kind takes the other's, so a flag with no limits narrowed by others gets the others.

A result with no firmware version or no hardware revision is refused, naming the flag and which is empty: a flag that can run nowhere is a mistake, not a choice. Creating a flag from a template with `limits` narrows the template's limits by them, and `POST /v1/flag-templates/{name}/preview` takes the same `limits` and narrows the same way. Either refuses an empty result with 409. Giving limits at creation needs only `flags.create`: a new flag is on for no device until a setting turns it on, and limits only restrict where it may run (IOF-368). The `create_flag` entry of the change log records the limits the flag got.

**Narrowing many flags.** `POST /v1/flag-limits/narrowing` takes `{"flags": selector, "limits": limits}` and narrows the limits of every flag the selector chooses by `limits`, in one transaction (IOF-371). The selector is `{"all": true}`, or any of `names` (a list, each of which must exist), `name` (a pattern in which `*` is any text and `?` any one character), `state`, `template` (the template a flag was made from), `owner` (`KIND:ID`) and `field` (`NAME=VALUE` of a flag field), which must all hold. One that chooses no flag is refused with 404, and limits with no firmware version and no hardware revision with 400, since they would narrow nothing. It only narrows, with the function above: no flag is let run where it could not before, and flags created later are not narrowed. When any chosen flag would be left nowhere to run, nothing is narrowed and it answers 409 naming each such flag and what it would lack, with their names in `flags`. So it does when an agent before protocol version [2, 1] could be sent a chosen flag's narrowed limits and not its current ones, which hold a range end of more than three numbers: such an agent gets no such flag and runs it off, so the narrowing would turn it on there, and the refusal says to change the flag's limits instead, which asks the decision hooks ([decision](server/decisions/2026-12-16-limits-older-agents-cannot-be-sent.md), IOF-98).

It needs `flags.limits`. An editor is refused the whole change with 403 when it chooses a flag it does not own, naming those flags in the error and in `flags` (IOF-173). It moves devices only toward off, so no decision hook is asked ([decision hooks design](decision-hooks.md#what-is-asked-about)). The change log has one `narrow_limits` entry: `flags` names each flag, as an import's entry does, so that the flag's history and its last change find it, `limits` what it narrowed by, and `changes` each flag with its limits `before` and `after`. Each flag's `flag.limits_set` event is sent as for a change to it alone (IOF-372). `POST /v1/flag-limits/narrowing/preview` takes the same body, refuses what the narrowing would, and answers each flag with its limits before and after and, for a caller with `devices.read`, its `effect` counted as `POST /v1/flags/{name}/preview` counts a change of limits, and the number of `devices` it reaches; it changes and logs nothing (IOF-320, IOF-372). `iof flag limit --narrow`, `iof-client`, the MCP server and the web UI's flag list, which narrows the flags chosen in it, call them (IOF-373).

### Standing exclusions

A project's **standing exclusions** are groups every flag of the project is off for, those made later included, at step 1a of [resolution](#resolving-a-devices-flags) (IOF-400, [decision](server/decisions/2026-12-18-standing-exclusions.md)). Each has a short note of why, and who added it and when. There is nothing to apply flag by flag: a rule of the project, not a setting of each flag.

| Route | Does |
|---|---|
| `GET /v1/standing-exclusions` | The exclusions, by group, each with its note, who added it and when. Every role reads them. A caller with `devices.read` also gets, of each, the `devices` its group holds, whether or not they have checked in, and `keeps_open`, how many of the project's open flags a device it holds declares, which can't be closed as kept while it stands; and `devices`, the devices they hold in all, each once. The [Standards page](ui.md#standards) shows them (IOF-404) |
| `PUT /v1/standing-exclusions/{group}` | Make the group one, with `{"why": "..."}`, which can't be blank; 201, or 200 with the new note for one that is already. It only turns devices off, so no decision hook is asked (IOF-224) |
| `DELETE /v1/standing-exclusions/{group}` | Remove one, once the [decision hooks](decision-hooks.md#what-is-asked-about) allow each flag it turns on for some device |
| `POST /v1/standing-exclusions/{group}/preview` | With `{"change": "add"}` or `{"change": "remove"}`, the devices the group holds and, of each flag it turns on or off for some device, the `effect` as `POST /v1/flags/{name}/preview` counts it, without making it. An addition also names, in `closed_as_kept`, the flags closed as kept it reaches, with a note that it keeps them off only while the devices' firmware still has the flag's check. It refuses what the change would, changes and logs nothing, and needs `devices.read` too |

The writes need `standing-exclusions.manage`, which only a project admin has ([roles design](roles.md#each-route)). They are logged as `add_standing_exclusion`, with the group, the note and the note it replaced, and `remove_standing_exclusion`, with the group and its note; neither is a webhook event.

While one holds a device whose last full report declares a flag, closing that flag as kept is refused with 409, naming the group and how many devices; closing as dropped is not ([lifecycle design](lifecycle.md#a-closed-flag)). Removing a group that is one is refused with 409 too, `groups.manage` notwithstanding.

A change that lets a device out of an exclusion's group also needs `standing-exclusions.manage`, beside what it needs anyway: `PUT` or `PATCH /v1/groups/{group}/devices` that drops a listed device, `PUT /v1/groups/{group}/match` that the device no longer meets, `PUT /v1/devices/{id}/fields` whose values no longer meet it, and an import of any of these. The change is written in a transaction, who the exclusions hold is compared before and after, and for each flag it turns on for some device it lets out it is put to the [decision hooks](decision-hooks.md#what-is-asked-about) as a `standing_exclusion.left` question, with the `groups` it lets devices out of, the `change` by its change-log action and `turns_on`; once they allow it, it is written again in a new transaction. An import asks them about the settings that turn a flag on for the devices it lets out, as it asks about any change of who its groups hold. Adding devices to the group, or values that bring a device into it, needs only `groups.manage`. A value a device reports or the connector or a plugin sets is a fact and moves the device in or out at its check-in, refused by nothing. An import that closes a flag as kept is checked again once its changes are written, so an exclusion it makes or fills is held against it too. `GET /v1/flags/{name}/status` lists, as `standing`, the devices that declare the flag which each exclusion keeps off, and `GET /v1/devices/{id}` names the first exclusion that holds the device as `standing_exclusion`. An export carries the exclusions and an import adds them ([import design](import.md)).

### Setting many flags

`POST /v1/flag-settings` takes `{"flags": selector, "value": value}`, with `group` or `device` to set it there instead of for all devices, and sets `value` on every flag the selector chooses in one transaction (IOF-389). The selector and its refusals are narrowing's, above. `value` is what `PUT /v1/flags/{name}/settings/...` takes, and a percentage is refused for a device. A chosen flag that is closed takes no setting, so when any is chosen nothing is set and it answers 409 naming each in `flags`; `"state": "active"` leaves them out. With `"skip_set": true`, a chosen flag that has its own setting for the target, whatever its value, keeps it and is answered in `skipped` with that setting; with `unset` it would change nothing, so it is refused with 400. The answer has each flag set with its setting for the target `before` and `after`, `unset` where there is none, and `skipped`. Flags created later are not set.

It needs, of every chosen flag, what setting that flag alone at the target needs: `flags.set` for a group or device, or `flags.set-all` for all devices. An editor is refused the whole change with 403 when it chooses a flag it does not own, naming those flags in `flags`, as narrowing is (IOF-173). Each flag's change is put to the decision hooks as setting it alone would be ([what is asked](decision-hooks.md#what-is-asked-about)), all in one round as an import's changes are: a change that turns no device on, such as `off`, asks none (IOF-224), and one denial refuses the whole change, with a `deny_change` entry for each flag denied. Once they have decided, the flags are chosen and read again, and a change that would now set other flags, or start from other settings, is refused with 409 (IOF-390).

The change log has one `set_settings` entry: `flags` names each flag set, as an import's entry does, so that the flag's history and its last change find it, `scope`, `group` or `device` and `value` what was set, `changes` each flag with its setting `before` and `after`, and `skipped` each flag left with its setting. A change that sets no flag, all skipped, logs nothing. Each flag's `flag.setting_set` event is sent as for a change to it alone. `POST /v1/flag-settings/preview` takes the same body, refuses what the change would but for a hook's denial, and answers the same lists with, for a caller with `devices.read`, each flag's `effect` counted as `POST /v1/flags/{name}/preview` counts the same setting, and the number of `devices` it reaches; it changes and logs nothing and asks no hook (IOF-320, IOF-390). `iof flag set`, given several names, none or a selector, `iof-client` and the MCP server call them (IOF-391).

### What happens at a check-in

[A check-in that changes nothing](#a-check-in-that-changes-nothing), as nearly all are, is answered by one read. Any other goes through these steps:

1. The connector's key is checked (IOF-40), and its project is the device's. What the check-in needs of the project comes from [what the copy remembers](#what-a-copy-remembers), once one read has said it still stands. A device ID not yet known in the project is created (IOF-12). A known device's [last check-in time](#last-check-in-times) is held and written a few seconds later.
2. A report in the body is applied (below). Then the values of fields the connector sets, when the body has `fields`, replace those the connector set for the device before, whether or not the report was applied as new (IOF-348, [fields design](fields.md#fields-the-connector-sets)). When the project has fields a plugin sets and a [field source](lookup.md#from-a-plugin) that is on, which the same transaction reads, so a check-in with none takes nothing more, that transaction commits, the database is let go, and the check-in waits up to the grant's `timeout_ms` for the plugin's answer, which a second transaction stores before the rest of this step; no answer in time, or none at all, keeps the device's values (IOF-339, IOF-342). Each value of a field that makes groups and that has no group makes one, in the same transaction (IOF-364, [groups a field makes](fields.md#groups-a-field-makes)).
3. IoF resolves the device and compares the desired content with the content of the last set it built for the device. The content hash covers the set's payload numbered 0, full-report request included, so IoF compares it with the desired content both with and without the request.
4. IoF builds a new set if the content differs, or if a full report is requested (IOF-126) and the stored set cannot deliver it: it does not ask for one, or the device already reported holding it. A refused set that asks for one is not rebuilt with the same content, which the device would refuse again; the request goes with the next set the content needs. With no request standing, a stored set that asks for one is not rebuilt. IoF also builds a new set when the device reported its key IDs and they leave out the key the stored set is signed with (IOF-135), unless that set was refused for its content, which it would be again whatever the key. A refusal on signature does not count as refused here: it names set 0, which anyone who can write to the device link can cause. IoF numbers the set, then asks the signer without holding the database, then stores the new set unless the device's stored set has a higher number, and returns it. Sets are numbered one at a time, so the higher number is the later decision. If another check-in decided later and stored its set first, that set is returned.
5. If it hasn't changed, IoF returns the stored set unless the device reported holding it, refused it for a reason other than its signature, or reported key IDs that leave out the key it is signed with. When the signer holds none of the device's keys, the device gets no set, not even one that disables a flag, until the signer holds one of them.

Sets are built only when a device checks in, never in bulk. Disabling a flag therefore costs one signature per device that checks in, spread over time, and no signature for a device that never does.

**Choosing the key** follows the [protocol design](protocol.md) and IOF-135: the newest key ID that the signer offers and the device has reported holding.

**Applying a report:** a report that repeats the last one recorded is ignored, as is a changes-only report older than it, by its sequence number and then its take number. The server keeps that take number and a digest of the report with the device's record. A sequence gap, or a check-in from a device with no record, makes IoF ask for a full report. A full report replaces the device's record, unless it is older than the last one recorded and holds no newer set. An older report can still add key IDs and record a refusal, so that a reset device is sent a set it accepts; webhooks are told only of what the record took. The [protocol design](protocol.md#over-a-poor-link) gives the rules for late and repeated reports (IOF-280, IOF-281). Reported states update the device's flag rows. A reverted state creates a revert record, which resolution step 5 reads. A retry ends when the device reports that flag in any state other than reverted for that revert number.

#### A check-in that changes nothing

A known device whose report repeats its last one, or that sends none, and whose set is still current costs the database one statement, in no transaction and under no turn (`server/iof-server/src/sets/unchanged.rs`). The statement reads the version of the project's settings and everything of the device's own that decides its set, and so all of it at one moment. When the copy [remembers](#what-a-copy-remembers) the settings of that version, it works out the set the device needs with the same code as the steps above and compares it with the stored one. If that is still current, the answer is the stored set or none, as step 5 says, and the device's [last check-in time](#last-check-in-times) is held.

Any other check-in, and any the copy is in doubt about, goes through the steps from the first, as if nothing had been read. These are:

- one with something to apply: a device not known, a report other than the last, no report from a device that never sent one, values from the connector that differ from those held, or a value whose group is not there under the name it would be made with;
- one whose set is not current: other content, a key the device does not hold, or no set yet;
- one with something pending for the device: a full report asked for, a set it refused, a retry;
- one of a project with fields a plugin sets, as its field source may have to be asked;
- one whose settings the copy does not remember, as after it starts or after a change, or whose key is not among those it remembers;
- one whose time the copy has no room to hold.

**Why no turn is needed.** It writes nothing, so there is nothing for a turn to keep right, and what it read held at one moment. A disable, a revoked key or a removed device whose change committed before that moment is seen. One that commits later, or another check-in of the device, comes after it, as it does after a check-in that took its turn first. So a check-in that changes nothing waits for no change under way, such as a long import. The time it holds is only ever written over an earlier one of a device that is there.

**Its wait for the database** draws on the same budget as any other's, and it queues for a connection as any request that has just arrived. No `statement_timeout` bounds a statement outside a transaction without a statement to set it, so the copy stops waiting once the budget is spent, answers 503 and lends the connection again when the statement has ended. One that goes on to the steps above is by then under way, with what is left of its budget. A connection found broken is put aside and the read made on another.

SQLite does the same, on its one connection.

### Webhooks

An operator change to a flag and a report that confirms, reverts or refuses something queue an event in the same transaction, and a task of the server sends the queue. No route and no check-in waits for a receiver. The events, the deliveries, the routes under `/v1/webhooks` and the tables are the [webhooks design](webhooks.md).

### Decision hooks

A change that can turn a flag on is first put to the project's decision hooks, which can refuse it. A change that only moves devices toward off never is. The database is let go while they decide, so no check-in waits. What is asked, the routes under `/v1/decision-hooks` and the table are the [decision hooks design](decision-hooks.md).

### Plugins

The server runs installed plugins in a WebAssembly sandbox (IOF-196). A plugin's calls are served by the operator API's own routes under its grant, so they are checked, logged and put to decision hooks as anyone's are. A plugin runs off the threads that serve requests and holds no database connection while its code runs, so a failing one does not stop check-ins. The [plugins design](plugins.md) has the interface, the grant, the limits (which a plugin declares and an install may cap), the routes under `/v1/plugins` and the tables.

### Operator API

Version 1, JSON over HTTPS, described by a published OpenAPI document. Every request but those of IoF's [guides](#guides) and its release notes needs an operator key, and acts in the project its `IoF-Project` header names, or the key's own. The routes for projects and system admins are in the [projects design](projects.md).

| Route | Does | Requirement |
|---|---|---|
| `POST /v1/flags`, `DELETE /v1/flags/{name}` | Create a flag, or [delete one made by mistake](lifecycle.md#deleting-for-mistakes-only). A name the project uses or has kept taken is refused. With `template`, the flag starts with what a [flag template](templates.md) gives. With `limits`, in the shape `PUT /v1/flags/{name}/limits` takes, the flag has them from the transaction that creates it, narrowing a template's, with only `flags.create`. With `fields`, it has those [field values](fields.md#operator-api) from the same transaction. With any of the three, the answer is the flag as `GET /v1/flags/{name}` has it | IOF-1, IOF-94, IOF-188, IOF-354, IOF-368, IOF-369 |
| `POST /v1/flag-batches` | Create many flags in one transaction, each as `POST /v1/flags` creates one, with its own name and description and the same `template` and `limits`: a refusal of any, such as a name already used, creates none. A template that turns the flags on is put to the decision hooks once, for every flag. It needs only `flags.create`, answers each flag as `GET /v1/flags/{name}` has it, and logs a `create_flag` entry for each. `iof flag sync` creates a firmware's new flags with it ([lifecycle design](lifecycle.md#creating-a-firmwares-flags-from-its-ci)) | IOF-374, IOF-375 |
| `GET`, `POST /v1/flag-templates`, `GET`, `PUT`, `DELETE /v1/flag-templates/{name}` | List, make, read, replace and delete [flag templates](templates.md) | IOF-353 |
| `POST /v1/flag-templates/{name}/preview` | How many devices a flag of the name given, created from the template, would turn on at their next check-in, counted as `POST /v1/flags/{name}/preview` counts, without creating it: nothing is changed or logged and no decision hook is asked. It refuses what the creation would before the hooks are asked ([templates design](templates.md#what-a-new-flag-would-turn-on)) | IOF-357, IOF-362 |
| `GET`, `PUT /v1/flag-template-requirement` | Whether every new flag must be created from a template, and set it | IOF-360 |
| `PUT /v1/flags/{name}/state` | Close a flag as kept or dropped, or reopen it ([lifecycle design](lifecycle.md)) | IOF-264, IOF-266 |
| `GET /v1/flags/{name}` | One flag, as `GET /v1/flags` has it, with how many devices a percentage takes in and, for a caller with `devices.read`, how many devices each group with a setting of it holds (`group_sizes`), counted without reading their IDs | IOF-319 |
| `GET /v1/flags/{name}/status` | Count the flag's [state across its devices](#a-flags-state-across-devices) | IOF-319 |
| `GET /v1/flags/{name}/reverts` | Count the devices that report the flag reverted by [what they have in common](#a-flags-reverts) | IOF-117, IOF-319 |
| `GET /v1/stale-flags` | Report every flag against what the caller counts as stale ([lifecycle design](lifecycle.md#stale-report)) | IOF-267 |
| `PUT /v1/flags/{name}/limits` | Set firmware version and hardware limits | IOF-76, IOF-77 |
| `POST /v1/flag-limits/narrowing`, `POST /v1/flag-limits/narrowing/preview` | [Narrow the limits of many flags](#narrowing-limits) in one change, or say what it would do to each flag and its devices | IOF-320, IOF-370 to IOF-373 |
| `POST /v1/flag-settings`, `POST /v1/flag-settings/preview` | [Give many flags one setting](#setting-many-flags) in one change, or say what it would do to each flag and its devices | IOF-320, IOF-389 to IOF-391 |
| `PUT /v1/flags/{name}/settings/all` | `on`, `off`, `unset` or a percentage such as `25%` | IOF-5, IOF-57 |
| `PUT /v1/flags/{name}/settings/groups/{group}` | Same, for a group | IOF-7, IOF-57 |
| `PUT /v1/flags/{name}/settings/devices/{device}` | `on`, `off` or `unset`, for one device | IOF-8 |
| `PUT /v1/flags/{name}/disable`, `DELETE` the same | Disable, enable | IOF-34, IOF-70 |
| `PUT /v1/flags/{name}/freeze`, `DELETE` the same | [Freeze](freezing.md), unfreeze | IOF-269, IOF-271 |
| `POST /v1/flags/{name}/retries` | Retry on one device, or on all that reverted it | IOF-116, IOF-117 |
| `POST /v1/flags/{name}/preview` | How many devices a change to the flag turns it on and off for at their next check-in, counted as an import's changes are, and for a percentage how many devices it picks of those it decides for, without making it: nothing is changed or logged and no decision hook is asked. It refuses what the change would, but for a hook's denial. `iof` asks it with `--dry-run` | IOF-320 |
| `POST /v1/groups`, `PUT /v1/groups/{group}/devices` | Create a group, set its devices | IOF-6 |
| `PATCH /v1/groups/{group}/devices` | Add devices to a group and remove others; only those that join or leave are logged | IOF-6 |
| `GET /v1/groups/{group}/devices` | A group's devices a page at a time, each with what it reported, or none for one that has not checked in | IOF-6, IOF-318 |
| `GET /v1/devices`, `GET /v1/devices/{id}` | Versions, key IDs, each flag's state, pending changes, reasons, declared flags IoF has no flag for, and as `missing_fields` the fields that must be known which the device has no value for | IOF-20 to IOF-22, IOF-74, IOF-75, IOF-81, IOF-88, IOF-112 |
| `DELETE /v1/devices/{id}` | Remove a device | IOF-95 |
| `POST /v1/devices/{id}/report-requests` | Ask for a full report | IOF-126 |
| `POST /v1/keys`, `DELETE /v1/keys/{id}` | Create or revoke an operator or connector key | IOF-41, IOF-73, IOF-120 |
| `GET /v1/change-log` | Read the log | IOF-42 |
| `GET /v1/flags` | Every flag with its description, lifecycle state and since when, whether it is disabled, whether it is frozen, limits and settings at each level, and its last entry in the change log, refused changes aside, for a caller who may read that. With `counts=true`, also its [state across devices](#a-flags-state-across-devices), and for a percentage how many devices are in. | IOF-1, IOF-59 |
| `GET /v1/groups` | Every group and its devices | IOF-6, IOF-59 |
| `DELETE /v1/groups/{group}` | Remove a group nothing names | IOF-367 |
| `GET /v1/people`, `PUT /v1/people/{id}/access` | List the people who have signed in; set a person's role in IoF. Needs `people.manage` | IOF-233, IOF-164 |
| `GET`, `POST /v1/fields`, `DELETE /v1/fields/{on}/{name}` | List, define and remove custom fields | IOF-225, IOF-237 |
| `PATCH /v1/fields/{on}/{name}` | [Edit](fields.md#edit-a-field) any part of a field's definition, its [choices](fields.md#choices) and the [groups it makes](fields.md#groups-a-field-makes) among them | IOF-407, IOF-363, IOF-365, IOF-401, IOF-402 |
| `POST /v1/fields/{on}/{name}/preview` | How many devices, and which flags, such an edit would change | IOF-407 |
| `PUT /v1/devices/{id}/fields`, `PUT /v1/flags/{name}/fields` | Replace a device's or a flag's values | IOF-225, IOF-238 |
| `PUT /v1/groups/{group}/match` | Define a group by fields | IOF-226 |
| `POST /v1/import`, `POST /v1/import/preview` | Make the project match a [file](import.md), whole or not at all, or say what that would change | IOF-276, IOF-277 |
| `POST /v1/import/preview/counts` | [How many devices](import.md#the-counts) the import of a file would turn each flag on and off for | IOF-320 |
| `GET /v1/export` | The project's current state as such a file | IOF-278 |

The web UI ([web UI design](ui.md)) calls these same routes in the server's own process, as the person signed in, so it can do nothing the API can't. The role each route needs is in the [roles design](roles.md#each-route).

`iof` has one command for each route, for example `iof flag set`, `iof flag disable`, `iof device show`, so the two can't drift (IOF-43, IOF-44).

**Keys:** a key is a random token with a prefix for its kind, shown once. IoF stores only a fingerprint (SHA-256) and the key's name. The first operator key comes from a command run on the server, `iof-server init`, and is a system admin key. A connector key is refused on every route except the check-in call (IOF-120).

**Disabling and enabling a flag:** disabling is an override and doesn't touch the flag's settings. Enabling it removes the override and, by default, also deletes the flag's all-devices, group and device settings, keeping its limits (IOF-71), so an active flag stays off until an operator chooses who gets it. That keeps enabling a flag apart from turning it on. It ends a [freeze](freezing.md#with-the-other-changes) too. With `restore_on_enable = true`, the settings and the freeze stay (IOF-72). A [closed flag](lifecycle.md#a-closed-flag) keeps its settings either way.

### Lists

The lists of flags, devices, groups, people, keys and the project's change log take these query parameters (IOF-318). Without `limit` a list is answered whole, narrowed and ordered by the others.

| Parameter | Does |
|---|---|
| `limit` | A page of at most this many, above 0 and with no largest. The answer adds `total`, the items on every page, and `next_cursor` when another page follows |
| `cursor` | The page after the one that gave this `next_cursor`, for the same `sort`. It needs a `limit` |
| `q` | Items that hold this text in a searched column. ASCII letters match in either case |
| `sort` | A column of the list, with a leading `-` for the other way round. The ID orders items the column leaves level |

An empty parameter asks nothing. An unknown one, a cursor of another sort, or one given twice is refused, but for the filters that say they take several.

| List | `q` searches | `sort`, the default first | Filters |
|---|---|---|---|
| Flags | name, description | `name`, `created_at`, `state` | `state`; `disabled` and `frozen` (`true` or `false`); `owner` (`KIND:ID`, as the flag lists its owners). `counts` (`true` or `false`) narrows nothing: it asks for the counts of the flags on the page |
| Devices | ID, firmware version, hardware revision, field values | `id`, `first_check_in`, `last_check_in` | `health` (`reverted`, `refused` or `ok`, neither); `firmware` and `hardware`, each of which takes several and leaves the devices with any of them; `where`, a [condition](#conditions-on-the-list-of-devices), which takes several and leaves the devices that meet them all; `checked_in_before` and `checked_in_after`, a time in Unix milliseconds that the last check-in is before, or at or after (IOF-418); `group`; `keeps`, a flag whose [freeze](freezing.md) keeps the device; `flag`, a flag the device's last report has, in the state `state` names (`off`, `on_trial`, `confirmed` or `reverted`), which needs `flag` |
| Groups | name | `name`, `created_at` | |
| People | name, subject | `id`, `name`, `first_sign_in`, `last_sign_in` | |
| Keys | name | `id`, `name`, `created_at` | `revoked` (`true` or `false`) |
| Change log | who, action, detail | `id` (oldest first), `at` | `flag`; `by`; `action` |

The API takes the time of a last check-in and not how long ago it was, so that each page of a list can ask by the same time. `iof device list --silent-for 7d` and `--seen-within 1h`, and the web UI, count the time from the clock of the machine they run on. A last check-in may be stored [a few seconds late](#last-check-in-times), and a device that has never checked in is on no such list.

#### Conditions on the list of devices

`where` takes a condition as [a group defined by fields](fields.md#groups-defined-by-fields) does, on one line, such as `site!=oslo` or `firmware.version<2.1`, and leaves the devices that such a group would hold (IOF-419), so a device with no value for the field meets none. The same tests hold the two to each other. A condition on a field that is not defined, or a comparison of one not marked as a version, is refused as it is for a group, with 400.

- **All must hold.** A list by any one of several conditions on different fields is a group with `any`, which `group` filters by. A second way to write "any" would need brackets, or a rule for how the two mix.
- **It is one grammar.** `where=site=oslo` took the place of a filter `field=site=oslo` that could only ask for equality.
- **The query is its own**, and does not read the view `group_members`, whose conditions are rows. A version is compared once for each different version the devices have and not once for each device, since a comparison costs far more than reading a row.

### A flag's state across devices

`GET /v1/flags/{name}/status` needs `devices.read` and counts the devices of the project that the caller reaches, on each read ([decision](server/decisions/2026-12-12-count-flag-status-on-read.md)), [beside check-ins](#reads-beside-check-ins).

| Count | Devices |
|---|---|
| `on_for` | The flag [resolves](#resolving-a-devices-flags) to on. A device outside the firmware limits runs it off, so it is not counted |
| `on_trial`, `confirmed` | Their last report has the flag in that state, whether or not it is still on for them |
| `reverted` | Their last report has it reverted: `devices` in all, and `reset`, `failure` and `lost_contact` by the reason reported |
| `not_yet_reported` | It is on for them, and their last report has it neither on trial, confirmed nor reverted |
| `turning_off` | It is off for them, and their last report has it on trial or confirmed, so they run it until they check in. They are in those counts too |
| `standing` | Of those that declare it, the devices each [standing exclusion](#standing-exclusions) keeps it off for, by group, as `{"by": "standing", "group", "devices"}`; a device several hold counts under each. Left out when there are none |

`GET /v1/flags?counts=true` has the same counts for every flag of the page, as `counts`, and none for a caller without `devices.read`. The whole page is counted in one pass over the project's devices, a slice of them at a time, so a device is counted once and whole, and a change made during the count may be in it for some devices only. Callers who reach the same devices share a count: it is kept in memory for four times as long as it took, and is not used once the change log has a new entry. So a change is in every count asked for after it, and a device's report soon after ([decision and measurement](server/decisions/2026-12-14-counts-in-the-flag-list.md)).

### A flag's reverts

`GET /v1/flags/{name}/reverts` needs `devices.read` and counts the devices of the project that the caller reaches whose last report has the flag reverted: `devices` in all, `reasons` (`reset`, `failure`, `lost_contact` and `not_given`, which add up to `devices`), and `firmware` and `hardware`, each value with its number of devices, the most first. A device that never reported a version is counted under `null`. It reads only those devices, by an index of each device's reported flags by flag and state, so it stays cheap on a large fleet and a page may read it again on its timer. `GET /v1/devices?flag=NAME&state=reverted` lists the same devices a page at a time ([decision](ui/decisions/2026-12-14-a-flags-reverts-at-any-scale.md)).

### Guides

IoF's guides, `docs/*.md` but those for working on IoF, are built into the server and `iof` by the `iof-guides` crate, so each reads the guides of its own version (IOF-396 to IOF-399, [decision](../requirements/iof/decisions/2026-12-17-guides-on-every-surface.md)). Its folder `docs` is a link to the repository's, so the guides are not copied, and the published crate holds them as files. Its list names each guide that ships, and its `LEFT_OUT` the files of `docs` that do not, `agents/`, `assets/`, `hardware-tests.md` and `release.md`, since only guides for people who use IoF ship; a test fails on a file on neither.

Each guide names its group in a line under its title, such as `<!-- group: Migrate -->`, which no surface shows; only a line there counts, so one in a code block further down is the guide's text. The crate's `Group` names the groups, their order and each one's line on what its guides are for, and its list of guides sets their order: group by group, and within a group by each guide's place in the list. A group's start guide, the one to read first, is its first; Migrate has none, since each of its guides is for one tool. A group that is a place for a newcomer to start has a goal too, a line on who or what it is for, and one that is not has none. Which guides there are, and which group each is in, is the guides' own and no design's. A test fails on a guide with no group line, a group the crate does not name, or two group lines, and on a guide out of its group's place in the list.

No surface shows a guide's HTML comments, such as the lines the test of its commands reads; a comment in code is code. A plugin's guide is shown without them too.

A guide's link to another guide that ships becomes `<name>.md` and its fragment, and any other link into the repository its file on GitHub at the version's tag. Each surface then makes a link to a guide its own: `/docs/<name>` in the web UI, `iof docs <name>` at a terminal, and `iof://guides/<name>` over MCP.

| Route | What it does | Key |
|---|---|---|
| `GET /v1/guides` | Each guide's name, title, line on what it is about, `group` and plugin, IoF's group by group and then, with a key, those of the plugins granted the key's project, on or off there, or for a system admin of every installed plugin. With `q`, at most 32 words and 1024 bytes, only those that hold every word, in any case, each with its `matches`: each line with a word and the line before and after. `groups` lists the groups in order, each with its `name`, a `summary` of what its guides are for, its `goal`, null for a group that is not a place to start, and its `start`, the name of its start guide or null for Migrate, so every surface shows the same and none guesses; a plugin's guide has no `group` | None needed; one given must be valid |
| `GET /v1/guides/{name}` | One of IoF's: as listed, with its `markdown` and its `content` | None needed |
| `GET /v1/plugin-guides/{plugin}` | The guide of a plugin as the list finds it | Needed |
| `GET /v1/release-notes` | IoF's releases up to the server's version, newest first, from the repository's `CHANGELOG.md`, which `iof-guides` builds in beside the guides: the `version` that runs, and each release's `version`, `date`, whether it is `breaking`, and `changes`, the link to its changes on GitHub | None needed |
| `GET /v1/release-notes/{version}` | One release: as listed, with its `markdown` and `content`, each entry without its commit, the issue it closed and its requirement IDs | None needed |

`content` is the Markdown as a tree of a fixed set of elements, `{"tag", "children"}` with a heading's `id`, a link's `href`, a numbered list's `start` and, on a fenced code block's `code`, the `lang` its fence names, its info string's first word, and text, so that a page builds its own elements and never renders the guide's text as HTML. HTML in the Markdown is text, a picture is a link to it, and a heading's ID is GitHub's, so a link to a part of a guide finds it. A link is read as a browser reads it, with the controls and spaces at its ends and every tab and line break taken out, and is kept only when it is `http:`, `https:`, `mailto:`, a fragment, or a path with no `:` before its first `/`, `?` or `#` and no host; any other is its text. A plugin's guide is stored with no control character but the line break and the tab, and `iof docs` prints none either, so a guide sends no escape to a terminal.

`iof docs` lists IoF's guides under a heading for each group, in order, then the plugins'. It reads IoF's guides from its own copy, with no server and no key, and the plugins' guides through the routes above when `IOF_SERVER` and `IOF_KEY` are set; it says on stderr why they are missing when it can't read them.

### MCP server

`POST /mcp` serves the routes above to AI agents as MCP tools. A tool call is a request to one of them in the server's own process, with the caller's key, so it can do nothing the API can't. See the [MCP server design](mcp.md).

### Signer

```
GET  {signer}/keys           -> {"keys": [{"id": 1}, {"id": 2}]}
POST {signer}/sign           {"key_id": 2, "bytes": "<base64>"} -> {"signature": "<base64, 64 bytes>"}
```

The signer returns the raw 64-byte ECDSA P-256 signature over the bytes (IOF-36). The built-in **file signer** reads a P-256 private key from a PEM file and a key ID from configuration. IoF refuses to start if the file is readable by anyone but its owner. The **service signer** calls the URL above with a bearer credential read from a file named in configuration (IOF-134). IoF refuses to start if that file is readable by anyone but its owner, so the credential never sits in the configuration file. Each call is bounded by a timeout the operator sets, with no default, and a call that times out is retried like a dropped connection. Both are chosen in the configuration file. Each project signs with its own signer, and no two with the same key (IOF-190).

### Configuration

| Key | Meaning |
|---|---|
| `listen` | Address and port |
| `metrics_listen` | Optional. Address and port of the copy's [metrics](#metrics), over plain HTTP with no key. Without it they are not served |
| `tls_cert`, `tls_key` | Serve HTTPS with the operator's PEM certificate chain and private key |
| `insecure_http` | `true` serves plain HTTP. Without `tls_cert` and `tls_key`, it must be set; with them, it must not |
| `database` | Path of the SQLite file |
| `signer` | `file` with path and key ID, or `service` with URL, `credential_file` (readable only by its owner) and `timeout_ms` (above 0, no default) |
| `projects` | Optional. `[projects.<name>.signer]`, the signer of each project but `default`, shaped as `signer`. A project with none builds no sets |
| `webhooks` | Optional. `timeout_seconds`, `attempts`, `first_retry_seconds` and `keep_seconds` (each above 0, no default) and `allow_http` (default `false`). Without it, webhooks are off. See "Turning it on" in the [webhooks design](webhooks.md) |
| `decision_hooks` | Optional. `allow_http` (default `false`): whether a decision hook may be `http`. See the [decision hooks design](decision-hooks.md) |
| `plugins` | Optional. `[[plugins]]` entries, each with `name` and `file`, and optionally `memory_bytes` and `call_timeout_ms` (above 0, in place of what the plugin declares) and `enabled`. See "Installing" in the [plugins design](plugins.md) |
| `plugin_maximum` | Optional. The most `memory_bytes` and `call_timeout_ms` (each optional, above 0) any plugin may be held to. IoF sets none. See "Limits and failure" in the [plugins design](plugins.md) |
| `restore_on_enable` | Default `false` |
| `change_log_retention_days` | Optional. Without it, the log is kept forever |
| `max_body_bytes` | Request size limit. No default; the server won't start without it |
| `request_timeout_seconds` | How long a request may take: reading its headers, the TLS handshake, and the answer. No default, 0 refused; the server won't start without it |
| `stop_timeout_seconds` | Optional, above 0. How long a copy told to stop waits for the requests under way. `request_timeout_seconds` when left out, which none of them outlasts. See [Stopping](#stopping) |
| `postgres` | In place of `database`: `url_file`, `connections`, and `stop_notice_seconds`, how long a copy told to stop still takes requests after it says it can't serve (0 allowed). No default for any; the server won't start without them. See [Stopping](#stopping) for the last |
| `rate_limit_requests`, `rate_limit_window_seconds` | Each peer may make this many requests in each window. No default, 0 refused; the server won't start without them |
| `oidc` | Optional. Sign-in to the web UI: `issuer` (https, or http on a loopback address on a server with `insecure_http`), `client_id`, `client_secret_file` (readable only by its owner), `redirect_url` (https, or http on a server with `insecure_http`), `session_seconds` (above 0, no default), `groups_claim`, and `[[oidc.map]]` entries. Without it, sign-in is off and only keys work. Each entry may name a `project`, `default` when left out. See "Sign-in" in the [web UI design](ui.md) |
| `not_for_production` | Default `false`. `true` marks an install that is only for trying IoF, as the demo image's is: the server says so in its log at start, and the web UI in a banner on every page ([decision](server/decisions/2026-12-21-demo-scenarios.md)) |
| `ui` | Optional. `refresh_seconds` (above 0, default 10): how often a visible page of the web UI reads what it shows again. See "Keeping pages current" in the [web UI design](ui.md) |

### A new install

`iof-server configure <config>` writes a new install's configuration file and a new P-256 signing key for the file signer, and nothing else (IOF-39, IOF-56). Every value is a flag and there are no prompts: `listen`, the database (`database` or `[postgres]`'s `url_file`), `tls_cert` and `tls_key` or `insecure_http`, `max_body_bytes`, `request_timeout_seconds`, the rate limit and `[signer]`'s `key_id`. None has a default, since each depends on the fleet; a missing one stops the command, which names the flag and writes nothing. The key file is created readable only by its owner, beside the configuration unless `--signing-key` names another path, and every path the file names is written absolute. The command prints the key's public half on stdout as C source, the 65 bytes of the uncompressed point and the `key_id` in a `struct iof_key`, and says on stderr to keep an offline copy of the private key.

It overwrites nothing. Run again with the same values, it finds the configuration as it would write it and the key beside it, changes nothing, says so, and prints the public half again. Any other file at either path stops it with nothing written. The server never makes a key as it starts: a key made without the operator knowing could be lost with a volume, and then no device accepts a new set until it runs firmware that trusts another key. `iof-server init` then reads the configuration and creates the database and the first operator key. A signing service, `[oidc]` and the other optional keys are added to the file by hand.

### The edge

Every request but the [health check's](#health) passes these before any route, outermost first (IOF-56):

1. **Log:** one line on stderr with the peer address, method, path and status. The query string is left out.
2. **Rate limit:** each peer, an IPv4 address or an IPv6 /64, may make `rate_limit_requests` requests in each fixed window of `rate_limit_window_seconds`. The rest get 429. Peers are counted apart, so one peer over its limit does not refuse an operator disabling a flag or a connector's check-in from another address. A peer is forgotten once its window has ended.
3. **Timeout:** a request whose answer takes longer than `request_timeout_seconds` gets 408. The same value bounds reading a request's headers and the TLS handshake; past it the connection is closed.
4. **Body limit:** a body over `max_body_bytes` gets 413.

Each connection is an open file, and systemd and Docker start a program with a soft limit of 1,024 of them under a far higher hard one. Past the limit nothing is accepted, so no order of requests helps an operator whose disable cannot connect (IOF-409). So `serve` raises its soft limit to the hard one before it starts. Raising it is safe, as nothing in the server uses `select`, which the low limit protects. A server that reaches the hard limit says so in its log, at most once a minute, and accepts again as connections close.

Up to 1,024 new connections wait to be accepted, fewer where `net.core.somaxconn` is lower. The standard library's 128 is few for connectors that all reconnect at once, as after a load balancer restarts: Linux ignores the connections past it, and each client tries again a second later or more. There is no setting for it, as one that waits costs a little of the kernel's memory and no open file.

### Metrics

With `metrics_listen` set, a copy answers `GET /metrics` there in Prometheus's text format (IOF-411). The [install guide](../docs/install.md#metrics) lists the metrics and which to alert on.

- **An address of its own.** The counts describe the install, so they are not beside the APIs, whose address devices' connectors reach. The address is off until the operator sets it, serves nothing else, and has no key and no TLS: a monitoring system has no key of IoF's, and checking one would need the database the metrics have to be read without. Who reaches the address is the operator's network to say.
- **No label without a bound.** Labels are the kind of request (`check_in` or `other`), the HTTP status, the connection pool and the queue. None names a device, flag, project, key, peer or path.
- **Counted at the edge, outside its other layers**, so the edge's own 429 and 408 count. A request whose client left before the answer is not counted. An MCP tool call the database could not serve in time is refused as the tool's error in a 200, so it counts as one.
- **Histograms** double their bounds from a millisecond up to `request_timeout_seconds`, which the operator sets, so there is no fixed longest time. A wait for the database is timed whether it ended in a connection or ran out. For a transaction it includes the wait for its turn. Timed work's waits count too.
- **Nothing read from the database for the page.** The two queues are counted every 10 seconds on the connections that serve plugins' short reads, which no check-in or operator's change waits for, and the page shows the last count. A count that fails or takes that long takes the value off the page, so an old one never looks current. Every copy counts the same install, so they show the same queues.
- **At the limit on open files.** The endpoint holds one file open only to give it up: it closes that file to accept a reader's connection, and takes it again as that connection closes. Each connection answers one request, so none stays open.

The `prometheus` crate keeps the counts and writes the format.

### Health

Two routes tell a load balancer about a copy (IOF-414). Each answers 200 for yes and 503 for no, with an empty body and no key:

| Route | Yes while |
|---|---|
| `GET /health/live` | The process answers at all |
| `GET /health/ready` | It can serve: it has its database and, on PostgreSQL, its place in the install, and has not been [told to stop](#stopping) |

**What decides "can serve"** is what the copy learns beside the requests, so an answer reads one value in memory and asks the database nothing. On PostgreSQL it is the connection that holds the copy's place, on which it asks the database something every second anyway: when that fails or gets no answer, the copy has lost its place, and it can serve again once it has taken it back. On SQLite the copy looks every second that the file is where the configuration says, and reads it on a connection of its own, so a disk that is gone shows even while the open connections can still read what they hold. It opens nothing to do so, as a copy that holds all the files it may is only busy.

**A copy that is only busy can serve** (IOF-415). Neither connection is one that requests wait for, the one kept for operators' changes included, and neither read takes a turn. Being slow, refusing with 503 for want of the database and holding a full queue all leave the answer at yes. A load balancer that took such a copy out would give its check-ins to the others, which would follow it out one after another. The signer is left out for the same reason: every copy asks the same one, and sets already built are served without it.

**Neither route passes [the edge](#the-edge).** A load balancer that ends connections asks from the address all its clients' requests come from, so their rate limit would refuse it. There is no log line for each question, only one when the answer changes.

An unknown path under `/health` is not found, not a page of the web application.

### Stopping

SIGTERM, which a supervisor sends, and SIGINT, which Ctrl-C sends, tell a copy to stop (IOF-416, IOF-417). It then does these:

1. **It says it can't serve.** `GET /health/ready` answers 503. A load balancer learns that only when it next asks, so the copy goes on taking requests for `stop_notice_seconds`. Every answer from here on closes its connection. So a client that keeps connections open makes its next request on a new one, and few are left idle to be closed just as a request arrives.
2. **At the same moment it hands on the timed work.** It starts no webhook delivery and no plugin's call, records those under way, and frees the owner's lock, so another copy takes the work at its next look. This does not wait for the requests, and the requests do not wait for it.
3. **It takes no more connections** once `stop_notice_seconds` has passed, closes the idle ones and finishes the requests under way, for up to `stop_timeout_seconds`. What is left then is cut off: a transaction under way is rolled back, a delivery or a plugin's call is made again by the next owner, and the log says so.
4. **It writes the [last check-in times](#last-check-in-times) it holds, gives up its connections, then its place in the install**, all within `database_wait_ms`. The place goes last, since an upgrade that finds none taken may change the schema.

The metrics address, where there is one, answers until the end, so the drain can be watched. The process then ends with exit code 0. A second signal ends it at once, with requests unfinished. A signal before it listens ends it too, as nothing is under way.

**The times are the operator's.** `stop_notice_seconds` depends on how often the load balancer asks and how many answers it waits for. IoF can't know that, and too short a time loses requests, so on PostgreSQL there is no default, and 0 is for an install with nothing that asks. It is not a setting on SQLite, where there is no other copy to send requests to and waiting would only lengthen the stop. `stop_timeout_seconds` may be left out, because the operator has already said how long a request may take: `request_timeout_seconds` cuts off none. Neither has a maximum. Whatever stops the copy has to wait longer than both and `database_wait_ms` together before it kills it.

### State and data

SQLite tables, created by forward-only migrations:

| Table | Holds |
|---|---|
| `flags`, `flag_limits` | Names, descriptions, the template each flag came from, version and hardware limits |
| `flag_templates` | [Flag templates](templates.md) |
| `settings` | Flag, scope (all, group, device), scope ID, value |
| `disabled_flags` | Disabled flags, who and when |
| `frozen_flags`, `frozen_devices`, `loose_freezes`, `loose_devices` | [Frozen flags](freezing.md), who and when, the devices each is kept on, the freezes whose devices are being written or cleared, and the devices whose firmware changed meanwhile |
| `deleted_flags` | The names of [deleted flags](lifecycle.md#deleting-for-mistakes-only) that a device had declared, which stay taken |
| `groups`, `group_devices` | Group names, the field that made a group, and listed members |
| `standing_exclusions` | The groups that are [standing exclusions](#standing-exclusions), with the note of why, who added each and when |
| `field_definitions`, `device_fields`, `flag_fields`, `group_matches` | Custom fields, their values, and the groups they define |
| `group_members` (a view) | Who is in each group, listed or matched |
| `devices` | ID, first and last check-in, firmware and hardware versions, protocol version, key IDs, report sequence, take number and a digest of the last report, held set number, declared flags, when the field source last answered values for it and when the call whose answer was last written began |
| `device_flags` | Latest reported state per device and flag, waiting for restart, whether its condition confirmed it, reason, revert number |
| `retries` | Revert numbers being retried |
| `device_sets` | Last set built per device: number, content hash (of the payload numbered 0, full-report request included), bytes, key ID, refusal reason |
| `projects` | Names and when made, and `settings_version`, which names one state of [what a copy remembers](#what-a-copy-remembers) of the project |
| `webhooks`, `webhook_deliveries` | Endpoints with their secrets, and the queue and log of what each is sent |
| `decision_hooks` | Each project's hooks with their secrets, timeouts and rules |
| `plugins`, `plugin_storage`, `plugin_events`, `plugin_timers` | Each installed plugin with its grant, and what it keeps and has waiting |
| `plugin_maximum` | The install's maximum memory and call time for a plugin, in one row |
| `api_keys` | Name, kind, fingerprint, created by and when, revoked when, project, whether a system admin key, role, and when it was last used, noted at most once a minute |
| `change_log`, `install_log` | Time, key name, action, detail; a project's changes, and the install's. An index finds the entries about a flag |
| `change_log_flags` | The flags each import or narrowing of many flags changed, by its entry in the change log |
| `meta` | On SQLite, the last set number issued, for every project, and the one up to which a set not yet stored is decided again. On PostgreSQL the numbers come from the sequence `set_numbers`, and each project keeps the second as `projects.outdated_through` ([decision](server/decisions/2026-12-21-turns-by-project-and-refusing-overload.md)) |

Each table a project owns has a `project` column that begins its keys.

Only each device's latest reported state is kept, with no report history. Removing a device deletes its rows. Change log entries that name it stay. `iof-server backup <path>` writes a consistent copy with SQLite's `VACUUM INTO`, while the server runs or not, and refuses a file that already holds data. `iof-server restore <path>` puts a backup in place, with the server stopped. It brings back an older state, disabling a flag included. It refuses:

- while another copy holds the lock;
- when a `-journal` or `-wal` file that the stopped server left beside the database cannot be rolled into the old database first, as when that is damaged. SQLite would roll it into the restored file;
- a file that is not a whole IoF database: not SQLite, failing `PRAGMA quick_check`, or without IoF's migration record.

The backup is copied beside the database, with what a `-wal` file beside the backup holds, checked, and renamed over it, so the database is either the old file or the whole backup.

A check-in applies its report and decides its set in one transaction, or, when it asks a field source, applies its report in one and stores the answer, if there is [anything to write](lookup.md#from-a-plugin), and decides its set in the next, and stores a newly signed set in a second, which writes only if the device's stored set has a lower number and no [freeze](freezing.md#freezing-a-large-fleet) began or took effect since it was decided. A set refused for a freeze is decided again. A crash or a signer failure between the two leaves the report recorded, a set number skipped and the old set stored. Each operator change runs in one transaction. IoF takes a lock on a file next to the database, so a second copy on the same data is refused.

SQLite keeps its changes in a write-ahead log, so the database is its file with the `-wal` and `-shm` files beside it, on a disk of the machine itself and not a network file system. The server does not start where SQLite can't keep one. A read beside check-ins first empties a log that has grown long, so reads that follow each other do not let it grow without end.

#### Last check-in times

A copy holds the last check-in times of known devices and writes them together every 5 seconds, so a check-in that changes nothing writes nothing, and on PostgreSQL costs no row version, no WAL and no commit to wait for. A device's first check-in, and whatever else a report changes, is written in the check-in's own transaction (`server/iof-server/src/last_check_ins.rs`).

- **What a crash loses** is the times held, at most a few seconds of them, and nothing else (IOF-243). A time is held only once its check-in has committed, or has been answered by a read that found nothing to change, and let go only once it is written, so a write that fails, as while the database is away, is tried again at the next. A copy that is told to stop writes them after its last check-in ([Stopping](#stopping)). One that is killed, told twice to stop, or can't reach its database as it stops loses them as a crash does.
- **The interval is a constant,** not a setting, as nothing in a product decides it. One commit then stands for every check-in of a copy in that time, so a longer one saves next to nothing, and at 5 seconds the delay hardly shows where the times are read (below).
- **The bound** is 100,000 times for a copy, some 10 MB, and those of the check-ins under way as it gets there. Above it, a check-in of a device whose time is not held writes it in its own transaction: slower, and nothing is lost or refused.
- **A time never moves backwards.** A batch writes a time only over an earlier one, so of two copies the later check-in's stays, whichever writes last. A copy whose clock ran ahead leaves a time that stands until the other clocks pass it.
- **A batch only updates,** so a device removed meanwhile is not made again. A project renamed meanwhile loses the times held under its old name, and its devices' next check-ins set them.
- **Turns and locks.** A batch is at most 1,000 devices of one project, in one transaction under the project's turn, shared as a check-in's is. It waits for a connection as timed work does, behind operators' changes, within `database_wait_ms`, and never on the connection kept for them. On PostgreSQL it is one statement that locks the rows in the order of their IDs and passes over any that is held, which the next batch writes. As it waits for no row while it holds others, batches and check-ins never deadlock over them. On SQLite it is one short update for each device: SQLite runs a single one for them all by reading every device of the project.
- **A device's check-ins that may change something run one at a time.** That was the lock of the device's row, which each check-in began by writing. It is now a turn of the device's own on PostgreSQL, an advisory lock taken in the round trip that begins the transaction, after the project's turn and before any row. PostgreSQL writes nothing for it, where it writes a row's lock into the row. Two devices whose keys collide only take turns.

What the delay means to each reader:

| Reader | What a few seconds' delay means |
|---|---|
| `GET /v1/devices`, `GET /v1/devices/{id}` and a group's devices, and `iof`, MCP and plugins, which call them | `last_check_in` may be a few seconds behind what else the record shows: a flag just reported confirmed beside the time of the check-in before. A script that waits for a device's next check-in sees it that much later |
| Those lists sorted by `last_check_in` | Devices that checked in within the last few seconds may stand where their check-in before put them |
| The web UI's device list, device page, group members and reverted devices | It says "just now" for the first minute, so the delay shows only at the turn of a unit |
| `iof-server backup` | A backup of a running server holds the times written so far |

Nothing decides by the time: resolution, reports, freezes, rollout schedules, the stale report, webhooks and the field source do not read it. A device's first check-in time, which some do read, is written at once.

#### Reads beside check-ins

On SQLite requests take one database connection in turn, so none sees what another is in the middle of. On PostgreSQL a transaction that writes takes the install's turn and its project's, each shared or alone, so a project's check-ins run at once and its changes do not run beside them, and a route that only reads sees one moment ([decision](server/decisions/2026-12-21-turns-by-project-and-refusing-overload.md)). Counting a flag's [state](#a-flags-state-across-devices), [previewing](#operator-api) a change and the [stale report](lifecycle.md#stale-report) read the whole fleet, and so can comparing a [file](import.md#an-import) with the project, so they take no turn: they run on a connection that can only read, each on the state of one moment, and off the thread that serves requests. A check-in never waits for them, whatever the size of the fleet ([decision and measurement](server/decisions/2026-12-13-count-beside-check-ins.md)). They wait for each other, and one whose caller is gone stops. The counts of a page of flags, and of [an import](import.md#the-counts), give way to the others after each slice of the fleet.

Past capacity, serving requests in the order they came would answer hardly any. The queue grows to `database_wait_ms`, so each request reaches its connection as its wait runs out, does part of its work, rolls back and is refused. So a request that has just arrived gives up its first wait for a connection once half of `database_wait_ms` is spent, before it has cost the database anything but its authentication, and one that is served has half left to finish in (IOF-409). Operators' changes, which go first, and timed work, which tries again, wait for all of it. A change goes first for the connection it authenticates on too: behind the authentication of a fleet's check-ins, it could run out before it reached the queue it goes first in. A setting for the share would be one more thing to tune: what a request needs is far under half at any wait an operator would choose, and a larger share only makes the refused wait longer.

What a plugin's call only reads takes no turn either, so it does not wait behind check-ins' commits: the plugin's row, the check that it is still on and granted, and its storage. These reads are of a row or two, and run on up to four connections of their own for each copy, which can only read, so none waits for a count of the fleet ([decision and measurement](lookup/decisions/2026-12-21-unchanged-answers-and-plugin-reads.md)). A host function that changes something checks and writes in its turn.

#### What a copy remembers

A check-in reads much that belongs to its project and rarely changes: each flag with its closing, disabling, freeze, limits and settings for all devices and for groups; the conditions of the groups a setting or a standing exclusion uses; the standing exclusions; the definitions of device fields; and the project's live connector keys. A copy remembers these for each project whose devices check in with it, and a check-in reads `projects.settings_version`, which says whether they still stand. Only when that is another version does it read them again.

What belongs to the device is read at each check-in: its record, reverted flags and set, its own settings, its field values, the groups that list it and the freezes that keep it. There may be as much of that as there are devices, and one statement reads it all, with the version (`server/iof-server/src/device_state.rs`).

**No change is missed** (IOF-53, IOF-243). A check-in that changes nothing reads the version with all else it needs, at [one moment](#a-check-in-that-changes-nothing). Any other reads it in its own transaction, once it holds its project's turn, which a change takes alone. So it sees every change committed before its turn, through whichever copy, and none is made before it ends. Nothing waits for a time to pass and no copy is notified of anything. The version is read before the settings it names, so they are never older than it, and again after them. When it changed meanwhile, which only a write that takes no turn can cause, that check-in uses what it read and the copy does not remember it.

**No write forgets.** Triggers in the database give the project a new version in the transaction of every write that changes what is remembered, whoever writes: a route, an import, a plugin, a command or a person at the database's own prompt. The migration that adds them says which writes give none and why: those a check-in makes itself, for which check-ins would otherwise wait for each other, and those of what belongs to one device. Tests fail when a table is read that no trigger watches, when a watched table lacks a trigger, as after a migration that makes it again, and when a new column is neither watched nor listed as not read.

A version is random and not a count. A change rolled back, a project that takes another's old name, a restored backup and a database that fails over to a replica that lacks the last changes could each bring a count back for other settings.

**A revoked key is refused at once** (IOF-73). A copy finds a key it remembers by its fingerprint, and the check-in uses it only when the settings it finds current, in its one read or its own transaction, still hold it. Otherwise nothing of the check-in is kept, and the database is asked for the key, as it is for one the copy does not remember. It is also asked once a minute for each key, when the key's last use is due to be noted.

**How much a copy remembers:** of each project whose devices check in with it, one state, and so at most what the database holds of the settings above for those projects. It does not grow with the fleet or with time. A copy that starts remembers nothing and reads each project at its first check-in.

SQLite does the same with the same triggers.

## Alternatives considered

**Remember a project's settings for a set time, or until PostgreSQL notifies the copy.** No read at all at most check-ins. It lost because a disable would wait for the time to pass, and a copy that missed a notification, as one that reconnects does, would serve old settings for as long as it missed it.

**Have each change raise the version in the server's code.** No triggers to keep in two dialects. It lost because the writes are in many modules, and one that forgot would leave a disabled flag on.

**Do nothing: send flags with a device platform's configuration sync.** No server to build. It lost because that is the do-nothing that the [protocol design](protocol.md) rejected: no per-device signed sets, no revert tracking.

**Use an existing open-source flag platform for definitions and targeting.** Less to build, and a web interface for free. It lost because the operator would run and learn two systems, against a self-contained platform (Noah Grant, 2026-11-30); because several carry licences that need review (research, section 3a); and, as my reasoning and not something tried, because rules like "off wins", device-side version limits, disabling and retry would map awkwardly onto their targeting.

**PostgreSQL first**, as the roadmap said. Several copies, and the usual choice. It lost because it is a second thing for every operator to run. It comes after the MVP.

**Build every device's set the moment an operator changes something.** Operators would see the result sooner. It lost because it signs for devices that may never check in, and disabling a flag would send a burst of signing calls.

**A gRPC operator API.** Typed. It lost because a JSON API is easier for the operator's own scripts.

**A signing call for every check-in.** Never stale. It lost because the signature only changes with the content.

## Failure modes and risks

| Failure | Detection | Behaviour | Reach |
|---|---|---|---|
| Signer unreachable | Signing call fails | Sets already built are served, and no other request waits on the signer. New changes, **disabling a flag included**, wait | All devices |
| Disk full or file damaged | Check-ins return 5xx; start-up checks | Devices keep their flags. Restore from a backup, which loses later actions | All devices |
| Restore from an old backup | The operator performs it | Older settings return, **including which flags are disabled** | All devices |
| Clock behind the last set number | Start-up check; "older" refusals | The server logs an error at start; sets resume once the clock passes the number | All devices |
| Two operators change the same flag | Change log order | Last write wins; both are logged | One flag |
| Operator disables the wrong flag | Change log | Enable it. By default that clears its settings | All devices |
| A copy is killed, or cut off as it stops | Load balancer health check; the log, when it was told to stop | The others answer, and another takes the timed work once PostgreSQL sees the connection end. A delivery or a plugin's call under way is made again | Requests it had under way |
| A copy loses its database | `GET /health/ready` answers 503 | A load balancer that asks sends to the other copies until it is back. With one copy, connectors get errors and devices keep their flags | That copy |
| Two copies on one data file | Lock file | The second refuses to start | None |
| Check-in rate beyond what SQLite handles | Slow check-ins | Delays, then timeouts at connectors; devices keep their flags. PostgreSQL is the way out | All devices |
| Report disagrees with the record | Sequence rules | A full report is requested | One device |
| Flag deleted while devices still declare it | Declared flags in the device record | Left out of sets; devices turn it off | All devices |

## Privacy

IoF stores device IDs, firmware and hardware versions, flag names and states, and operator key names. It has no location or user data. A device ID can be personal data if the operator links it to a person elsewhere. Latest state only is kept, and removing a device deletes it (IOF-95). The change log keeps device IDs and the names of keys, people and teams indefinitely unless `change_log_retention_days` is set, so a removed device's ID stays in old entries.

## Security

**New entry points:** the operator API and the connector check-in call, both authenticated by bearer keys, and the [health check](#health), which takes no key, reads nothing of the request and says only yes or no. Keys are stored as fingerprints, shown once, revocable (IOF-73), and a connector key reaches only the check-in call (IOF-120). A stolen operator key controls every flag. A stolen connector key reads sets and fakes device status, as the protocol design says.

**The metrics' address**, when set, answers anyone who reaches it with counts of the install, and with no name or value of it.

**Signing:** a key file is read only by IoF and refused if others can read it. A service signer sees every payload and is called over HTTPS with a credential read from a file, which is refused if others can read it. Someone who controls the server host controls a key file.

**Input:** reports come from authenticated connectors and are decoded with bounded, fuzzed code. `max_body_bytes` stops oversized requests. The request timeout stops a client that holds a connection open without finishing its request. The per-peer rate limit runs before authentication, so a peer without a key can use up only its own limit, not everyone's.

## Validation

- **Resolution tests** over every combination of the table, for each of IOF-9, IOF-10, IOF-11, IOF-78, IOF-79 and IOF-343, and of a device a standing exclusion holds against each step after it (IOF-400): `tests/resolve.rs`, and through check-ins, previews, counts, closing, hooks and import in `tests/standing_exclusions.rs`.
- **Protocol tests:** the shared vectors and schema check from the [protocol design](protocol.md).
- **With the agent:** the server and the agent core on its test platform, joined by a test connector (IOF-46), through every row of the agent's state table.
- **API tests** for every route and for a connector key refused everywhere else (IOF-120).
- **Load:** 100 simulated devices checking in (IOF-53), reporting check-in time. The load harness, `iof-load` in `server/iof-load`, is a fake connector that checks a fleet of the size and check-in pattern a scenario file gives in with running copies, changes a flag for a share of it, brings a share back after a gap with full reports and disables a flag, and measures check-ins per second, latency, the time to the last device's set without the disabled flag, and the servers' CPU, memory and database size (IOF-248, IOF-249). `scripts/load.sh` starts the copies for a run; the checks run two small fleets, one on SQLite and one on three copies on PostgreSQL, and each release runs `server/iof-load/scenarios/release.toml` on both and adds the results to its notes (IOF-250). The [load guide](../docs/load.md) says how to run it.
- **What a copy remembers:** each kind of change through one copy is seen at the next check-in through another, and a key revoked through one is refused at once by the other, in `tests/copies_see_changes.rs`; the triggers, and that a device's groups are the ones the database gives, in `src/project_settings.rs`.
- **A check-in that changes nothing:** it runs one statement and begins no transaction, in `tests/one_statement.rs`; over projects, devices and check-ins made at random it gives the bytes that serving it in full gives, which then changes nothing in the database, in `src/sets/unchanged.rs`; beside a disable, or a newer report, that has not committed it comes wholly before it, in `tests/turns.rs`; and its read keeps to the budget, in `tests/overload.rs`.
- **Backups:** back up, restore and compare; run each migration from the previous release.
- **Fuzzing** of the report decoder.

A release is blocked by a set that fails the schema, a connector key that reaches any other route, or a restore that doesn't reproduce the backup.

## Rollout and back-out

1. Schema and the resolution function.
2. The check-in call and the signer.
3. The operator API and `iof`.
4. Packaging as one binary and a container image.

Each step runs its tests alone. **Back-out:** before the first release, change anything. After it, migrations only go forward, so take a backup before each upgrade; a downgrade means restoring that backup, which loses later actions, disabling a flag included.

## Open questions

None.

## References

- [Roadmap](../research/2026-11-18-iot-feature-flags-roadmap.md)
- [Research: flag platforms](../research/2026-11-18-iot-feature-flags.md)
