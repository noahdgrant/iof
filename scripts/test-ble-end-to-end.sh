#!/usr/bin/env bash
# The BLE end-to-end test (IOF-82, IOF-83; design/ble.md, Validation): the agent on
# native_sim with the BLE transport's rules (tests/end-to-end/ble-device), the BLE gateway
# (connectors/ble-gateway) and iof-server. A simulated gateway board stands where
# the radio would be: it speaks the frames of the Zephyr gateway to the gateway program over
# a host socket. What no radio is in the loop for: the GATT service and the BlueZ and Zephyr radio
# code, which design/ble.md says run on hardware or in Zephyr's BLE simulation.
#
# An operator sets the flag e2e-flag off for every device, then the device starts on an
# empty store, reaches IoF through the gateway, takes that set and reports it. Once IoF holds
# that report, the operator turns the flag on. The case passes when the change reaches the
# device, the device runs the flag on and confirms it, and its report reaches IoF: the
# device says flag=on report=none, and IoF says it holds a set, refused none, and runs the
# flag confirmed with nothing pending. Both must still hold a moment later.
#
# Then the gateway program is stopped and a stale frame is sent to the board by hand: a
# frame for a connection that has ended, with an old connection number. The board must
# answer none of them, and must still answer a frame with the current number.
#
# Needs ZEPHYR_BASE (a Zephyr 4.3 workspace, see scripts/zephyr-workspace.sh), cargo and
# python3. Logs of a failed case are shown.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
# shellcheck source=scripts/checks/lib.sh
. scripts/checks/lib.sh
use_zephyr_workspace || true
: "${ZEPHYR_BASE:?$(zephyr_workspace_hint)}"
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
# How long the case may take to pass, in seconds.
case_limit=90
out="$(mktemp -d)"
pids=()
stop_all() {
  for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
  for pid in "${pids[@]}"; do wait "$pid" 2>/dev/null || true; done
  pids=()
}
trap 'stop_all; rm -rf "$out"' EXIT
fail() { echo "test-ble-end-to-end: $1" >&2; exit 1; }
# shellcheck source=scripts/end-to-end-lib.sh
. scripts/end-to-end-lib.sh
e2e_dirs ble-gateway

(cd server && cargo build --locked --quiet --bins)
iof_server=server/target/debug/iof-server
iof=server/target/debug/iof
(cd connectors/ble-gateway && cargo build --locked --quiet --bin iof-ble-gateway)
gateway=connectors/ble-gateway/target/debug/iof-ble-gateway
cmake -GNinja -S tests/end-to-end/ble-device -B "$builds/device" -DBOARD=native_sim \
  >"$builds/device-build.log" 2>&1 && cmake --build "$builds/device" >>"$builds/device-build.log" 2>&1 ||
  { cat "$builds/device-build.log"; fail "the device did not build"; }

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
  for log in device.log gateway.log iof-server.log device.json; do
    echo "--- $log"
    cat "$1/$log" 2>/dev/null || true
  done >&2
  fail "$2"
}

dir="$cases/case"
mkdir "$dir"
start_server "$dir"
board_port="$(free_port SOCK_STREAM)"
"$builds/device/zephyr/zephyr.exe" --flash="$dir/flash.bin" --flash_erase \
  -testargs "$board_port" >"$dir/device.log" 2>&1 &
pids+=($!)
wait_for "$dir/device.log" "e2e: listening" "$!"
IOF_CONNECTOR_KEY="$connector_key" "$gateway" --board-tcp "127.0.0.1:$board_port" \
  --iof-url "$IOF_SERVER" --attempts 3 --retry-ms 200 --timeout-ms 5000 --linger-ms 1500 \
  --board-timeout-ms 5000 --max-report-bytes 4096 >"$dir/gateway.log" 2>&1 &
pids+=($!)
gateway_pid=$!

deadline=$((SECONDS + case_limit))
until_by "$deadline" passed "$dir" off ||
  failed "$dir" "the first flag set did not reach IoF's report within ${case_limit}s"
"$iof" flag set e2e-flag on >/dev/null
until_by "$deadline" passed "$dir" on ||
  failed "$dir" "the flag change did not reach the device within ${case_limit}s"
# pause: still so a moment later, as nothing that was on its way changed it.
sleep 3
passed "$dir" on || failed "$dir" "the flag did not stay on and confirmed"

# The stale frames. The gateway program lets go of the board; a stand-in takes its place
# and reads the number of the connection the board opens.
kill "$gateway_pid"
wait "$gateway_pid" 2>/dev/null || true
python3 - "$board_port" <<'PY' || failed "$dir" "the board answered a frame for an ended connection"
import socket, sys

CONNECTED, DISCONNECTED, DONE, FAILED = 1, 3, 4, 5
FLAG_SET_CHUNK, CONTROL, DISCONNECT = 129, 130, 131

sock = socket.create_connection(("127.0.0.1", int(sys.argv[1])), timeout=10)


def read_frame():
    def exactly(n):
        data = b""
        while len(data) < n:
            part = sock.recv(n - len(data))
            if not part:
                raise SystemExit("the board closed the stream")
            data += part
        return data
    length = int.from_bytes(exactly(2), "big")
    body = exactly(length)
    return body[0], body[1:]


def send(kind, number, payload=b""):
    body = bytes([kind, number]) + payload
    sock.sendall(len(body).to_bytes(2, "big") + body)


# The board contacts the device at most two seconds after the stand-in connects.
while True:
    kind, body = read_frame()
    if kind == CONNECTED:
        current = body[2]
        break
stale = (current - 1) & 0xFF
# Each would be answered if the board took it for this connection.
send(DISCONNECT, stale)
send(CONTROL, stale, b"\x01")
send(FLAG_SET_CHUNK, stale, b"\x00" * 4)
sock.settimeout(1.5)
try:
    while True:
        kind, _ = read_frame()
        if kind in (DONE, FAILED, DISCONNECTED):
            raise SystemExit(f"the board answered a stale frame with kind {kind}")
except socket.timeout:
    pass
# The board still serves the connection it opened: the frame with its number is answered.
sock.settimeout(10)
send(DISCONNECT, current)
while True:
    kind, _ = read_frame()
    if kind == DISCONNECTED:
        break
PY
# Nothing on the device changed.
passed "$dir" on || failed "$dir" "a stale frame changed the device"
echo "PASS the flag change reached the device through the gateway and its report came back"
