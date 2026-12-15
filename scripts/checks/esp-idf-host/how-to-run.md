# The esp-idf-host part

Run it alone: `scripts/check.sh esp-idf-host`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- CMake, `make`, a C compiler and OpenSSL 3's headers (`libssl-dev` on Debian and Ubuntu).
- The network, for the FreeRTOS kernel and zcbor.
