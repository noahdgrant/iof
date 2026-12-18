# Flag lifecycle: rollout, closing and stale flags

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all what closing does to devices and what the stale report measures |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md): IOF-94, IOF-263 to IOF-268, IOF-374 to IOF-377, and IOF-295 for these |
| Code | [`api/lifecycle.rs`](../server/iof-server/src/api/lifecycle.rs), [`api/moves.rs`](../server/iof-server/src/api/moves.rs), [`0024_close_with_an_outcome.sql`](../server/iof-server/migrations/0024_close_with_an_outcome.sql), [`check.rs`](../server/iof-cli/src/check.rs), [`ci/flag-sync`](../ci/flag-sync) |
| Related | [Server design](server.md); [roles design](roles.md); [webhooks design](webhooks.md); [freezing design](freezing.md); [rollout schedules design](rollout-schedules.md); [web UI design](ui.md) |

Its decisions are in the [lifecycle records](lifecycle/decisions/2026-12-13-close-flags-with-an-outcome.md), among them [where a deleted name is kept and what a disabled flag does when it is closed](lifecycle/decisions/2026-12-14-deleted-names-and-disabled-flags.md).

## Summary

A flag is `active` while its behaviour is being proven. An operator then closes it: `kept`, the behaviour stays in the firmware, or `dropped`, it comes out. Either way the flag's check is removed from the firmware, and until every device has the new firmware the server keeps giving the closed flag's answer: on for kept, off for dropped. A closed flag can be reopened. A report measures every flag against what the caller counts as stale, `iof flag check` tells a firmware's CI what it still declares, and `iof flag sync` creates, off, the flags a firmware's CI finds new.

## Problem

A flag lives until someone deletes it, and its name can then be used for something else, which old firmware would obey. Nothing shows which flags have done their job and should leave the firmware. Removing a flag from a firmware's source does not remove it from devices in the field, which keep asking until they update, if they ever do.

## Design

### The lifecycle

```mermaid
stateDiagram-v2
    direction LR
    state "Closed: kept" as Kept
    state "Closed: dropped" as Dropped
    [*] --> Active: create
    Active --> Kept: close as kept
    Active --> Dropped: close as dropped
    Kept --> Active: reopen
    Dropped --> Active: reopen
    Active --> [*]: delete
    Kept --> [*]: delete
    Dropped --> [*]: delete
```

| State | What a device that declares the flag gets | What the firmware does next |
|---|---|---|
| `active` | What the flag's settings, its [freeze](freezing.md) and whether it is disabled say | Keeps the flag's check while the behaviour is proven |
| `kept` | On, unless the flag is disabled, the device reverted it or is outside its limits | Removes the check and keeps the behaviour |
| `dropped` | Off | Removes the check and the behaviour |

Rolling out, a finished rollout, a freeze and being disabled are not states of this lifecycle. They say what devices get now, and apply to an active flag; one closed as kept can be disabled too.

### From a new behaviour to clean firmware

```mermaid
flowchart TD
    create["Create the flag and ship firmware that declares it"] --> roll["Roll it out: groups, then a rising percentage"]
    roll --> watch{"Does it work?"}
    watch -- "a problem" --> stop["Lower the percentage, freeze or disable"]
    stop --> fixed{"Fixed?"}
    fixed -- yes --> roll
    fixed -- no --> dropped["Close as dropped"]
    watch -- "yes, on as far as wanted" --> kept["Close as kept"]
    kept --> remove["Ship firmware without the check"]
    dropped --> remove
    remove --> wait["Devices update. Until then the server gives the closed flag's answer"]
    wait --> gone["No device declares it: the flag stays, closed"]
```

### States

The `flags` table holds `state` and `state_since`. `PUT /v1/flags/{name}/state` with `{"state": "active" | "kept" | "dropped"}` moves a flag. It needs `flags.close`, and `flags.set-all` as well to close as kept or to reopen, neither limited to groups, and ownership for a caller limited to its own flags. A move to the state the flag is in needs the same and does nothing. Kept and dropped are not moved between directly: the flag is reopened first. Each move is logged as `set_state` with `flag`, `state`, `from` and the number of devices declaring the flag, and told to webhooks and plugins as `flag.state_set`.

Closing as kept and reopening a dropped flag can turn a flag on, so they are sent to [decision hooks](decision-hooks.md). Closing as dropped and reopening a kept flag only move devices toward off, so they are not (IOF-224).

### A closed flag

- Its settings stay, unused, so reopening returns the flag to them.
- It refuses with 409 a change of setting and a freeze, and closing ends a freeze, which reopening does not bring back. One closed as dropped also refuses to be disabled or enabled and a retry. One that was disabled when it was closed stays so, and is still disabled once reopened.
- Its limits, owners and custom fields can still change. A change of limits goes to decision hooks as it does for an active flag.
- One closed as kept can be disabled, enabled and retried. Closing a disabled flag as kept turns nothing on: it stays off until it is enabled, and the confirmation says so. Enabling it keeps its settings, whatever `restore_on_enable` says, and the flag is then on for every device that declares it, since it is closed. So that enabling needs `flags.set-all` beside `flags.disable`, says so before it is confirmed, and is put to decision hooks. A later reopening returns to them.
- One closed as dropped is left out of every flag set, so a device turns it off at its next check-in.
- Its name and its identifier in a flag set are not given to another flag.

