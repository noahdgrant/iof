# The core part

Run it alone: `scripts/check.sh core`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- CMake, `make`, a C compiler and OpenSSL 3's headers (`libssl-dev` on Debian and Ubuntu).
- The network, for zcbor, NuttX and mbedTLS.
- For the tests on NuttX's simulator, `git`, `ninja`, `python3` with `pip`, `patch`, a C++ compiler (`g++`) and zlib's headers (`zlib1g-dev`). Without `git`, `ninja` or `python3`, those tests are not run (`scripts/test-nuttx.sh`); without `pip` or one of the last three, the part fails.
