# A field source at check-ins: what the design left open

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-18 |
| Author | Noah Grant |
| Design | [lookup design](../../lookup.md#from-a-plugin), [plugins design](../../plugins.md#field-source) |
| Requirements | IOF-337, IOF-338, IOF-339, IOF-341, IOF-342 |

## Decision

Building the field source took seven choices the design did not make:

1. **What `supply` may change.** It may write its own storage, which the lookup plugin needs to remember a failure, and may not set a timer, emit an event or call a route other than `GET`. The design names the clock among what it may use, and a timer is more than reading it.
2. **Which of two answers is kept.** Each device keeps when the call began whose answer was last stored, `values` or `unchanged`, beside `supplied_at`. An answer from a call that began earlier is dropped, so a late `values` does not undo a later `unchanged`. A call's start is the check-in's time.
3. **A device removed, or a grant changed, while its call is held open.** The answer is stored only for the device it asked about, told by its first check-in, so a device removed and checked in again since starts with no values, and the check-in applies its report again to the new record. Once dropped, it stays dropped when a freeze has the check-in decide its set again, even if the new record's first check-in is the same time. The answer is stored too only while the plugin is still the project's field source in the generation it was asked in, which every change by an install admin moves on, so an answer given under a grant since changed or taken away is dropped.
4. **A call past `timeout_ms`.** It runs on as a task of its own, holding its turn of `max_concurrent`, and stops the plugin if it then traps, errs or passes a limit, as every other call does. Its answer is dropped. So one slow call holds a turn until the plugin's own `call_timeout_ms`, which an install admin sets below the wait the turns allow.
5. **A grant that gives a project a second field source** is refused as any wrong grant is, 400, naming the plugin that is its field source now. A plugin's grant without `field_source` names any project.
6. **Where it is in `iof` and the web UI.** `iof plugin grant` takes `--field-source-timeout MS` and `--field-source-max-concurrent COUNT`, each needing the other, and `iof field new device NAME --plugin` with `--must-be-known` or `--may-be-unknown`. The web UI's grant form has a box for it with both numbers, empty until given, and the fields form a fourth "Set by". An action that needs `managing-groups` is not recorded in the change log, as one that needs `reading` is not: what it then changes is the plugin's, logged under its name.

7. **An answer that names a field twice** takes none of its values, as one with a value a field can't hold does: the device keeps what it had, the server logs why, and the check-in goes on. Neither value is more right than the other.

## Context

The [lookup design](../../lookup.md) says what a check-in asks, what it does with the answer and what no answer means. It left how a plugin's storage, an earlier call's answer, a removed device and a call that outlives its check-in behave, and the names of the commands.

## Alternatives

- **A `supply` that may only read**, as `decide` may. The lookup plugin could not keep what it needs between check-ins.
- **The last answer stored wins.** Simpler, but a slow call that began first could replace what a later one answered.
- **Cancelling a call past `timeout_ms`.** It would hold no turn, but a call dropped mid-way would never be held to its limits, and a plugin that always hangs would never be stopped.
- **409 for a second field source**, as for a name in use. The grant is wrong on its face, as one naming no project is.
- **The last of a name given twice wins.** An answer would be taken that the plugin may not have meant.

## Consequences

A plugin that stores much for each device needs `storage_bytes` for the fleet. A plugin whose `call_timeout_ms` is far above the grant's `timeout_ms` can hold every turn while a service is slow, and check-ins then wait their full `timeout_ms` for a turn and get no answer, keeping their values.
