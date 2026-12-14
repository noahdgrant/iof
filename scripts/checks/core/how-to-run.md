# The core part

Run it alone: `scripts/check.sh core`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

It runs the tests of the core and of the layers no platform owns. A platform's own tests are in the part named for it.

## Needs

- CMake, `make`, a C compiler, OpenSSL 3's headers (`libssl-dev` on Debian and Ubuntu), and `python3`, whose web server stands in for a download site in the test of `agent/download.cmake`.
- The network, for zcbor, Mbed TLS and the FreeRTOS and ThreadX kernels.
- `scripts/test-footprint.sh writes` needs `ninja` and `python3`.
