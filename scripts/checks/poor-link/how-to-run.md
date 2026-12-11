# The poor-link part

Run it alone: `scripts/check.sh poor-link`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- Rust, through rustup, and a C compiler.
- `cargo-deny`.
- The network, for crates.

The tests move each message by hand between the agent core and an `iof-server` on a port of its own, so they depend on no timing and need no Zephyr, board or broker.
