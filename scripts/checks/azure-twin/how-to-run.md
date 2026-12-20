# The azure-twin part

Run it alone: `scripts/check.sh azure-twin`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- Rust, through rustup, and a C compiler.
- `cargo-deny`.
- Docker running, for the programs' test against a Mosquitto broker. Without it that test is not run. A `mosquitto` on `PATH` does not serve here.

No Azure account: the tests never touch one (IOF-141). `connectors/azure-twin/scripts/try-against-azure.sh` is for a person with a test hub of their own, and no part runs it.
