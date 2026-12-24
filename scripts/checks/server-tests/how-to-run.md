# The server-tests part

Run it alone: `scripts/check.sh server-tests`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- Rust, through rustup, with the `wasm32-wasip2` target, and a C compiler.
- The network, for crates.

## In shards

CI splits the tests over several runners. `IOF_CHECK_SHARD=2/4` runs the second of four shares, with [cargo-nextest](https://nexte.st), which `scripts/fetch-nextest.sh <folder>` gets. Unset, the part runs plain `cargo test` and needs no nextest.
