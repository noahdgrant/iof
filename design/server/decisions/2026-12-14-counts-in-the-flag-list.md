# Server: count the flags of a page in one pass, and share the count

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-14 |
| Author | Noah Grant |
| Design | [server design](../../server.md#a-flags-state-across-devices) |
| Requirements | IOF-318, IOF-319 |

## Decision

`GET /v1/flags?counts=true` answers, for each flag of the page, the counts `GET /v1/flags/{name}/status` has. No count is stored. Every flag of every list also has `last_change`, its latest entry in the change log, for a caller who may read the log. A change a decision hook refused changed nothing, so its entry is left out. An import is the last change of each flag it changed, and of its detail, which can hold a whole fleet's settings, the list has only the flag.

- **Counts are asked for.** Without `counts` the list reads nothing of the fleet and is answered at once. The web application asks for both, and shows the flags before their bars. `rollouts`, how many devices a percentage takes in, reads every device too, so in the list it comes only with the counts.
- **One pass counts the whole page.** The devices, their groups and their settings are read once for all its flags. The database joins what each device reports into one text, since a row for each device and flag takes many times as long to read. What devices have in common, such as a firmware version with the flags it declares, is worked out once.
- **The pass goes 5,000 devices at a time, each slice a read of its own**, on the connection for [reads beside check-ins](2026-12-13-count-beside-check-ins.md). That connection serves one read at a time, so a preview in someone's confirmation waits for one slice and not for the page. A flag's own status is still counted in one moment.
- **Callers with the same reach share a count** of the same flags. It is kept in memory for four times as long as it took to make, so each page is counted for at most a fifth of the time however many have it open. A new entry in the change log ends it at once.
- **An index finds the entries about a flag** in the change log, which the last change and a flag's history ask for. An import's one entry names every flag it changed and can be as large as the fleet, so those names are also kept in a small table, `change_log_flags`, and the entry is not read.
- **The view `group_members` looks a device's values up by the device**, so that a slice reads those of its own devices. On SQLite each slice first read the values of the whole project.
- **`turning_off` is counted too**, here and in a flag's status: devices the flag is now off for that last reported it on trial or confirmed. The states are what devices last reported and `on_for` is what the rules say now, so without it a flag just disabled reads as on for no device under a bar that is full.

## Measurement

The load harness of IOF-248 is not built yet, so this was measured with a one-off script on a running `iof-server`, built for release.

- **Machine:** 16 threads, shared with other builds at a load average from 16 to 59, so read the times as high ones and compare only large differences.
- **Database:** SQLite on disk, and PostgreSQL 17 in a container on the same machine with `fsync` on.
- **Fleet:** 100,000 devices and 50 flags, each declared by every device. Half the devices report all 50, which is 2,500,000 reported states. A tenth of the devices are in one group and half in another. A fifth of the flags have a percentage, and two fifths a setting for a group. The change log has 200,000 entries.
- **Check-ins:** one connector, one check-in after another for 20 seconds. Beside them, callers who each ask for the page of 50 again as soon as they are answered. A change before each count keeps it from being shared, but in the last row.

| Time of a check-in, median / slowest | SQLite | PostgreSQL |
|---|---|---|
| Nothing beside | 23 / 246 ms | 12 / 885 ms |
| Beside one caller reading the page without counts | 28 / 276 ms | 19 / 380 ms |
| Beside one caller counting the page | 26 / 208 ms | 12 / 696 ms |
| Beside one caller counting the page and one previewing | 24 / 63 ms | 10 / 128 ms |
| Beside twenty callers sharing a count | 89 / 168 ms | 225 / 956 ms |

In the last row the check-ins wait for the twenty callers' short turns, for who they are and what flags the page has, and not for a count. Each asked again at once, about 11 times a second on SQLite and 3 on PostgreSQL, where a page that is open asks every `refresh_seconds`.

| Time of a read, median / slowest | SQLite | PostgreSQL |
|---|---|---|
| The page without counts, beside check-ins | 28 / 277 ms | 19 / 384 ms |
| The page with counts, not shared | 3,856 / 3,998 ms | 8,474 / 10,438 ms |
| The same for a caller limited to a tenth of the devices | 3,155 / 3,339 ms | 7,879 / 8,069 ms |
| A preview | 204 / 262 ms | 114 / 157 ms |
| A preview while the page is counted again and again | 334 / 491 ms | 263 / 624 ms |

The server held at most 46 MB.

Imports and groups defined by conditions were measured later, on the same fleet and a quieter machine, with the median of 20 reads of the page without counts and 5 of the others. The group has two conditions, on a field and on the firmware version, and one flag of the page has a setting for it. "Before" read each import's entry, and the view as it was.

| Time of a read, median | SQLite, before | SQLite | PostgreSQL, before | PostgreSQL |
|---|---|---|---|---|
| The page without counts, no import in the log | 2 ms | 3 ms | 7 ms | 8 ms |
| The same with 100 imports of 5,000 changes each | 115 ms | 2 ms | 646 ms | 22 ms |
| The page with counts, listed groups only | 2,315 ms | 2,368 ms | 3,709 ms | 3,152 ms |
| The same with the group of two conditions | 6,305 ms | 2,830 ms | 31,757 ms | 27,272 ms |
| The state of the flag set for that group | 4,962 ms | 1,435 ms | not measured | 30,367 ms |

A check-in took 12 ms on SQLite and 6 to 8 ms on PostgreSQL throughout, with nothing beside it.

PostgreSQL already read only the devices of a slice. Nearly all its time with the group goes to `iof_semver_key`, which takes some 0.1 ms to make one version comparable, and is the same for every read of a group with a condition on a version.

## Alternatives

**Always answer the counts with the list.** One call less. It lost because the flags would wait for their bars, and every script that lists flags for the count of a fleet it does not ask about.

**Count each flag of the page with the status route.** Nothing new to build. At one to two seconds a flag, a page of 50 takes a minute or more.

**A second connection that reads**, one for pages and one for the rest. A preview would wait for nothing. It lost because SQLite's write-ahead log can be emptied only while nobody reads, which two connections that take turns at it may never allow, and because a second thread could be kept busy.

**Keep a count for a fixed time**, such as `refresh_seconds`. It lost because a small fleet, which is counted in milliseconds, would be shown old counts for nothing, and a large one could still be counted all the time.

**Store the counts**, or the time of the last change with the flag. The [decision before this](2026-12-13-count-beside-check-ins.md) has why counts are not stored. The time would be a second copy of what the log holds, and the index answers as fast.

## Consequences

A page is counted over several moments. Each device is counted once and whole, but a change made during a count can be in it for some devices and not for others, until the next one. A count asked for after the change is made anew.

A device's report shows once a kept count has run out and the page reads again. On the measured fleet a count is kept for some 15 seconds on SQLite and 35 on PostgreSQL, and on a small one for next to no time.

On PostgreSQL a condition on a version makes a count of a large fleet take many times as long, until comparing versions there is made quicker.

The time still grows with the fleet. A count that takes longer than `request_timeout_seconds` is never answered, and the list then has no bars. Each copy of the server keeps its own counts.
