#!/usr/bin/env bash
# The end-to-end test of the serial example (IOF-82, IOF-83, IOF-146; docs/custom-protocol.md):
# the agent on native_sim with its serial transport (tests/end-to-end/serial-device), over a
# pseudo terminal pair to the serial connector (connectors/serial) and
# iof-server. A relay between the two (tests/end-to-end/serial-relay.py) carries the link.
#
# In each case an operator sets the flag e2e-flag off for every device, then the device
# starts on an empty store, says HELLO, takes that set when it sends its first report and
# reports it. Once IoF holds that report, the operator turns the flag on. The case passes
# when the change reaches the device at a later check-in, the device runs the flag on and
# confirms it, and its report reaches IoF: the device says flag=on report=none, and IoF says
# it holds a set, refused none, and runs the flag confirmed with nothing pending. Both must
# still hold a moment later.
#
# A first case drops nothing and counts the frames the relay carried until it passed. Then
# for each of them, one case drops that frame and another passes it with a bit changed, so
# its CRC fails, and each must pass the same way. How many frames a run carries depends on
# timing, so a case that passes before its frame comes runs again, and one that never sees it
# fails the test. The cases after the first run side by side, each with a server, a device,
# a relay and a connector of its own.
#
# One more case turns on both of the device's flags: e2e-flag, which the firmware confirms,
# and soaked, which it has no confirm call for and the agent confirms by the condition in
# its flag file (IOF-292, IOF-294). The API and the CLI must both say which was which.
#
# A last case runs a device with a short limit on time without server contact, which never
# confirms its flag (IOF-32). The flag stays on trial for longer than the limit while the
# link works, and the device turns it off once the connector is stopped.
#
# Needs ZEPHYR_BASE (a Zephyr 4.3 workspace, see scripts/zephyr-workspace.sh), cargo and
# python3. Logs of a failed case are shown, and every case's are kept
# (scripts/end-to-end-lib.sh, which also names the settings). Usage: scripts/test-end-to-end-serial.sh
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
# shellcheck source=scripts/checks/lib.sh
. scripts/checks/lib.sh
use_zephyr_workspace || true
: "${ZEPHYR_BASE:?$(zephyr_workspace_hint)}"
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
# How long one case may take to pass, in seconds.
case_limit=60
# How many times a case runs before a frame it never saw fails the test.
attempts=3
out="$(mktemp -d)"
pids=()
stop_all() {
  for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
  for pid in "${pids[@]}"; do wait "$pid" 2>/dev/null || true; done
  pids=()
}
trap 'stop_cases; stop_all; rm -rf "$out"' EXIT
fail() { echo "test-end-to-end-serial: $1" >&2; exit 1; }
# shellcheck source=scripts/end-to-end-lib.sh
. scripts/end-to-end-lib.sh
e2e_dirs serial

(cd server && cargo build --locked --quiet --bins)
iof_server=server/target/debug/iof-server
iof=server/target/debug/iof
# build_device <dir> [<cmake option>...]: builds the device for native_sim.
build_device() {
  local dir=$1
  shift
  cmake -GNinja -S tests/end-to-end/serial-device -B "$dir" -DBOARD=native_sim "$@" \
    >"$dir.log" 2>&1 && cmake --build "$dir" >>"$dir.log" 2>&1 ||
    { cat "$dir.log"; fail "the device did not build"; }
}
contact_limit=8
build_device "$builds/device"
build_device "$builds/trial-device" -DCONFIG_IOF_CONTACT_LIMIT_S="$contact_limit" \
  -DCONFIG_IOF_CONTACT_SAVE_S=4 -DE2E_NEVER_CONFIRMS=ON

# failed <dir> <why>: shows a case's logs and fails the test.
failed() {
  show_logs "$1"
  for log in relay.log connector.log; do
    echo "--- $log" >&2
    cat "$1/$log" 2>/dev/null >&2 || true
  done
  fail "$2"
}

# start_link <dir> <build> <frame> <drop|corrupt>: in a new folder, starts iof-server, the
# device of that build, the relay and, last, the connector.
start_link() {
  local dir=$1 build=$2 frame=$3 mode=$4
  mkdir "$dir"
  start_server "$dir"

  "$build/zephyr/zephyr.exe" --flash="$dir/flash.bin" --flash_erase >"$dir/device.log" 2>&1 &
  pids+=($!)
  wait_for "$dir/device.log" 'uart_1 connected to pseudotty' "$!"
  local device_port
  device_port="$(sed -n 's/^.*uart_1 connected to pseudotty: //p' "$dir/device.log")"
  python3 -I tests/end-to-end/serial-relay.py "$device_port" "$frame" "$mode" >"$dir/relay.log" 2>&1 &
  pids+=($!)
  wait_for "$dir/relay.log" listening "$!"
  IOF_CONNECTOR_KEY="$connector_key" python3 connectors/serial/serial_connector.py \
    --port "$(sed -n 's/^listening //p' "$dir/relay.log")" --baud 115200 \
    --iof-url "$IOF_SERVER" --retry-ms 100 --retry-max-ms 1000 --timeout-ms 5000 \
    --max-payload-bytes 512 >"$dir/connector.log" 2>&1 &
  pids+=($!)
}

