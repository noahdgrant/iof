#!/usr/bin/env bash
# The BLE radio test (IOF-142, IOF-143, IOF-83; design/ble.md, Validation): the agent with its
# GATT service (agent/ports/zephyr/src/ble.c, tests/end-to-end/ble-radio-device) and the Zephyr
# gateway (connectors/ble-gateway/zephyr-radio) on Zephyr's BLE simulation,
# `nrf52_bsim`, over BabbleSim's simulated radio, with the gateway program
# (connectors/ble-gateway) on the gateway board's UART, which BabbleSim gives as a
# pseudo-terminal, and the real iof-server. What it does not run is the BlueZ radio, which
# needs an adapter.
#
# An operator sets the flag e2e-flag off for every device, then the device starts on an
# empty store, is found by the gateway, takes that set and reports it. Once IoF holds that
# report, the operator turns the flag on. The case passes when the change reaches the device
# over the radio, the device runs the flag on and confirms it, and its report reaches IoF:
# the device says flag=on report=none, and IoF says it holds a set, refused none, and runs
# the flag confirmed with nothing pending. Both must still hold a moment later.
#
# Needs ZEPHYR_BASE (a Zephyr 4.3 workspace, see scripts/zephyr-workspace.sh) with
# BabbleSim built beside it, a 32-bit C toolchain, cargo and python3.
# Logs of a failed case are shown.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
# shellcheck source=scripts/checks/lib.sh
. scripts/checks/lib.sh
use_zephyr_workspace || true
: "${ZEPHYR_BASE:?$(zephyr_workspace_hint)}"
# scripts/zephyr-workspace.sh builds BabbleSim beside Zephyr, in tools/bsim.
export BSIM_OUT_PATH="${BSIM_OUT_PATH:-$ZEPHYR_BASE/../tools/bsim}"
export BSIM_COMPONENTS_PATH="${BSIM_COMPONENTS_PATH:-$BSIM_OUT_PATH/components}"
[ -x "$BSIM_OUT_PATH/bin/bs_2G4_phy_v1" ] || {
  echo "test-ble-radio: BabbleSim is not built in $BSIM_OUT_PATH (see scripts/zephyr-workspace.sh)" >&2
  exit 1
}
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
# How long the case may take to pass, in seconds of real time, which the simulation is
# slowed to.
case_limit=120
# The simulation's length, in microseconds of simulated time: longer than the case.
sim_length=400000000
out="$(mktemp -d)"
pids=()
stop_all() {
  for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
  for pid in "${pids[@]}"; do wait "$pid" 2>/dev/null || true; done
  pids=()
}
trap 'stop_all; rm -rf "$out"' EXIT
fail() { echo "test-ble-radio: $1" >&2; exit 1; }
# shellcheck source=scripts/end-to-end-lib.sh
. scripts/end-to-end-lib.sh
e2e_dirs ble-radio

(cd server && cargo build --locked --quiet --bins)
iof_server=$PWD/server/target/debug/iof-server
iof=$PWD/server/target/debug/iof
(cd connectors/ble-gateway && cargo build --locked --quiet --bin iof-ble-gateway)
gateway=$PWD/connectors/ble-gateway/target/debug/iof-ble-gateway
for app in "device tests/end-to-end/ble-radio-device" "gateway connectors/ble-gateway/zephyr-radio"; do
  set -- $app
  cmake -GNinja -S "$2" -B "$builds/$1" -DBOARD=nrf52_bsim >"$builds/$1-build.log" 2>&1 &&
    cmake --build "$builds/$1" >>"$builds/$1-build.log" 2>&1 ||
    { cat "$builds/$1-build.log"; fail "the $1 did not build"; }
done

# passed <dir> <off|on>: whether the device and IoF both say the flag runs off, or on and
# confirmed, with nothing left to deliver.
passed() {
  grep 'e2e: state' "$1/device.log" | tail -n 1 | grep -q "flag=$2 report=none" &&
    IOF_SERVER="$(cat "$1/url")" IOF_KEY="$(cat "$1/operator-key")" "$iof" device show dev-1 \
      >"$1/device.json" 2>/dev/null &&
    python3 - "$1/device.json" "$2" <<'PY'
import json, sys
device = json.load(open(sys.argv[1]))
flag = next(f for f in device["flags"] if f["name"] == "e2e-flag")
state = {"off": "off", "on": "confirmed"}[sys.argv[2]]
ok = (device["held_set"] is not None and device["refusal"] is None
      and flag["state"] == state and not flag["pending"])
sys.exit(0 if ok else 1)
PY
}
failed() {
  for log in phy.log device.log board.log gateway.log iof-server.log device.json; do
    echo "--- $log"
    cat "$1/$log" 2>/dev/null || true
  done >&2
  fail "$2"
}

dir="$cases/case"
mkdir "$dir"
start_server "$dir"
bin="$BSIM_OUT_PATH/bin"
# BabbleSim loads its modules from ../lib, so its programs start in its bin folder.
cd "$bin"
sim="iofble$$"
# The radio, the device (0), the gateway board (1) and a device that holds the simulation
# to real time (2), because the gateway program and IoF run in real time.
"$bin/bs_2G4_phy_v1" -s="$sim" -D=3 -sim_length="$sim_length" >"$dir/phy.log" 2>&1 &
pids+=($!)
"$builds/device/zephyr/zephyr.exe" -s="$sim" -d=0 -flash="$dir/flash.bin" -flash_erase \
  >"$dir/device.log" 2>&1 &
pids+=($!)
"$builds/gateway/zephyr/zephyr.exe" -s="$sim" -d=1 -uart0_pty >"$dir/board.log" 2>&1 &
pids+=($!)
"$bin/bs_device_handbrake" -s="$sim" -d=2 >"$dir/handbrake.log" 2>&1 &
pids+=($!)
wait_for "$dir/board.log" "connected to pseudotty" "${pids[2]}"
tty="$(sed -n 's/.*connected to pseudotty: *\(\/dev\/pts\/[0-9]*\).*/\1/p' "$dir/board.log" | head -n 1)"
[ -n "$tty" ] || failed "$dir" "the board's pseudo-terminal was not found"
stty -F "$tty" raw -echo
IOF_CONNECTOR_KEY="$connector_key" "$gateway" --board-file "$tty" \
  --iof-url "$IOF_SERVER" --attempts 3 --retry-ms 200 --timeout-ms 5000 --linger-ms 4000 \
  --board-timeout-ms 10000 --max-report-bytes 4096 >"$dir/gateway.log" 2>&1 &
pids+=($!)

deadline=$((SECONDS + case_limit))
until_by "$deadline" passed "$dir" off ||
  failed "$dir" "the first flag set did not reach IoF's report within ${case_limit}s"
"$iof" flag set e2e-flag on >/dev/null
until_by "$deadline" passed "$dir" on ||
  failed "$dir" "the flag change did not reach the device within ${case_limit}s"
# pause: still so a moment later, as nothing that was on its way changed it.
sleep 3
passed "$dir" on || failed "$dir" "the flag did not stay on and confirmed"
echo "PASS the flag change reached the device over the radio and its report came back"
