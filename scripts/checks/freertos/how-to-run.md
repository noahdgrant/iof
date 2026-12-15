# The freertos part

Run it alone: `scripts/check.sh freertos`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- CMake, `make`, a C compiler and OpenSSL 3's headers (`libssl-dev` on Debian and Ubuntu).
- The Zephyr SDK's Arm compiler and QEMU, which the published footprint is measured with, and `ninja`: an SDK installed where Zephyr looks for it, or `ZEPHYR_SDK_INSTALL_DIR`. CI gets them with `scripts/fetch-zephyr-sdk.sh <folder>`, which needs `xz` and neither Zephyr nor its workspace. Without them no firmware is built and no footprint measured; in CI the part fails.
- `python3`.
- The network, for the FreeRTOS kernel, zcbor, Mbed TLS and ST's HAL.
