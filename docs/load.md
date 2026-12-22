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

Before the run, the harness creates a connector key, the flags and a group of the devices that change, and enrols every device: each reports in full and then reports holding the set it got.

## What it measures

- **Check-ins per second** answered during the run, and the check-ins that failed. This is the load the scenario offers: a server that keeps up answers it all. To find how much your servers can take, raise the fleet or shorten the interval until latency grows or check-ins fail.
- **Check-in latency**, the median, 99th and 99.9th percentile: the time from when a check-in was due to its whole answer. A device checks in again only once its last check-in is answered, so a check-in that came due before then goes late, counts its wait, and is counted among the late ones.
- **Time to disable**: from disabling the flag to the last device's set without it.
- **The servers' CPU time** over the run, and the CPUs it kept busy, for each copy, from Linux's `/proc`.
- **The most memory** each copy held at once.
- **The database's size** at the end: the SQLite file with its journal, or what PostgreSQL gives for the database.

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

To run it against servers you started yourself, give `iof-load run` each copy's URL and process ID, an operator key that may create keys, flags and groups, and where the database is:

```sh
iof-load run --scenario my-fleet.toml --operator-key-file operator-key \
  --server http://127.0.0.1:8080 --server-pid 4242 \
  --sqlite /var/lib/iof/iof.db --results results.json
```

Devices are spread over the copies in turn, as behind a load balancer. With PostgreSQL, give `--postgres-url-file` a file holding the database's connection URL in place of `--sqlite`. Each copy's rate limit must let the whole fleet through: every simulated device checks in from the harness's address. The harness exits with an error, after writing the results, when a check-in failed or a device had no set without the disabled flag before the run ended.