# run_case <dir> <frame> <drop|corrupt>: one case, in a new folder. It writes the number of
# frames carried before it passed to <dir>/carried. A case that does not pass shows its logs
# and fails the test. It runs in this shell, never in a subshell, so that fail ends the test
# and the trap stops what it started.
run_case() {
  local dir=$1 frame=$2 mode=$3
  local what="frame $frame, $mode"
  start_link "$dir" "$builds/device" "$frame" "$mode"

  local deadline=$((SECONDS + case_limit)) carried=""
  until_by "$deadline" device_passed "$dir" off ||
    failed "$dir" "$what: the first flag set did not reach IoF's report within ${case_limit}s"
  "$iof" flag set e2e-flag on >/dev/null
  while [ -z "$carried" ]; do
    until_by "$deadline" device_passed "$dir" on ||
      failed "$dir" "$what: the flag change did not reach the device within ${case_limit}s"
    carried="$(grep -c '^relay: #' "$dir/relay.log")"
    # pause: still so a moment later, as nothing that was on its way changed it.
    sleep 2
    device_passed "$dir" on || carried=""
  done
  stop_all
  echo "$carried" >"$dir/carried"
}

run_case "$cases/drop0" 0 drop
count="$(cat "$cases/drop0/carried")"
echo "PASS nothing dropped: $count frames"

# frame_case <frame>-<drop|corrupt>: the case for one frame.
frame_case() {
  local frame=${1%-*} mode=${1#*-} attempt dir touched=""
  for attempt in $(seq 1 "$attempts"); do
    dir="$cases/$mode$frame-$attempt"
    run_case "$dir" "$frame" "$mode"
    touched="$(grep -m1 -E 'DROPPED|CORRUPTED' "$dir/relay.log" | sed 's/^relay: //')" || true
    [ -n "$touched" ] && break
    echo "AGAIN frame $frame, $mode: the case passed before it came"
  done
  [ -n "$touched" ] || fail "frame $frame, $mode: it never came in $attempts runs"
  echo "PASS $touched"
}

# device_says <dir> <text>: whether the device's last state line holds the text.
device_says() { grep 'e2e: state' "$1/device.log" | tail -n 1 | grep -q "$2"; }

lost_contact_case() {
  local dir="$cases/lost-contact" deadline
  start_link "$dir" "$builds/trial-device" 0 drop
  deadline=$((SECONDS + case_limit))
  until_by "$deadline" device_says "$dir" 'flag=off report=none' ||
    failed "$dir" "lost contact: the first report was not delivered within ${case_limit}s"
  "$iof" flag set e2e-flag on >/dev/null
  until_by "$deadline" device_says "$dir" 'flag=on report=none' ||
    failed "$dir" "lost contact: the flag change did not reach the device within ${case_limit}s"
  # pause: check-ins keep the count down, so the limit does not pass while the link works.
  sleep $((contact_limit + 2))
  device_says "$dir" 'flag=on' || failed "$dir" "lost contact: the flag went off while the link worked"
  kill "${pids[-1]}"
  until_by "$((SECONDS + case_limit))" device_says "$dir" 'flag=off' ||
    failed "$dir" "lost contact: the flag stayed on for ${case_limit}s with the link cut"
  stop_all
  echo "PASS lost contact: the flag on trial went off with the link cut"
}

# confirmed_as <file>: whether the device in that file runs both flags confirmed, soaked by
# its condition and e2e-flag not.
confirmed_as() {
  python3 -I -c '
import json, sys
flags = {f["name"]: (f["state"], f["confirmed_by_condition"])
         for f in json.load(open(sys.argv[1]))["flags"]}
want = {"e2e-flag": ("confirmed", False), "soaked": ("confirmed", True)}
sys.exit(0 if flags == want else 1)
' "$1"
}

# api_get <path>: prints what the API answers there. The CI image has no curl.
api_get() {
  python3 -I -c '
import os, sys, urllib.request
request = urllib.request.Request(os.environ["IOF_SERVER"] + sys.argv[1],
                                 headers={"Authorization": "Bearer " + os.environ["IOF_KEY"]})
sys.stdout.write(urllib.request.urlopen(request, timeout=10).read().decode())
' "$1"
}

# both_confirmed <dir>: whether the CLI and the API each say so.
both_confirmed() {
  "$iof" device show dev-1 >"$1/device.json" 2>/dev/null && confirmed_as "$1/device.json" &&
    api_get /v1/devices/dev-1 >"$1/api.json" &&
    confirmed_as "$1/api.json"
}

condition_case() {
  local dir="$cases/condition" deadline
  start_link "$dir" "$builds/device" 0 drop
  deadline=$((SECONDS + case_limit))
  until_by "$deadline" device_says "$dir" 'flag=off report=none' ||
    failed "$dir" "condition: the first report was not delivered within ${case_limit}s"
  "$iof" flag create soaked >/dev/null
  "$iof" flag set soaked on >/dev/null
  "$iof" flag set e2e-flag on >/dev/null
  until_by "$deadline" both_confirmed "$dir" ||
    failed "$dir" "condition: IoF did not show soaked confirmed by its condition within ${case_limit}s"
  stop_all
  echo "PASS condition: soaked was confirmed by its condition, e2e-flag by the firmware"
}

# link_case <frame>-<drop|corrupt>, condition or lost-contact
link_case() {
  case $1 in
    condition) condition_case ;;
    lost-contact) lost_contact_case ;;
    *) frame_case "$1" ;;
  esac
}

links=()
for frame in $(seq 1 "$count"); do links+=("$frame-drop" "$frame-corrupt"); done
side_by_side link link_case "${links[@]}" condition lost-contact
