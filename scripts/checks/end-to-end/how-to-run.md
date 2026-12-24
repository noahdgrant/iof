# The end-to-end part

Run it alone: `scripts/check.sh end-to-end`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- A Zephyr 4.3 workspace and the Zephyr SDK: [Zephyr workspace](../../../docs/agents/how-to-run.md#zephyr-workspace). `scripts/zephyr-workspace.sh` with no folder makes the workspace where the part finds it with no variable set; `ZEPHYR_BASE`, when set, names another.
- `ninja` and `cmake`.
- A C compiler that builds 32-bit programs, for `native_sim` (`gcc-multilib` on Debian and Ubuntu).
- For `ble`, BabbleSim built in the workspace (`scripts/zephyr-workspace.sh` builds it).
- Rust, through rustup, and `python3`.
- For `lwm2m-1.0` and `lwm2m-1.1`: the JDK release `connectors/lwm2m-leshan/.java-version` names, from any vendor, installed anywhere usual: [The JDK](../../../docs/agents/how-to-run.md#the-jdk). Also `unzip`, `python3`, and the network on the first run, for Maven.
- For `mqtt`, `mosquitto` on `PATH`, or Docker running, which Mosquitto then runs in. Without either, that scenario is not run.

Without a workspace the part passes, runs nothing and says how to make one; in CI it fails.

It runs every scenario, which is slow. `IOF_E2E_SCENARIO` runs those it names, separated by spaces, as a shard of CI's End to end job does:

```sh
IOF_E2E_SCENARIO=serial scripts/check.sh end-to-end
```

`scripts/checks/end-to-end/run` lists the scenarios. `IOF_E2E_JOBS` says how many cases run at once; lower it on a busy machine. Each case's logs are kept in `build/end-to-end-logs` (`scripts/end-to-end-lib.sh`).
