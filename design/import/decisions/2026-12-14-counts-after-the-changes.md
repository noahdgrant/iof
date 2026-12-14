# Import: the devices each flag reaches are counted by a request of their own, after the changes

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-14 |
| Author | Noah Grant |
| Design | [import design](../../import.md#the-counts), [web UI design](../../ui.md#import-and-export) |
| Requirements | IOF-320, IOF-276, IOF-266 |

## Decision

`POST /v1/import/preview/counts` takes the file and answers how many devices the import turns each flag on and off for. `iof import --dry-run` and the import dialog always ask for it once they have shown what the dry run answered, so nobody asks for the counts and nobody waits for them to read the changes.

- **The dry run counts no device.** The warning that a flag is closed or reopened had counts of its own, in `effect`. They are gone, and closing and reopening are counted with every other change, in one way and with one look in the dialog.
- **All of the file's changes are applied before anything is counted**, the groups and field values too, so a flag the file does not name is counted when a group it is set for changes.
- **The server keeps nothing between the two requests.** The second one sends the file again, with the dry run's `digest` as `expected`, and is refused with 409 when the file would no longer do what was shown. So any copy of the server can answer it, and nothing is left when nobody comes back for it.
- **The fleet is read in parts of 5,000 devices** on the [connection that only reads](../../server/decisions/2026-12-13-count-beside-check-ins.md). Other reads go in between. A change to the project starts the count over.
- **The dialog only adds the counts.** Its groups say what the file sets and not what that does to devices, so a flag keeps its place, and its heading stays true, when its number turns out to be none. Someone may be reading the list, or have the focus in it. Flags that only their groups reach follow all that was shown.
- **The counts are not in the digest**, since they move with every check-in.
- **`iof` prints one JSON object.** It prints the dry run's members and flushes them, and then `counts` as the last member. They are `null` when the devices were not counted, with the reason on stderr and exit code 0: the dry run did what it was asked, and a script that needs the numbers can tell `null` from none. A count that takes longer than `iof` waits is not made again, since each try would read the whole fleet to the same end.
- **The counts need `devices.read`** beside what the import needs, always, and not only when the file tells of devices. Like the import they are refused to a caller limited to groups or its own flags. The dialog asks for nothing for a person without it, and says that they are not shown.

This supersedes one sentence of [the decision on the dialog](../../ui/decisions/2026-12-14-import-from-the-flag-list.md), that it gives no count of the devices each flag reaches.

## Context

A dry run lists what a file changes in the project and not what that does to the fleet. A percentage, a group's condition and the values that fill the group can all change in one file, so the preview of each flag on its own would be wrong. Counting reads every device, which takes longer the more there are.

## Measurement

Measured with a one-off script against a running `iof-server` built for release, its fleet written straight into the database.

- **Machine:** 16 threads, shared with other builds at a load average between 4 and 9, so compare only large differences.
- **Database:** SQLite on disk, and PostgreSQL 17 in a container on the same machine with `fsync` on.
- **Fleet:** 100,000 devices that each declare all 50 flags, half of them reporting 10 flags confirmed. Ten groups, each by a value of a field every device has. Each flag on for 10% of all devices and for one group.
- **Files:** one that raises one flag to 25%, and one that raises all 50, changes a group's condition and gives 20,000 devices another value of the field (0.9 MB).
- **Check-ins:** one connector, one full report after another for 15 to 20 seconds over 500 devices, beside a caller who counts again as soon as they are answered.

| | SQLite | PostgreSQL |
|---|---|---|
| The changes, one flag | 0.3 s | 0.1 s |
| Their counts | 1.1 s | 1.3 s |
| The changes, 50 flags and 20,000 devices | 0.5 s | 0.3 s |
| Their counts | 5.7 s | 7.6 s |

| Time of a check-in, median / slowest | SQLite | PostgreSQL |
|---|---|---|
| Nothing beside | 10 / 45 ms | 6 / 45 ms |
| Beside counts of one flag | 11 / 55 ms | 6 / 679 ms |
| Beside counts of 50 flags | 10 / 67 ms | 6 / 59 ms |

The 679 ms is one check-in of 2,502, and none of the 3,351 beside the larger count took more than 59 ms. Someone else's preview of a flag took 1.0 s on SQLite and 1.2 s on PostgreSQL alone, and 1.2 s and 1.5 s beside the counts of 50 flags, which it does not wait for.

PostgreSQL first took 6.9 s for one flag and 13.3 s for 50, for two reasons that the counts of the flag list and the preview of a flag shared. It tried every group's conditions on every device before it looked at which groups were asked for, so the groups are now given as an array, which it takes into the view. And it compiled the first queries of each connection, which took longer than running them, so the connection that only reads no longer does. The preview of closing one flag went from 7.1 s to 1.2 s.

## Alternatives

**Counts in the dry run's answer.** One request and one moment. It lost because reading the changes would wait for the whole fleet, and on a large one a request timeout would take the changes with it.

**An answer in two parts, the changes and then the counts, on one connection.** The file is sent once. It lost because a proxy can hold an answer until it is whole, the OpenAPI document can't describe it, so neither can a client made from it or an MCP tool, and a failure after the first part has no status to say so.

**A count that runs on the server and is asked for by its ID.** The file is sent once and progress could be shown. It lost because the server would hold files and answers for callers who may never return, and several copies of the server would have to share them.

**`iof` asks only with a flag such as `--counts`.** A script that has no use for the counts would save the fleet's reading. It lost because the person who most needs them is the one who does not know to ask.

**An exit code of its own when the devices were not counted.** It lost because a script that checks whether a file is valid would fail on a file that is.

## Consequences

The file crosses the network once more. A script that reads `iof import --dry-run` waits for the counts, as it reads the whole object.

A count of a project that changes more often than a count takes never ends by itself: the request's timeout ends it, and the answer is that the devices were not counted.
