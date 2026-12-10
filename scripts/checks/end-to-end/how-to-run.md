# The end-to-end part

Run it alone: `scripts/check.sh end-to-end`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- `ZEPHYR_BASE`, the `zephyr` folder of a Zephyr 4.3 workspace, `ZEPHYR_SDK_INSTALL_DIR` and the workspace's Python environment: [Zephyr workspace](../../../docs/agents/how-to-run.md#zephyr-workspace). Where `~/zephyr-iof/env.sh` exists, sourcing it sets all three.
- `ninja` and `cmake`.
- A C compiler that builds 32-bit programs, for `native_sim` (`gcc-multilib` on Debian and Ubuntu).
- For `ble`, BabbleSim built in the workspace (`scripts/zephyr-workspace.sh` builds it).
- Rust, through rustup, and `python3`.
- For `lwm2m-1.0` and `lwm2m-1.1`: The JDK release `connectors/lwm2m-leshan/.java-version` names, from any vendor. Another release fails the part, so set `JAVA_HOME` to it and put `$JAVA_HOME/bin` on `PATH`. On Ubuntu it is under `/usr/lib/jvm/`. Also `unzip`, `wget` or `curl`, and the network on the first run, for Maven.
- For `mqtt`, `mosquitto` on `PATH`, or Docker running, which Mosquitto then runs in. Without either, that scenario is not run.

Without `ZEPHYR_BASE` the part passes and runs nothing.

It runs every scenario, which is slow. `IOF_E2E_SCENARIO` runs one, as a shard of CI's End to end job does:

```sh
IOF_E2E_SCENARIO=serial scripts/check.sh end-to-end
```

`scripts/checks/end-to-end/run` lists the scenarios. `IOF_E2E_JOBS` says how many cases run at once; lower it on a busy machine. Each case's logs are kept in `build/end-to-end-logs` (`scripts/end-to-end-lib.sh`).
