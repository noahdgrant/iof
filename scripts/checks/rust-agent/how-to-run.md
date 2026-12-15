# The rust-agent part

Run it alone: `scripts/check.sh rust-agent`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- Rust, through rustup, and a C compiler.
- `cargo-deny`.
- libclang with its headers, for bindgen (`libclang-dev` on Debian and Ubuntu; the library alone is not enough).
- For the Embassy samples and the crash test firmware, `arm-none-eabi-gcc` with newlib on `PATH`. CI gets one with `scripts/fetch-arm-toolchain.sh <cache folder> <folder>`, which prints the folder to add to `PATH` and needs `xz`. Without the compiler neither is built. The check sets `IOF_OPERATOR_KEY` to the test key, and the MQTT sample's `IOF_BROKER` and `IOF_TOPIC_ROOT`, itself.
