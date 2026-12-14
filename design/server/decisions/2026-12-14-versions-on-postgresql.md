# Server: compare versions on PostgreSQL with a quicker function, and store no key

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-14 |
| Author | Noah Grant |
| Design | [fields design](../../fields.md#groups-defined-by-fields), [server design](../../server.md#reads-beside-check-ins) |
| Requirements | IOF-318, IOF-319 |

## Decision

A version is still made comparable when it is read, on both databases, and no key is stored. Four things made that slow on PostgreSQL, and each is changed there:

- **`iof_semver_key` is written in PL/pgSQL.** PostgreSQL planned the SQL function again for each value, which took some 0.1 ms. It keeps the plan of this one, which takes some 0.003 ms.
- **The view `group_members` makes each key once.** It made a device's key for each end of a range, and the keys of the condition's own versions again for every device. Those are now made once for a query. The view also reads a device's values as SQLite's does.
- **The queries ask for the groups they name.** PostgreSQL worked out the members of every group with conditions, and then picked those asked about. So one such group slowed every count in its project, with or without a setting for it. Given the names as an array it looks at no other group.
- **The server's connections turn `jit` off.** PostgreSQL takes the view for far more work than it is, and spent up to a second compiling each read of it. A page is counted in many reads.

SQLite compares with the collation `iof_semver` as before. One list of versions, in order, with pre-releases, build metadata, numbers at and over 64 bits and texts that are no version, holds the two databases to one order.

## Measurement

As for [the counts in the flag list](2026-12-14-counts-in-the-flag-list.md): a one-off script on a running `iof-server` built for release, PostgreSQL 17 in a container on the same machine with `fsync` on, 100,000 devices and 50 flags that every device declares, half the devices reporting all 50. A tenth of the devices are in one listed group and half in another. The group with conditions has two, on a field and on the firmware version, and holds 28,534 devices. A fifth of the firmware versions are pre-releases. The change log was empty.

The machine was shared, at a load average from 5 to 14 over 16 threads. The times are medians of 2 reads before and 5 after, with a change before each page so that no count was shared.

| Time of a read, median | Before | After |
|---|---|---|
| The page with counts, listed groups only | 4,030 ms | 3,912 ms |
| The same with the group there, and no setting for it | 55,715 ms | 3,774 ms |
| The same with a setting for the group | 74,036 ms | 4,583 ms |
| A flag's state, listed groups only | 1,259 ms | 1,184 ms |
| The same with a setting for the group | 58,549 ms | 2,356 ms |
| A preview for the listed group of half the devices | 701 ms | 123 ms |
| A preview for the group with conditions | 85,254 ms | 1,189 ms |

What is left is what any condition costs: the members of a group with one condition took 0.6 s to read, on the firmware version or on a field that equals a value.

## Alternatives

**Store a key** beside the firmware version and each field's value. The [fields design](../../fields.md#alternatives-considered) has why not: every writer would have to keep it. It would save the 0.3 s that the keys of 100,000 versions now take, for each condition.

**Store the keys of a condition's versions** in a generated column. As quick as making them once for a query. It lost because a backup and a move copy every column of a table, and nobody can write that one.

**An index on the key.** It finds the devices of one condition, but the view has to work out all or any of a group's conditions for each device, and cannot use it.

**A faster function alone.** With the function and the array of names only, a read of the view on 10,000 devices spent 0.6 s compiling and 0.2 s reading.

## Consequences

A group of conditions still takes longer to read than a list, here some 10 microseconds more for each device, so a preview for one is the slower. The time grows with the fleet and with the number of conditions of the groups asked about, and no longer with the groups nobody asked about.

A list of devices, or a retry, for a caller limited to groups still works out every group's conditions on PostgreSQL.
