# The linux-sample part

Run it alone: `scripts/check.sh linux-sample`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- Rust, through rustup.
- CMake, `make`, a C compiler and OpenSSL 3's headers (`libssl-dev` on Debian and Ubuntu).
- `python3`.
- For NuttX's simulator, `git`, `ninja`, `python3` with `pip`, `patch`, a C++ compiler (`g++`) and zlib's headers (`zlib1g-dev` on Debian and Ubuntu). Without `git`, `ninja` or `python3`, that test is not run (`scripts/test-nuttx-serial.sh`).
- The network, for zcbor, NuttX, mbedTLS and the ThreadX kernel.
