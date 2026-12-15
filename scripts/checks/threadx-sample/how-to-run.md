# The threadx-sample part

Run it alone: `scripts/check.sh threadx-sample`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- Rust, through rustup.
- CMake, `make`, a C compiler and OpenSSL 3's headers (`libssl-dev` on Debian and Ubuntu).
- `python3`, and the `openssl` command for the MQTT sample.
- For the MQTT sample, `mosquitto` on `PATH`, or Docker running. Without either it is not run; in CI that fails.
- The network, for the ThreadX kernel, coreMQTT and zcbor.
