# The baremetal-sample part

Run it alone: `scripts/check.sh baremetal-sample`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- Rust, through rustup.
- CMake, `make`, a C compiler and OpenSSL 3's headers (`libssl-dev` on Debian and Ubuntu).
- `python3`, and the `openssl` command.
- `mosquitto` on `PATH`, or Docker running. Without either the sample is not run; in CI that fails.
- The network, for coreMQTT and zcbor.
