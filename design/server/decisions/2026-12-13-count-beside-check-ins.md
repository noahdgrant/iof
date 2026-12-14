# Server: count devices beside check-ins, on a connection that only reads

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-13 |
| Author | Noah Grant |
| Design | [server design](../../server.md#reads-beside-check-ins) |
| Requirements | IOF-319, IOF-320 |

## Decision

`GET /v1/flags/{name}/status` and `POST /v1/flags/{name}/preview` read through a second database connection, which can only read and takes no turn of the database. Each read is one transaction, so it counts one moment. The counts are still made on each read and none is stored, as [decided before](2026-12-12-count-flag-status-on-read.md).

- **One such connection for each copy of the server.** Counts asked for at once wait for each other, and never for a check-in or a check-in for them.
- **The work is done off the thread that serves requests**, which is one thread. Resolving the flag for a whole fleet there would hold up check-ins even with the database free.
- **A count stops when nobody waits for it**, as after `request_timeout_seconds`.
- **A SQLite file keeps a write-ahead log.** Without one, SQLite finishes a change only when every read has ended. `iof-server` turns it on as it migrates, and refuses to start where the file system cannot hold one.
- **A count empties the log first when it is long**, past the 1,000 pages (4 MB) at which SQLite itself writes it back. SQLite uses the log's space again only when a change finds nobody reading from it, which counts that follow each other may never allow, and a full disk stops check-ins. Most of the writing back is done while changes go on, the rest holds them up briefly, and where a backup is reading the log is left for the next count.
- **On PostgreSQL the connection does not take the lock** by which copies [take the database in turn](2026-12-09-postgresql-and-several-copies.md), and its transactions are `REPEATABLE READ, READ ONLY`.

The authentication before a count still takes a turn, which is short.

`iof-server restore` no longer refuses when a `-wal` or `-journal` file is beside the database. A stopped server now always leaves a `-wal`, so the restore first rolls it into the old database. It refuses only when that fails, as on a damaged database, and then says to move the old files away.

It also takes a plain copy of a stopped server's files: what the `-wal` file beside the copy holds is restored with it. Without that a kill still in the log would be lost, and its flag turned on again.

## Context

The earlier decision left a check-in that arrives during a count waiting for it, and said a later one could store the counts if the wait mattered. A flag's page left open counts again every `refresh_seconds`, and the flag list is to show the counts of every flag on a page.

## Measurement

The load harness of IOF-248 is not built yet, so this was measured with a one-off script: a fleet written straight into the database of a running `iof-server`, built for release, before and after this change.

- **Machine:** 16 threads, shared with other builds at a load average between 7 and 19, so read the times as high ones and compare only large differences.
- **Database:** SQLite on disk, and PostgreSQL 17 in a container on the same machine with `fsync` on.
- **Fleet:** 100,000 devices and 10 flags, each declared by every device. A tenth of the devices in one group, and half of them reporting all 10 flags confirmed. The measured flag on for 50% of all devices and on for the group.
- **Check-ins:** one connector, one check-in after another for 25 seconds, over 500 devices that already have their set. Beside them, one or four callers who reach every device each read again as soon as they are answered. The preview is of a percentage for all devices.

| Time of a check-in, median / slowest | SQLite before | SQLite after | PostgreSQL before | PostgreSQL after |
|---|---|---|---|---|
| No reads | 57 / 82 ms | 20 / 50 ms | 6 / 98 ms | 4 / 32 ms |
| Beside one caller reading the status | 1,004 / 1,288 ms | 15 / 31 ms | 2,195 / 2,314 ms | 4 / 15 ms |
| Beside one caller previewing | 247 / 543 ms | 19 / 179 ms | 58 / 122 ms | 4 / 13 ms |
| Beside four callers reading the status | 3,767 / 4,324 ms | 17 / 89 ms | 4,551 / 8,465 ms | 4 / 17 ms |

| Time of a read, median | SQLite before | SQLite after | PostgreSQL before | PostgreSQL after |
|---|---|---|---|---|
| Status, one caller | 1,011 ms | 981 ms | 2,188 ms | 1,116 ms |
| Preview, one caller | 246 ms | 192 ms | 58 ms | 51 ms |
| Status, each of four callers | 3,843 ms | 5,431 ms | 4,967 ms | 4,874 ms |

A check-in on SQLite with no reads is faster because a write-ahead log takes fewer waits for the disk.

**Emptying the log** was measured apart, on SQLite with the same fleet and four callers reading the status, in three rounds of 50 seconds with and without it, one after the other:

| | Not emptied | Emptied |
|---|---|---|
| Longest the log got | 10.1, 10.8 and 12.5 MB, growing with time | 5.0, 4.7 and 5.5 MB |
| Time of a check-in, median | 20, 19 and 17 ms | 19, 19 and 17 ms |
| Slowest check-in | 854, 74 and 254 ms | 264, 140 and 124 ms |

The slowest are the shared machine's disk more than either way of working: in an earlier 60 seconds single check-ins took 1.5 s with nothing emptied and no reads, and 2.7 s with the log emptied beside four callers.

## What the flag list can build on this

The list is to show, for each flag of a page, its device counts, counting for a caller limited to groups only the devices it reaches. That can be one more read of this kind:

- **Nothing it does makes check-ins wait**, however many flags and devices it counts, so the cost left is the time until the counts show.
- **Count the page in one pass, not a flag at a time.** At about a second a flag, a page of 50 would take most of a minute. Every flag's count reads the same devices and groups, which one pass reads once, and the database can add up the reported states of all flags: grouping the fleet's 500,000 reported states by flag took about 50 ms on PostgreSQL and 300 ms on SQLite. Only what the flag is on for needs resolving device by device.
- **Answer the page before its counts are ready**, since a list should not wait for its bars.
- **Share a count between callers with the same reach.** Reads take turns, so many open lists would queue. An answer kept in memory for as long as a page waits between reads serves them all, and needs no table.

## Alternatives

**Keep the counts up to date in the database.** A read would be cheap, for the flag list above all. It lost because it puts the work in the changes, which do take turns: a kill, a percentage or a group's match would rewrite a row for each device while every check-in waits. Totals alone are not enough either, since groups overlap and a caller limited to groups needs the devices behind them. The earlier decision has what else is against it.

**Read in short batches on the one connection, letting check-ins in between.** It needs no second connection and no write-ahead log. It lost because the batches are of different moments, so a device can be counted in none of the states or the wrong one, and check-ins still wait for a batch.

**Several connections for counts.** Several callers would be answered sooner. It lost for now because each count keeps a thread busy, and with one the counts can never take more than one from the rest of the machine.

**Count from a copy of the database, such as a PostgreSQL replica.** It lost because it is another thing for the operator to run, and SQLite has none.

## Consequences

The time of a count still grows with the fleet, and counts asked for at once queue.

The database of a SQLite install is the file and, beside it, its `-wal` and `-shm` files. A copy of the file alone can miss the latest changes, and a restore cannot tell; `iof-server backup` writes a whole one in a single file, as before. A write-ahead log needs a disk of the machine itself, not a network file system. While a count or a backup runs, the log grows by what is written meanwhile, and the next count empties it.

Each copy of the server holds one more connection to PostgreSQL once it has counted. A long count also keeps PostgreSQL from clearing away rows replaced since it began, until it ends.
