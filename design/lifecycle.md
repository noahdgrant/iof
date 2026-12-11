# Flag lifecycle: states, retirement and stale flags

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all what retiring does and what the stale report measures |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md): IOF-263 to IOF-268, and IOF-295 for these |
| Code | [`api/lifecycle.rs`](../server/iof-server/src/api/lifecycle.rs), [`0016_flag_lifecycle.sql`](../server/iof-server/migrations/0016_flag_lifecycle.sql), [`check.rs`](../server/iof-cli/src/check.rs) |
| Related | [Server design](server.md); [roles design](roles.md); [webhooks design](webhooks.md); [rollout schedules design](rollout-schedules.md); [web UI design](ui.md) |

Its decisions are in [the flag lifecycle record](lifecycle/decisions/2026-12-10-flag-lifecycle.md).

## Summary

A flag has a state: `active`, `made_default`, `deprecated` or `retired`. The first three only label it. A retired flag is off everywhere for good and keeps its name for ever. A report measures every flag against what the caller counts as stale, and `iof flag check` fails a firmware's CI when it still declares a flag that is retired or unknown.

## Problem

A flag lives until someone deletes it, and its name can then be used for something else, which old firmware would obey. Nothing shows which flags have done their job and should leave the firmware.

## Design

### States

The `flags` table gains `state` and `state_since`. `PUT /v1/flags/{name}/state` with `{"state": …}` moves a flag. It needs `flags.delete`, not limited to groups, and ownership for a caller limited to its own flags. A move to the state the flag is in does nothing. Each move is logged as `set_state` with `flag`, `state` and `from`, and told to webhooks and plugins as `flag.state_set`. No decision hook is asked: no move can turn a flag on.

### Retiring

Retiring is refused with 409 while any device's last full report declares the flag, with the number of devices and every firmware version they run, each with its count. With `"force": true` it goes ahead, and the log entry holds `forced` and `devices`.

A retired flag:

- is left out of every flag set, as a deleted flag is, so a device turns it off at its next check-in; the device view resolves it as `retired`;
- refuses with 409 a change of state, setting, limits or kill, a retry and its removal;
- keeps its row, so its name and identifier can't be taken again in its project, and creating a flag of that name says it is retired.

Its settings stay as a record. Its owners and custom fields can still change, since neither turns anything on.

The rollout schedules plugin stops a retired flag's schedule when it hears `flag.state_set`. A plugin granted before that event existed stops it the next time it looks at the flag; a paused schedule never looks again by itself, and refuses to resume.

### Stale report

`GET /v1/stale-flags` needs `devices.read` and answers every flag with its state, the days in it, how many devices the caller reaches, how many declare the flag, how many of those report it on trial or confirmed, and the declaring devices by firmware version.

The caller says what is stale in the query, and nothing is stored, so there is no default:

| Parameter | A flag meets it when |
|---|---|
| `active_days`, `made_default_days`, `deprecated_days`, `retired_days` | It has been in that state at least this long |
| `on_at_least`, `on_at_most` | The percentage of the devices declaring it that have it on is at least, or at most, this |
| `not_declared_from` | No device on this semantic version or later declares it. A declaring device whose version is not a semantic version counts as later |

Each flag lists the criteria it meets in `stale`; meeting any one makes it stale. A retired flag is judged by its age alone. The share criteria skip a flag that no device declares.

### `iof`, the web UI and MCP

`iof flag mark` moves between the first three states. `iof flag retire` needs `--yes`, and `--force` for a declared flag. `iof flag stale` takes the parameters as flags. `iof flag check <folder>` reads a folder of flag files as the firmware build does and exits 1 for a declared flag that is retired or unknown, 2 for a folder the build would not read.

The Flags page moves and retires a flag after a confirmation, and the Stale flags page holds the report with a box for each parameter. The MCP tools `setFlagState` and `listStaleFlags` come from the OpenAPI document.
