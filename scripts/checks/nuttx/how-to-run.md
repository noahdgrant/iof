# The nuttx part

Run it alone: `scripts/check.sh nuttx`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- `arm-none-eabi-gcc` with newlib on `PATH`. CI gets one with `scripts/fetch-arm-toolchain.sh <cache folder> <folder>`, which needs `xz` and prints the folder to add to `PATH`. Without it the sample is not built and the footprint not measured.
- CMake, `make`, a C compiler and OpenSSL 3's headers (`libssl-dev` on Debian and Ubuntu).
- For NuttX's simulator, `git`, `ninja`, `python3` with `pip`, `patch`, a C++ compiler (`g++`) and zlib's headers (`zlib1g-dev` on Debian and Ubuntu). Without `git`, `ninja` or `python3`, the tests on the simulator are not run (`scripts/test-nuttx.sh`); without `pip` or one of the last three, the part fails.
- The network, for NuttX and its libraries.
