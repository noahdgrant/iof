# How to run

How to run and verify the repository. Read by `ns-verify`.

The checks are in `.nightshift/check`: it runs `scripts/check.sh`, which fails when a document cites a requirement ID that `requirements/iof/v1.md` does not define, or links to a file that is not there. It also fails when `agent/core` uses Zephyr (`scripts/check-core-no-zephyr.sh`, tested by `scripts/test-check-core-no-zephyr.sh`), or when a plain CMake build and test of `agent` fails. Each part adds its own checks to that script in the change that adds the part. `scripts/check.sh` fails if `.nightshift/check` holds anything else.

The checks also need the `cddl` tool at the version `.github/workflows/check.yml` installs (`cargo install cddl --version 0.10.7 --locked`) and the Python packages pinned in `scripts/requirements.txt` (`python3 -m pip install -r scripts/requirements.txt`): `scripts/check-schema.sh` checks the vectors under `protocol/vectors` against `protocol/iof.cddl`, and `scripts/test-check-schema.sh` proves that check fails on a wrong vector.

## Build and run the change

Most of the code is not written yet, so a unit usually changes documents or adds the first code for a part. When the code exists:

- **Server and tool**: build and test with `cargo` from the server's folder. Run the server against a throwaway SQLite file and a key file made for the test, and call it the way an operator or a connector would, with the `iof` tool or `curl`. A signing service is faked by a small local program.
- **Agent core**: `scripts/check.sh` already runs a plain CMake build and test on Linux (`cmake -S agent -B <dir>`), with the Linux test platform. The platform can cut power at any storage write and force a crash, so use it to show that a set applies whole or not at all and that the right flags revert.
- **Zephyr package**: build for `native_sim` with a Zephyr 4.3 workspace and run the same tests through the Zephyr platform layer. The workspace lives outside this repository; see "Zephyr workspace" below.
- **End to end**: the server, the reference connector and the agent on `native_sim`.

## Zephyr workspace

Zephyr units need a Zephyr 4.3 workspace and SDK on the machine. Keep them outside this repository. If `~/zephyr-iof/env.sh` exists, source it; it activates a Python environment with `west` and sets `ZEPHYR_BASE` and `ZEPHYR_SDK_INSTALL_DIR`. Then `west build -b native_sim <app>`, or `-b qemu_cortex_m3` for a Cortex-M size figure.

To make one:

```sh
mkdir -p ~/zephyr-iof/ws && cd ~/zephyr-iof
uv venv .venv && . .venv/bin/activate && uv pip install west
cd ws
west init -m https://github.com/zephyrproject-rtos/zephyr --mr v4.3.0 .
west update --narrow -o=--depth=1
uv pip install -r zephyr/scripts/requirements.txt
west zephyr-export
```

Install the Zephyr SDK separately and point `ZEPHYR_SDK_INSTALL_DIR` at it. SDK 0.17.0 built `hello_world` for `native_sim` and `qemu_cortex_m3` with Zephyr 4.3 although 4.3 names 0.17.4, so try the installed one first. A workspace is not a board: it proves nothing about power cuts, watchdogs or flash wear (see below).

## Do not

- Do not call anything proved on hardware unless it ran on a board. Power cuts, watchdog resets, lockups and flash wear on a real chip cannot be shown from a workspace. Say it is unproven and name the board test that would prove it, rather than guessing.
- Do not use a real signing key, a real device server or a real fleet to see a change working. Make a key and a fake for the test.
- Do not run `ns run`, `ns auto`, `ns triage` or `ns upgrade` against this repository's own forge to see a change working. They change real issues, labels and change requests.
