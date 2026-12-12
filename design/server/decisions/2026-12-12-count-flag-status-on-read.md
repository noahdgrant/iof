# Server: count a flag's state across devices on each read

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-12 |
| Author | Noah Grant |
| Design | [server design](../../server.md) |
| Requirements | IOF-319 |

## Decision

`GET /v1/flags/{name}/status` counts when it is read: it resolves the flag for each device the caller reaches and compares that with what the device last reported. No count is stored.

A device is **not yet reporting** when the flag resolves to on for it and its last report has the flag neither on trial, confirmed nor reverted. A device that reports a revert counts as reverted, also once it has been retried and the flag is on for it again, so no device is counted in two of those states.

## Context

Counting what has not yet reported takes resolving the flag for each device, which the [web UI design](../../ui.md) left open until it was measured.

## Measurement

The load harness of IOF-248 is not built yet, so this was measured with a one-off script that wrote a fleet straight into the database and timed the route of a running `iof-server`, built for release.

- **Machine:** an 11th Gen Intel Core i9-11900H, 16 threads, shared with other builds: its load average was between 12 and 27, so read the times as high ones.
- **Database:** SQLite, and PostgreSQL 17 on the same machine with `fsync` off.
- **Fleet:** 10 flags, each declared by every device. A tenth of the devices in one group, and half of them reporting all 10 flags confirmed. The measured flag on for 50% of all devices and on for the group.
- **Time:** the median of 15 reads by a caller who reaches every device.

| Devices | SQLite | PostgreSQL |
|---|---|---|
| 1,000 | 28 ms | 36 ms |
| 10,000 | 206 ms | 253 ms |
| 100,000 | 1.9 s | 1.6 s |

A caller limited to the group of a tenth waited about as long: 1.9 s on SQLite and 2.1 s on PostgreSQL with 100,000 devices.

## Alternatives

**Keep a row for each flag and device up to date.** A read would then only add up rows. It lost because whatever changes how a flag resolves would have to rewrite those rows in its own transaction: a report, a setting, a percentage, a kill and its lift, limits, a retry, a group's devices, a group's match and a device's fields. A kill, which must not wait, would write a row for every device, and a path that forgot would leave a count wrong until something else wrote it.

## Consequences

The time of a read grows with the number of devices, and IoF sets no maximum on them. A server serves every request through one database connection, and on PostgreSQL the copies of the server also take the database in turn ([PostgreSQL decision](2026-12-09-postgresql-and-several-copies.md)), so on both databases a check-in that arrives during a read waits for it, and a page that is kept open reads again every `refresh_seconds`. An operator of a large fleet can raise `refresh_seconds`. If the wait matters, a later decision can store the counts behind the same route.