Closing a flag as kept is refused with 409 while a [standing exclusion](server.md#standing-exclusions) holds a device whose last full report declares it, naming the group and how many of its devices; the preview, an import and `iof flag close` refuse it the same (IOF-400). The next firmware drops the flag's check, so the server could not keep those devices off once it ships: the flag stays active, or is closed as dropped, which is allowed. It is counted before the decision hooks are asked and again once they have answered. A flag already closed as kept when an exclusion is added is held off on its devices only while their firmware has the check, which the addition's preview says.

The rollout schedules plugin stops a closed flag's schedule when it hears `flag.state_set`. A plugin granted before that event existed stops it the next time it looks at the flag; a paused schedule never looks again by itself, and refuses to resume.

### Warnings before a move

Closing is never refused for what devices have not proven. What a move does is read first, from `POST /v1/flags/{name}/preview` with `{"change": "close", "outcome": "kept" | "dropped"}` or `{"change": "reopen"}`, which changes nothing and answers these as `effect`:

| Count | Why it matters |
|---|---|
| Devices it turns on, and off | Closing a partly rolled out flag as kept turns it on for every other device that declares it |
| What keeps the devices it turns on off now, and those it turns off off after it | An operator who set the flag off for a group on purpose sees that the move undoes it |
| Devices that reverted it | With a flag closed as kept they keep it off only while their firmware has the check |
| Devices on trial, and on and not yet reporting | The behaviour is not proven on them |
| Devices declaring it, by firmware version | They still ask for it |

What keeps a device off is the first step of [resolution](server.md#resolving-a-devices-flags) that decides it off, and `kept_off_now` and `kept_off_after` count the devices by it, the most first: `standing`, with the group of a [standing exclusion](server.md#standing-exclusions) that holds a device declaring the flag, one count for each such group; `group`, with the group's name and its setting, off or a percentage that leaves the device out; `device`, its own setting; `missing_field`, no value for a field that must be known; `all_devices`; `no_setting`; `dropped`, the flag closed as dropped; `frozen`, a freeze that does not keep the device; and `not_offered`, a device that cannot run the flag, as one outside its limits or with the flag disabled. A device several groups keep off is counted under each, so the counts can add up to more than the devices turned on, and where a group set off keeps it off, a group whose percentage leaves it out does not count ([decision](lifecycle/decisions/2026-12-17-what-keeps-a-device-off.md)).

The web UI shows each of these in the confirmation of every move, says what it means for that move, and leaves out a count of no devices. It says what keeps the devices off in a sentence, the most first: "Turns it on for 93 devices, including 41 in vip-devices and 22 in protected-channels, which are set off." Neither it nor `iof` repeats a flag's closing as dropped or its freeze, which the move names already. For a closing as kept it also says that firmware without the flag runs the behaviour with no automatic revert.

Reopening a kept flag can turn it off on most of the fleet: every device its settings do not take in. No decision hook is asked, since off is the safe state, so the confirmation leads with how many devices turn off and shows the settings the flag returns to. `iof flag reopen` prints the same. An [import](import.md#the-counts) that closes or reopens flags answers the same counts, for all it changes at once. A device on older firmware that gets the flag only because it was closed puts it on trial as usual, and can revert it.

### Deleting, for mistakes only

Closing is how a flag is finished with. Deleting is for one made by mistake, and everything about it says so: the web UI keeps it at the foot of the flag's page, away from closing, says to close the flag instead, and asks for the flag's name to be typed; `iof flag delete` says the same and needs `--yes`.

`DELETE /v1/flags/{name}` needs `flags.delete`, a permission apart from `flags.close`, so a role can finish flags and not delete them. It removes the flag and turns it off on each device at its next check-in (IOF-94). While any device's last full report declares the flag it is refused with 409, with the number of devices and every firmware version they run, each with its count, for a caller with `devices.read`; with `force=true` it goes ahead, and the log entry holds `forced` and `devices`.

The `flags` table records whether any device has ever declared the flag: a full report that does marks it, one that arrives late too, and so does replacing or removing the record of a device that declared it before the flag was made. Deleting such a flag, or one a device declares then, puts its name in `deleted_flags`. It stays taken for ever, and with it the flag's identifier, which is made from the name, so a device that comes back with old firmware never gets another flag's answer, and creating the name again, by an import too, is refused, saying why. Only a flag no device has declared frees its name. The preview of `{"change": "delete"}` answers `effect` and, as `name_stays_taken`, which it will be.

### Stale report

`GET /v1/stale-flags` needs `devices.read` and answers every flag with its state, the days in it, how many devices the caller reaches, how many declare the flag, how many of those report it on trial or confirmed, and the declaring devices by firmware version. It reads every device, [beside check-ins](server.md#reads-beside-check-ins), which do not wait for it.

The caller says what is stale in the query, and nothing is stored, so there is no default:

| Parameter | A flag meets it when |
|---|---|
| `active_days`, `kept_days`, `dropped_days` | It has been in that state at least this long |
| `on_at_least`, `on_at_most` | The percentage of the devices declaring it that have it on is at least, or at most, this |
| `not_declared_from` | No device on this version or later declares it, in the order of [version conditions](fields.md#groups-defined-by-fields). A declaring device whose version is in no form IoF compares counts as later |

Each flag lists the criteria it meets in `stale`; meeting any one makes it stale. A closed flag is judged by its age and by `not_declared_from`, which shows that no firmware in the fleet needs its check any more. The share criteria skip a flag that no device declares.

### `iof`, the web UI and MCP

`iof flag close <name> --kept` or `--dropped` and `iof flag reopen <name>` print the warnings and need `--yes`. `iof flag delete <name>` needs `--yes`, and `--force` for a declared flag. `iof flag stale` takes the parameters as flags.

`iof flag check <folder>` reads a folder of flag files as the firmware build does. It warns of each declared flag that is closed, saying whether to keep or delete the behaviour, and exits 1 for a declared flag the server does not have, and with `--strict` for a closed one too. It exits 2 for a folder the build would not read.

The web UI closes, reopens and deletes a flag from the flag's page, each after a confirmation with its warnings. Its stale page lists the stale flags once a criterion is given, and keeps the last criteria in the browser, not on the server. Its list shows active flags unless the person asks for closed ones. The MCP tools `setFlagState` and `listStaleFlags` come from the OpenAPI document.

### Creating a firmware's flags from its CI

`iof flag sync <folder>` reads the folder as `iof flag check` does, in the same code, and creates each flag it declares that the project lacks, in one call to `POST /v1/flag-batches`, so one transaction creates every flag or none (IOF-374). A new flag has no settings, so it is off for every device until an operator sets it; that is why CI may create flags with no person watching, and why a key whose role holds only `flags.create` runs it. It changes no flag that exists. It warns of each declared flag that is closed, as `iof flag check` does, and `--dry-run` says what it would create and creates nothing.

A new flag's description is the text of the first `#` comment line of its flag file with text in it, which the agent's build already passes over, or none when the file has none, so a template's description is not used for it (IOF-375). `--template NAME` starts each new flag from the template, and a project that requires one refuses a sync without it before any flag is created, a dry run included. `--min-firmware VERSION` gives each new flag the limit `VERSION..`, which narrows a template's limits as limits given at creation do ([server design](server.md#narrowing-limits)). CI passes the version it builds, which is the first to declare the flag; the [decision](../requirements/iof/decisions/2026-12-16-flag-limits-at-creation-in-bulk-and-from-ci.md) chose that over a version written in each flag file.

It lists each active flag of the project that the folder does not declare, and closes, deletes and changes none of them (IOF-376): one firmware's folder may not declare every flag of the project, and whether such a flag is kept or dropped decides what older firmware runs, so a person closes it.

Its output is for people and for CI alike: one JSON object on stdout, `{"dry_run", "new", "closed", "undeclared"}`, and the warnings and notes on stderr, each a line starting `iof:`. It exits 0 when it did what it was asked, whatever it found, 1 when the server refused or the project requires a template and none was given, and 2 for a folder the build would not read.

`ci/flag-sync` in the repository holds a composite GitHub Action and a GitLab CI file to include that run it (IOF-377), sharing `sync.sh`, which runs `iof` and turns its JSON into the Markdown a person reads. On a change request they run `iof flag sync --dry-run` and comment that Markdown: the Action changes its earlier comment, and the GitLab file its earlier note (`post-gitlab.sh`). Not `iof flag check`, which fails on the flag the change request adds. On the default branch they run `iof flag sync`, then `iof flag check`. The Action downloads `iof` from the release it is given and checks its checksum, or takes a path to one. CI's Flag sync job runs the Action itself against a test server and a stand-in for GitHub's comments API, as on a change request and on the default branch, and the `flag-sync` part runs the same scripts anywhere, with the GitLab file's note script against a stand-in for GitLab's merge request notes API (`scripts/test-flag-sync.sh`). [`docs/ci.md`](../docs/ci.md) is the guide.

## Rollout and back-out

This replaced the states `made_default`, `deprecated` and `retired`. The migration makes the first two `active`, which changes nothing on any device, and `retired` into `dropped`. Every flag already there counts as one a device has declared, since nothing says which were. The change log keeps the states as they were called. `iof flag mark`, `iof flag retire` and `iof flag remove` are gone, and every role that has `flags.delete` gains `flags.close`. IoF has no users yet, so nothing keeps the old names working.

## Open questions

- **A device that declared a name before the flag was made,** and no longer does when it is made, is not remembered, so deleting that flag can free its name.
- **A device IoF has never heard from.** A flag that no device has declared frees its name when deleted. A device flashed with that firmware and not yet connected would get the new flag's answer.
