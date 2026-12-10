# How to run

How to run and verify the repository. Read by `ns-verify`.

## Run the check parts

Each part of the checks says what it needs and how to run it alone in `scripts/checks/<part>/how-to-run.md`. A part without that file fails the checks. `scripts/check.sh --list` names the parts, and the **Checks** entry in [AGENTS.md](../../AGENTS.md) says how a run goes. These hold for every part:

- `scripts/check.sh <part>...` runs only the parts named. Every run first runs `scripts/test-changed-parts.sh` and `scripts/check-ci-installs.py`, which need `git` and `python3`. The run itself needs bash, `flock` and the usual GNU tools.
- **A file with no pattern**: the `docs` part fails on a file of the working tree, untracked ones included, that no part's `paths`, sample's `check-paths` or `scripts/checks/shared-paths.txt` matches, and names it. `scripts/changed-parts.sh --unlisted` runs that check alone.
- **`IOF_CHECK_SKIP`**, a space-separated list of parts, leaves those parts to CI, even one named on the command line: the run says `left to CI` and passes. So a `passed` run may not have run the part you changed. To run a skipped part, unset it for that run: `IOF_CHECK_SKIP= scripts/check.sh lwm2m-leshan`. CI refuses the variable.
- **A missing tool**: some parts, or some of their checks, are skipped on a machine without a tool, and say so; read the log for it. Others fail. With `CI` set, they all fail.
- **Downloads** try again after a failure that can pass (a dropped connection, a timeout, a 429 or a 5xx), and never after a 404 or a wrong checksum. `scripts/check.sh` exports the retry settings of cargo, pip and rustup in `scripts/network-retries.env`. A script that downloads with a tool that has no such setting, such as git, west or docker, runs it through `scripts/retry.sh`; a CMake build declares an archive with `iof_fetch_declare` from `agent/download.cmake`, not `FetchContent_Declare`; a single file with a known checksum comes through `scripts/fetch-pinned.py`.
- **Rust**: [rustup](https://rustup.rs), which takes the toolchain each workspace's `rust-toolchain.toml` pins. `scripts/check.sh` adds Cargo's `bin` folder to `PATH`. Cargo also needs a C compiler to link with and to build some crates (`build-essential` on Debian and Ubuntu), and the network for crates on a first build.
- **`cddl` and `cargo-deny`**: `cargo install <tool> --version <version> --locked`, at the version `.github/workflows/check.yml` installs.

No part needs a board. The [hardware tests](../hardware-tests.md) are not parts: each is a script that takes the Raspberry Pi's `ssh` destination as its first argument. The scripts read no variable for it. Where the machine's environment sets `IOF_RIG` to that destination, pass it: `scripts/test-board.sh "$IOF_RIG"`.

## Build and run the change

Most of the code is not written yet, so a unit usually changes documents or adds the first code for a part. When the code exists:

- **Server and tool**: build and test with `cargo` from the server's folder. Run the server against a throwaway SQLite file and a key file made for the test, and call it the way an operator or a connector would, with the `iof` tool or `curl`. A signing service is faked by a small local program.
- **Server image and release binaries**: `docker build -t iof-server .` builds the image; the `Dockerfile` says how to run it. `scripts/release-build.sh <version>` packs the static binaries for this machine's architecture into `dist/`, as `.github/workflows/release.yml` does on a version tag. Do not push a tag or an image to see a change working.
- **Agent core**: `scripts/check.sh` already runs a plain CMake build and test on Linux (`cmake -S agent -B <dir>`), with the Linux test platform. The platform can cut power at any storage write and force a crash, so use it to show that a set applies whole or not at all and that the right flags revert.
- **Rust bindings to the agent core**: `scripts/check.sh rust-agent` runs the tests of the workspace in `agent/rust` (they need libclang for bindgen) and, with `arm-none-eabi-gcc` on `PATH`, builds the Embassy sample (`samples/embassy/serial`) and the crash test firmware (`tests/board-crash-embassy`) for `thumbv7em-none-eabihf`. The sample's build needs `IOF_OPERATOR_KEY`, a public key file, which the check sets to the test key. Neither runs on a board there: `scripts/test-board-embassy.sh` runs the sample and `scripts/test-board-crashes.sh` the crash firmware on the kit (`docs/hardware-tests.md`).
- **Zephyr package**: set `ZEPHYR_BASE` and run `scripts/check.sh` (or `scripts/check-zephyr.sh` alone). It runs the tests in `agent/ports/zephyr/tests` on `native_sim` through the Zephyr platform layer. The workspace lives outside this repository; see "Zephyr workspace" below.
- **Agent flash and RAM**: `scripts/footprint.sh` prints the Markdown section `.github/workflows/release.yml` adds to the release notes on a version tag (IOF-100): the application in `tests/footprint` built for `mps2/an385`, an emulated Cortex-M3, without the agent and with it at two example slot sizes. `scripts/footprint.sh <board> [<configuration file>]` measures another board that has an overlay in `tests/footprint/boards`, with the file added to every build, such as `scripts/footprint.sh stm32l476g_disco tests/signing-time/p256m.conf`. It needs a Zephyr workspace.
- **Leshan connector**: `scripts/check.sh` builds and tests it with `connectors/lwm2m-leshan/mvnw verify`, which needs the JDK release `connectors/lwm2m-leshan/.java-version` names (from any vendor; the check refuses another, so point `JAVA_HOME` at it) and network access on its first run to fetch Maven and the dependencies. Its tests run a real Leshan server between Leshan clients registered on LwM2M 1.0 and 1.1 and a fake IoF over HTTP.
- **End to end**: `scripts/test-end-to-end.sh [1.0|1.1]` runs the agent on `native_sim` (the device application in `tests/end-to-end/device`) against the Leshan connector on a Leshan server (`EndToEnd` in the connector's tests) and `iof-server`, once with nothing dropped and then dropping each datagram between device and Leshan in turn. It needs everything the Zephyr package and the Leshan connector need, and the logs of a failed case are printed. `scripts/check.sh` runs it when `ZEPHYR_BASE` is set; in CI the shards of the `End to end` job run it.
- **The end-to-end scenarios**: `scripts/check.sh end-to-end` runs them all; `IOF_E2E_SCENARIO` runs one, as each CI shard does (`scripts/checks/end-to-end/run` lists them). The tests that drop messages run their cases side by side: `IOF_E2E_JOBS` says how many at once. Every case's logs are kept in `build/end-to-end-logs` (`scripts/end-to-end-lib.sh`).
- **MQTT end to end**: `scripts/test-end-to-end-mqtt.sh [3.1.1|5]` runs the agent on `native_sim` (the device application in `tests/end-to-end/mqtt-device`) against Mosquitto, the MQTT connector and `iof-server`. It needs everything the Zephyr package needs, cargo, and `mosquitto` on `PATH` or Docker running, which it then runs Mosquitto in. `scripts/check.sh` runs it when `ZEPHYR_BASE` is set and a broker can start; in CI the `mqtt` shard of the `End to end` job runs it.

## Zephyr workspace

Zephyr units need a Zephyr 4.3 workspace and SDK on the machine. Keep them outside this repository. If `~/zephyr-iof/env.sh` exists, source it; it activates a Python environment with `west` and sets `ZEPHYR_BASE` and `ZEPHYR_SDK_INSTALL_DIR`. Then `west build -b native_sim <app>`; for the agent's Cortex-M size, run `scripts/footprint.sh`.

To make one, use `scripts/zephyr-workspace.sh`, the same script CI uses. It checks out Zephyr v4.3.0, checks its commit, and fetches only the modules the Zephyr package needs. It needs `west` first, and twister needs Zephyr's Python packages after:

```sh
mkdir -p ~/zephyr-iof && cd ~/zephyr-iof
uv venv .venv && . .venv/bin/activate && uv pip install west
<repo>/scripts/zephyr-workspace.sh ~/zephyr-iof/ws
uv pip install -r ws/zephyr/scripts/requirements.txt
export ZEPHYR_BASE=~/zephyr-iof/ws/zephyr
```

Install the Zephyr SDK separately and point `ZEPHYR_SDK_INSTALL_DIR` at it. SDK 0.17.0 built `hello_world` for `native_sim` and `qemu_cortex_m3` with Zephyr 4.3 although 4.3 names 0.17.4, so try the installed one first. A workspace is not a board: it proves nothing about power cuts, watchdogs or flash wear (see below).

## Do not

- Do not call anything proved on hardware unless it ran on a board. Power cuts, watchdog resets, lockups and flash wear on a real chip cannot be shown from a workspace. Say it is unproven and name the board test that would prove it, rather than guessing.
- Do not use a real signing key, a real device server or a real fleet to see a change working. Make a key and a fake for the test.
- Do not run `ns unit run`, `ns runner start`, `ns unit triage` or `ns pin set` against this repository's own forge to see a change working. They change real issues, labels and change requests.
