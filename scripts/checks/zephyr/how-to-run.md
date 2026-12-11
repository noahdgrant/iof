# The zephyr part

Run it alone: `scripts/check.sh zephyr`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- A Zephyr 4.3 workspace and the Zephyr SDK: [Zephyr workspace](../../../docs/agents/how-to-run.md#zephyr-workspace). `scripts/zephyr-workspace.sh` with no folder makes the workspace where the part finds it with no variable set; `ZEPHYR_BASE`, when set, names another.
- `ninja` and `cmake`.
- A C compiler that builds 32-bit programs, for `native_sim` (`gcc-multilib` on Debian and Ubuntu).
- `qemu-system-arm`, which the Zephyr SDK carries.
- The network, for the FreeRTOS and ThreadX kernels and ST's HAL.

Without a workspace the part passes, checks nothing and says how to make one; in CI it fails. It is slow.
