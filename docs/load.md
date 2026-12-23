# Measure your servers under load

<!-- group: Run the server -->

Find how many devices your IoF servers can serve, and how fast a check-in is at that load, with the load harness `iof-load`. It is a fake connector, for the operator: it checks in a simulated fleet, of the size and check-in pattern you give, with `iof-server` copies that are running, and measures them while it does (IOF-248, IOF-249).

Each release runs the same scenario on the same kind of machine and puts the results in its release notes, beside the agent's costs ([release guide](release.md)). Those results hold for that scenario and that machine only. Run the harness with your own fleet's numbers on the machines you will use.

## The scenario

A scenario is a TOML file. Every field is yours to give; the harness sets no default. `server/iof-load/scenarios/release.toml` is the one each release runs.

| Field | Meaning |
|---|---|
| `name` | A name for the results |
| `devices` | How many simulated devices check in |
| `flags` | How many flags each device's firmware declares. The harness turns the first on for every device and disables it during the run, and turns the second on for the share that changes |
| `interval_seconds` | Each device checks in once in each interval, the fleet spread evenly over it |
| `changing_share` | The share of devices, from 0 to 1, that have a flag turned on when the run starts, so they each get a new set |
| `reconnecting_share` | The share of devices, from 0 to 1, that go quiet when the run starts and all come back together after `gap_seconds`, each with a full report, as after an outage |
| `gap_seconds` | How long those devices are quiet |
| `disable_after_seconds` | When in the run the first flag is disabled |
| `duration_seconds` | How long the measured run lasts. It must reach two intervals past the later of `disable_after_seconds` and `gap_seconds`, so every device can get the set that disables the flag |
| `receivers` | `true` to have a webhook endpoint and a plugin receive the fleet's check-in events, `device.first_check_in`, `device.flag_confirmed`, `device.flag_reverted` and `device.set_refused`, as an install that uses them does. The harness serves the endpoint itself and registers it, and grants the events to the plugin you name with `--plugin`. `false` sends no events |
| `overload` | `true` when the scenario offers more check-ins than the servers serve, to find their ceiling: then a check-in refused with 503 is counted but fails nothing, the disable, if refused, is tried again each second until the run ends, a device that went late stops at the run's end instead of making the check-ins it owes, and a device may end the run without the set that disables the flag. `false` makes any of them fail the run |

Before the run, the harness creates a connector key, the flags and a group of the devices that change, and enrols every device: each reports in full and then reports holding the set it got.

## What it measures

- **Check-ins per second** answered during the run, and the check-ins that failed. This is the load the scenario offers: a server that keeps up answers it all. To find how much your servers can take, raise the fleet or shorten the interval until latency grows or check-ins fail.
- **Check-ins refused** with 503: a server offered more than it serves refuses what it cannot serve in time, applying nothing (IOF-409). A refused check-in is counted apart from a failed one, and not among those answered. A device that is refused sends the same report at its next check-in.
- **Check-in latency**, the median, 99th and 99.9th percentile: the time from when a check-in was due to its whole answer. A device checks in again only once its last check-in is answered, so a check-in that came due before then goes late, counts its wait, and is counted among the late ones.
- **Time to disable**: from disabling the flag to the last device's set without it.
- **The servers' CPU time** over the run, and the CPUs it kept busy, for each copy, from Linux's `/proc`.
- **The most memory** each copy held at once.
- **The database's size** at the end: the SQLite file with its journal, or what PostgreSQL gives for the database.
- **The machine's CPU**: how many CPUs anything on the machine kept busy over the run, from `/proc/stat`, and how many the harness did. What the servers did not use of it went to the database, if it runs here, the harness and anything else.
- **What the receivers got**, in a scenario with `receivers`: the deliveries the webhook endpoint received, and on PostgreSQL the events still queued for plugins at the end.
- **PostgreSQL's MultiXacts**, on PostgreSQL: what `pg_stat_slru` counted for each MultiXact cache over the run, and how many sessions were seen waiting on a MultiXact wait event, such as `MultiXactOffsetSLRU` and `MultiXactMemberSLRU`, in `pg_stat_activity`, looked at every 100 ms. Many check-ins at once that take `FOR KEY SHARE` on the same row, a project's, a webhook endpoint's or a plugin's, make a MultiXact for each new set of holders, so these say whether that limits the servers.
- **How a CPU quota held each copy back**, when each runs in a cgroup of its own: from the cgroup's `cpu.stat`, the quota's periods in which the copy had work, those in which it used its whole quota and was throttled, and how long it was throttled.

The results file, JSON, also holds the scenario, how many copies ran on which database, and the machine's CPUs and memory. `scripts/load-table.py <commit> <results>...` prints them as the release notes' table.

## Run it

From a checkout of this repository on Linux, build the server and the harness, then let `scripts/load.sh` start the servers on this machine, run a scenario against them and stop them:

```sh
(cd server && cargo build --release --locked -p iof-server -p iof-load)
# One copy on a SQLite file.
scripts/load.sh server/target/release my-fleet.toml sqlite.json sqlite
# Three copies on one empty PostgreSQL database.
scripts/load.sh server/target/release my-fleet.toml postgres.json postgres postgres://user:password@host/iof_load 3
```

The servers sign with the shared test key in `protocol/vectors`, so never point it at a database you use. On PostgreSQL each copy holds 8 connections for requests (`[postgres] connections`), so 3 × 8 + 6 = 30 connections in all: the database's `max_connections` has to cover that for every copy, beside its reserved connections. The harness runs on the same machine as the servers, which it reads `/proc` of, and takes some of its CPU.

To hold each copy to a share of a CPU, give `--cpu-quota` before the other arguments. Each copy then runs in a systemd scope of its own, `iof-copy-<n>.scope`, with that `CPUQuota`, and the results hold how the quota held it back:

```sh
scripts/load.sh --cpu-quota 50% server/target/release my-fleet.toml postgres.json postgres postgres://user:password@host/iof_load 3
```

To run a scenario with `receivers`, give `--plugin` a plugin component, such as the example plugin of the [plugin guide](plugins.md) built with `cargo build --release --target wasm32-wasip2 -p iof-plugin-example` in `server/plugins`. `scripts/load.sh` installs it in the copies' configuration, on, as `load-receiver`. Every copy it starts has a `[webhooks]` table that allows `http`, so the harness's endpoint on this machine can receive deliveries.

The scopes are your user's systemd manager's. Where there is none, as on a CI runner, add `--uid <user>`: the scopes are made with `sudo systemd-run --scope --uid=<user>` in the system's manager, and each copy runs as that user. `scripts/load.sh` finds each scope's cgroup with `systemctl show -p ControlGroup`, under `/sys/fs/cgroup`, and gives it to the harness.

To run it against servers you started yourself, give `iof-load run` each copy's URL and process ID, an operator key that may create keys, flags and groups, and where the database is:

```sh
iof-load run --scenario my-fleet.toml --operator-key-file operator-key \
  --server http://127.0.0.1:8080 --server-pid 4242 \
  --sqlite /var/lib/iof/iof.db --results results.json
```

Devices are spread over the copies in turn, as behind a load balancer. For a scenario with `receivers`, give `--plugin` the name of a plugin installed and on in the copies, and configure them with a `[webhooks]` table that allows `http`. With PostgreSQL, give `--postgres-url-file` a file holding the database's connection URL in place of `--sqlite`. For copies each in a cgroup of its own, give `--server-cgroup` each copy's cgroup folder, in the order of `--server`. Each copy's rate limit must let the whole fleet through: every simulated device checks in from the harness's address. The harness exits with an error, after writing the results, when a check-in failed, or, unless the scenario sets `overload`, when one was refused or a device had no set without the disabled flag before the run ended.

## Connections on PostgreSQL

Every copy on PostgreSQL opens all its connections as it starts, and a copy that cannot open them all does not start: a database short of connections refuses a copy at its start, not under load. A copy holds 3 × `connections` + 6, where `connections` is `[postgres] connections` in its configuration. The database's `max_connections` has to cover that for every copy, and beside them:

- `superuser_reserved_connections` and `reserved_connections`, which ordinary users cannot take;
- the extra copy of a rolling deploy, which starts before the one it replaces stops;
- CLI commands such as `iof-server backup`, which open connections of their own;
- the new membership connection of a copy that rejoins the cluster, which opens before its old one ends.

## The capacity gate

Each release also checks that copies add check-ins a second (IOF-408). It runs `server/iof-load/scenarios/capacity.toml`, which offers more check-ins than one copy serves, with a webhook endpoint and the example plugin receiving their events, on one PostgreSQL copy and on three, each on an empty database and each copy held to 15% of a CPU (`--cpu-quota 15%`). Each copy serves on one thread, so without the quota one copy, three copies, PostgreSQL and the harness would need more CPUs than the release's runner has. Then `scripts/capacity-gate.py <one copy's results> <three copies' results>` passes only when:

- three copies answered at least 1.5 times as many check-ins a second as one;
- the one copy answered at least half as many as each of the three. Less means it collapsed under what it was offered, which makes three look better;
- neither run answered any check-in but 200 and 503;
- the one copy was throttled in most of its periods, so what it answered is a copy's ceiling;
- the three copies were each held at their quota. Three copies under their quota while PostgreSQL and the harness had CPU to spare fail: something other than CPU, such as a turn they share, limits them.

When PostgreSQL and the harness used what the runner had left beside the copies, the run says nothing about the server. The gate calls that inconclusive, says the runner, not the server, limited the run, and exits 3, which blocks the release as a fail, exit 1, does.
