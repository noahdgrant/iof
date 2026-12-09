# The zephyr part

Run it alone: `scripts/check.sh zephyr`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- `ZEPHYR_BASE`, the `zephyr` folder of a Zephyr 4.3 workspace, `ZEPHYR_SDK_INSTALL_DIR` and the workspace's Python environment: [Zephyr workspace](../../../docs/agents/how-to-run.md#zephyr-workspace). Where `~/zephyr-iof/env.sh` exists, sourcing it sets all three.
- `ninja` and `cmake`.
- A C compiler that builds 32-bit programs, for `native_sim` (`gcc-multilib` on Debian and Ubuntu).
- The network, for the FreeRTOS and ThreadX kernels and ST's HAL.

Without `ZEPHYR_BASE` the part passes and checks nothing. It is slow.
