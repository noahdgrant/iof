# The nuttx-sample part

Run it alone: `scripts/check.sh nuttx-sample`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- `arm-none-eabi-gcc` with newlib on `PATH`. CI gets one with `scripts/fetch-arm-toolchain.sh <cache folder> <folder>`, which prints the folder to add to `PATH`.
- `git`, `cmake`, `ninja`, `make`, `patch`, a C compiler for this machine and `python3` with `pip`.
- For the signature check timed on NuttX's simulator, a C++ compiler (`g++`) and zlib's headers (`zlib1g-dev` on Debian and Ubuntu).
- `xz`, to unpack the Arm compiler that script fetches.
- The network, for NuttX and its libraries.

Without `arm-none-eabi-gcc` the part passes and builds nothing.
