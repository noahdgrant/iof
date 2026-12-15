# The rust-agent-sample part

Run it alone: `scripts/check.sh rust-agent-sample`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- Rust, through rustup, and a C compiler.
- The `openssl` command and `python3`.
- `mosquitto` on `PATH`, or Docker running. Without either the part runs nothing; in CI it fails.
