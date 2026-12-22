# The load part

Run it alone: `scripts/check.sh load`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

It builds `iof-server` and the load harness, `iof-load`, and runs the small scenarios in `server/iof-load/scenarios` through `scripts/load.sh`: one against a server on SQLite, the other against three copies on one PostgreSQL database. Each run takes some seconds of check-ins. `scripts/test-load-table.sh` alone checks the release notes' section, and `scripts/test-capacity-gate.sh` the release's capacity gate on sample results; each needs only `python3`.

## Needs

- Rust, through rustup, and a C compiler.
- `python3` 3.11 or later, for `tomllib`.
- Docker, running, which the part starts PostgreSQL in. Without Docker it runs the SQLite fleet only, and the pass does not count; in CI it fails.
- Linux, whose `/proc` the harness reads each server copy's CPU time and memory from.
- The network, for crates and the PostgreSQL image.
