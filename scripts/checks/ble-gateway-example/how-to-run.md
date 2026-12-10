# The ble-gateway-example part

Run it alone: `scripts/check.sh ble-gateway-example`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- Rust, through rustup, and a C compiler.
- `cargo-deny`.
- For the BlueZ radio, `pkg-config` and libdbus's headers (`libdbus-1-dev` on Debian and Ubuntu). Without them, that radio is not built.
