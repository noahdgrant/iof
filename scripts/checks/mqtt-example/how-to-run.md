# The mqtt-example part

Run it alone: `scripts/check.sh mqtt-example`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- Rust, through rustup, and a C compiler.
- `cargo-deny`.
- Docker running, for the tests against a Mosquitto broker. Without it they are not run. A `mosquitto` on `PATH` does not serve here.
