# An `unchanged` answer is written only when an earlier call is out, and what a plugin call reads waits for no check-in

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-21 |
| Author | Claude, for Noah Grant |
| Design | [lookup design](../../lookup.md#from-a-plugin), [server design](../../server.md#reads-beside-check-ins) |
| Requirements | IOF-339, IOF-341, IOF-342 |

## Decision

This amends item 2 of [what the field source's design left open](2026-12-18-field-source-at-check-ins.md): a late `values` still never undoes a later `unchanged`, and the server no longer writes every `unchanged` to hold to it.

1. **On SQLite an `unchanged` is written only while a check-in of the same device that began earlier is under way.** With none, no answer can come that it has to stand against, so the device's record is left as it is. One server serves a SQLite file, so its memory holds every such check-in.
2. **On PostgreSQL it is always written**, as before, since a copy does not know what the others have out.
3. **A check-in counts from its first step**, before it waits for the database, and until it ends in any way: an answer, an error, or a request that ran out of time. So a check-in that began earlier and was held up before it asked its plugin is counted too. The server holds only the check-ins under way, whatever the size of the fleet.
4. **What a plugin's call only reads runs on read connections of its own**: the plugin's row and component, the check that the plugin is still on and granted before a host function that only reads, storage reads, and the project's name and the plugin's level for a `GET` to the operator API. There are up to four for each copy of the server, apart from the one check-ins take in turn and the one long reads take. A host function that changes something checks and writes on the serving connection, as before.
5. **What a call used is written only when it passes the most the plugin's calls used before**, in memory or in time. An update that changes nothing makes no commit on SQLite, and on PostgreSQL makes one, so there every call of a plugin did.

## Context

A check-in whose field source answered `unchanged` made two commits where one with no field source makes one: the report, and then when the call began. SQLite waits for the disk at each commit, some 9 ms on the laptop measured, and requests take one connection in turn, so 50 check-ins a second waited for each other without end. The plugin's call took the same connection some eight times only to read, each time behind other check-ins' commits, so calls ran past the grant's `timeout_ms` and gave no answer.

## Measurement

**Commits of one check-in**, counted in each database's log after this change:

| A check-in | With no field source | `unchanged`, SQLite | `unchanged`, PostgreSQL | The lookup plugin asking its service |
|---|---|---|---|---|
| That gets no new set | 1 | 1 | 2 | 3 |
| That gets a new set | 2 | 3 | 3 | 4 |

A new set takes one more with a field source, whatever it answers: the report is a commit of its own, then the set's number, then the signed set.

**The load harness**, on a laptop with 16 CPUs (Intel Core i9-11900H), a release build on SQLite on disk, 100 devices for 90 seconds, the lookup plugin with `timeout_ms` 2000 and `max_concurrent` 16 in its grant. Two runs of each. A flag every device has on is disabled 5 seconds in, and the last column is when it was off on every device. The harness enrols the fleet first, with two check-ins of each device that no time here counts; the calls with no answer in time include those.

| 50 check-ins a second offered | Answered a second | Median | 99th percentile | Calls with no answer in time | Disabled on all after |
|---|---|---|---|---|---|
| No field source, before | 50.0, 50.0 | 16, 16 ms | 0.35, 0.47 s | 0, 0 | 2.6, 2.7 s |
| No field source, after | 50.0, 50.0 | 16, 16 ms | 0.45, 0.61 s | 0, 0 | 2.7, 2.9 s |
| Every answer fresh, before | 46.9, 46.9 | 5.0, 4.7 s | 7.0, 6.7 s | 1471, 1615 | 3.6, 3.9 s |
| Every answer fresh, after | 50.0, 50.0 | 18, 17 ms | 1.6, 1.6 s | 29, 24 | 3.9, 4.0 s |
| Asking at every check-in, before | 45.0, 45.2 | 7.1, 6.7 s | 10.0, 9.6 s | 4356, 4367 | 3.5, 3.4 s |
| Asking at every check-in, after | 40.4, 40.5 | 12.8, 12.9 s | 21.5, 21.2 s | 3735, 3732 | 4.1, 4.2 s |

**The slow check-ins of the fourth row are those after the flag is disabled.** Every one over 200 ms was due in the 6 seconds after it, and with the flag disabled at 45 seconds instead they came from 45 to 50, but for a few at one moment of one run. Every device needs a new set at once, which takes more commits than the disk gives, so check-ins wait for each other, up to 1.9 s. With no field source the same moment takes up to 0.9 s and passes in some 4 seconds. So it comes back at every change that reaches the whole fleet, and lasts longer with a field source on. The calls with no answer in that row were all made while the fleet enrolled, 64 devices at once, each asked about for the first time; none was in the measured run.

Asking at every check-in got slower at this rate. Each such check-in makes three commits, which is more than the disk takes 50 times a second, before and after. Before, nearly every call ran out of time while it waited to read, so little was asked and little written. Now more calls reach the service, and what they write makes the check-ins wait longer. At a rate the disk takes, 20 a second, both are much the same: a median of 39 and 40 ms before, and 43 and 43 ms after.

## Alternatives

- **Write no `unchanged` at all.** Simplest, and a slow call that began earlier could then put back values a later check-in was told to keep as they were.
- **Count a call only once its plugin is asked.** A check-in that waited for the database before that would be missed by one that began later and ended first.
- **Keep the last `unchanged` of each device in memory.** It needs no write either, and it grows with the fleet.
- **Know the calls of every copy on PostgreSQL**, through a table or advisory locks. It would cost what the write costs.
- **The connection of the [long reads](../../server/decisions/2026-12-13-count-beside-check-ins.md).** A plugin's call would wait for a count of the fleet, and that connection writes the log back before each read, which waits for the disk.
- **The plugin's own row and grant kept in memory.** No read at all, but a plugin turned off or granted anew by another copy would go on.

## Consequences

`supply_started_at` on SQLite no longer says when the last `unchanged` was. It says when the call began whose answer was last written, which is all that the next answer is compared with.

Each copy of the server holds up to four more connections to PostgreSQL once its plugins run. They take no lock, and their transactions are `REPEATABLE READ, READ ONLY`.

A read sees every change answered before it began, the plugin's own writes included, so a plugin turned off or granted anew during a call can read nothing more. SQLite's write-ahead log stays small beside them, since each read is short: it reached 5 MB while 40 MB were written beside reads that followed each other with no pause.

A project that asks its service at every check-in still makes three commits for each. A fleet-wide change still makes three for each device with a field source on, where two would do if the report and the set were decided in one transaction, which would hold the database while the plugin answers. One write for what the plugin keeps and for its answer would need the plugin's storage and the check-in in one transaction.
