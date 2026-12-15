# The nuttx-sample part

Run it alone: `scripts/check.sh nuttx-sample`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- Rust, through rustup.
- CMake, `make` and a C compiler.
- For NuttX's simulator, `git`, `ninja`, `python3` with `pip`, `patch`, a C++ compiler (`g++`) and zlib's headers (`zlib1g-dev` on Debian and Ubuntu). Without `git`, `ninja` or `python3`, the part runs nothing (`scripts/test-nuttx-serial.sh`).
- The network, for NuttX, mbedTLS and zcbor.
