#!/usr/bin/env bash
# The end-to-end test of the ThreadX port's serial transport on ThreadX's Linux port
# (IOF-332; design/transports.md): tests/end-to-end/threadx-serial-device runs as a program
# whose UART is a pseudo terminal, with the serial connector (connectors/serial) on its
# other end, and iof-server.
#
# An operator turns the flag green-led on and then off: the device runs it each way, and
# IoF shows it confirmed, then off, with nothing pending.
#
# Needs cargo, cmake, a C compiler, OpenSSL 3's headers, python3 and the network, for the
# kernel and zcbor. Usage: scripts/test-threadx-serial.sh
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"

# How long one step may take to pass, in seconds.
step_limit=60
out="$(mktemp -d)"
pids=()
stop_all() {
  for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
  for pid in "${pids[@]}"; do wait "$pid" 2>/dev/null || true; done
  pids=()
}
trap 'stop_all; rm -rf "$out"' EXIT
fail() {
  echo "test-threadx-serial: $1" >&2
  for log in "$out"/*.log; do
    [ -f "$log" ] || continue
    echo "--- ${log##*/}" >&2
    tail -n 20 "$log" >&2
  done
  exit 1
}
# shellcheck source=scripts/end-to-end-lib.sh
. scripts/end-to-end-lib.sh

cmake -S tests/end-to-end/threadx-serial-device -B "$out/build" >"$out/build.log" 2>&1 &&
  cmake --build "$out/build" >>"$out/build.log" 2>&1 || fail "the device did not build"
(cd server && cargo build --locked --quiet --bins)
iof_server=server/target/debug/iof-server
iof=server/target/debug/iof

start_server "$out"
"$iof" flag create green-led >/dev/null
"$out/build/iof-threadx-serial-device" "$out/state" "$out/retained" </dev/null \
  >"$out/device.log" 2>&1 &
pids+=($!)
step() { # step <what> <command...>
  local what=$1
  shift
  until_by "$((SECONDS + step_limit))" "$@" || fail "$what, not within ${step_limit}s"
}
step "the device did not open its port" grep -q '^port: ' "$out/device.log"
port="$(sed -n 's/^port: //p' "$out/device.log")"
IOF_CONNECTOR_KEY="$connector_key" python3 connectors/serial/serial_connector.py \
  --port "$port" --baud 115200 --iof-url "$IOF_SERVER" --retry-ms 100 \
  --retry-max-ms 1000 --timeout-ms 5000 --max-payload-bytes 512 >"$out/connector.log" 2>&1 &
pids+=($!)

# runs <off|on>: whether the device last said the flag is that.
runs() { [ "$(grep '^green-led: ' "$out/device.log" | tail -n 1)" = "green-led: $1" ]; }
# iof_shows <off|confirmed>: whether IoF holds a report of the device that runs the flag
# in that state, with no set refused and nothing pending.
iof_shows() { "$iof" device show threadx-1 2>/dev/null | report_holds green-led "$1"; }

step "IoF did not show the device's first report" iof_shows off
runs off || fail "the device did not start with the flag off"
"$iof" flag set green-led on >/dev/null
step "the device did not turn the flag on" runs on
step "IoF did not show the flag confirmed" iof_shows confirmed
"$iof" flag set green-led off >/dev/null
step "the device did not turn the flag off" runs off
step "IoF did not show the flag off" iof_shows off
echo "PASS ThreadX Linux port: the serial transport takes a flag on and off, and IoF shows its report"
