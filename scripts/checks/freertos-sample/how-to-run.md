# The freertos-sample part

Run it alone: `scripts/check.sh freertos-sample`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- Rust, through rustup.
- CMake, `make`, a C compiler, OpenSSL 3's headers (`libssl-dev` on Debian and Ubuntu), the `openssl` command and `python3`.
- `mosquitto` on `PATH`, or Docker running. Without either the part runs nothing; in CI it fails.
- The network, for the FreeRTOS kernel, coreMQTT and zcbor.
