# The earlier-connectors part

Run it alone: `scripts/check.sh earlier-connectors`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- Rust, through rustup, and a C compiler.
- `cddl`.
- `python3`, which the releases' conformance tests run the Python connectors with.
- The release tags: `git fetch --tags`.
- Docker running, for the releases' MQTT tests. Without it they are not run.

`IOF_EARLIER_CONNECTORS_CHECKED_ELSEWHERE`, set to the name of what runs them, leaves the releases' tests out; CI's Connectors (Rust and Python) job sets it.
