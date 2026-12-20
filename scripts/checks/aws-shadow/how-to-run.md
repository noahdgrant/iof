# The aws-shadow part

Run it alone: `scripts/check.sh aws-shadow`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- Rust, through rustup, and a C compiler.
- `cargo-deny`.
- Docker running, for the tests against a Mosquitto broker and the stand-in for the shadow service. Without it they are not run. A `mosquitto` on `PATH` does not serve here.

No AWS account: the tests never touch one. `connectors/aws-shadow/scripts/try-against-aws.sh` is for a person with a test account of their own, and no part runs it.
