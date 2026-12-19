#!/usr/bin/env bash
# The end-to-end test of the POSIX port's serial transport on NuttX's simulator (IOF-331;
# design/transports.md): tests/end-to-end/nuttx-serial-device runs in the simulator, whose
# UART is a pseudo terminal of this computer, with the serial connector (connectors/serial)
# on its other end, and iof-server.
#
# An operator turns the flag green-led on and then off: the device runs it each way, and
# IoF shows it confirmed, then off, with nothing pending.
#
# It needs cargo, git, cmake, ninja, gcc, python3 with pip (or pip3), and the network, for
# NuttX, its apps, mbedTLS and zcbor. Where one is missing it says so and exits 0, but in
# CI it fails. Usage: scripts/test-nuttx-serial.sh
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
# shellcheck source=scripts/checks/lib.sh
. scripts/checks/lib.sh
repo="$PWD"
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
missing=""
for tool in cargo git cmake ninja gcc python3; do
  command -v "$tool" >/dev/null || missing="$missing $tool"
done
if [ -n "$missing" ]; then
  if [ -n "${CI:-}" ]; then
    echo "scripts/test-nuttx-serial.sh: missing:$missing" >&2
    exit 1
  fi
  pass_not_kept "NuttX serial test not run: missing:$missing"
  exit 0
fi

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
  echo "test-nuttx-serial: $1" >&2
  for log in "$out"/*.log; do
    [ -f "$log" ] || continue
    echo "--- ${log##*/}" >&2
    tail -n 20 "$log" >&2
  done
  exit 1
}
# shellcheck source=scripts/end-to-end-lib.sh
. scripts/end-to-end-lib.sh
# shellcheck source=scripts/nuttx-lib.sh
. scripts/nuttx-lib.sh

# The device joins the apps tree as an external application.
nuttx_fetch "$out/nuttx-tree" "$repo/tests/end-to-end/nuttx-serial-device"
nuttx_sim_build "$out/nuttx-tree" 'CONFIG_INIT_ENTRYPOINT="iof_serial_device_main"' \
  CONFIG_INIT_STACKSIZE=16384 CONFIG_IOF_SERIAL_DEVICE=y CONFIG_SERIAL_TERMIOS=y \
  CONFIG_SIM_UART_NUMBER=1 CONFIG_SIM_UART_PTY=y CONFIG_SIM_UART_BUFFER_SIZE=2048 ||
  fail "the device did not build"
(cd server && cargo build --locked --quiet --bins)
iof_server=server/target/debug/iof-server
iof=server/target/debug/iof

start_server "$out"
"$iof" flag create green-led >/dev/null
# The simulator says where its pseudo terminal is on the host's stdout, which is a file
# here, so it is told to write it at each line.
stdbuf -oL "$out/nuttx-tree/build/nuttx" </dev/null >"$out/device.log" 2>&1 &
sim_pid=$!
pids+=("$sim_pid")
step() { # step <what> <command...>
  local what=$1
  shift
  until_by "$((SECONDS + step_limit))" "$@" || fail "$what, not within ${step_limit}s"
}
step "the device did not open its port" grep -q 'connected to pseudotty: ' "$out/device.log"
port="$(sed -n 's/.*connected to pseudotty: \([^[:space:]]*\).*/\1/p' "$out/device.log" | head -n 1)"
IOF_CONNECTOR_KEY="$connector_key" python3 connectors/serial/serial_connector.py \
  --port "$port" --baud 115200 --iof-url "$IOF_SERVER" --retry-ms 100 \
  --retry-max-ms 1000 --timeout-ms 5000 --max-payload-bytes 512 >"$out/connector.log" 2>&1 &
pids+=($!)

# runs <off|on>: whether the device last said the flag is that. NuttX ends lines with CR LF.
runs() { [ "$(tr -d '\r' <"$out/device.log" | grep '^green-led: ' | tail -n 1)" = "green-led: $1" ]; }
# iof_shows <off|confirmed>: whether IoF holds a report of the device that runs the flag
# in that state, with no set refused and nothing pending.
iof_shows() { "$iof" device show nuttx-1 2>/dev/null | report_holds green-led "$1"; }

step "IoF did not show the device's first report" iof_shows off
runs off || fail "the device did not start with the flag off"
"$iof" flag set green-led on >/dev/null
step "the device did not turn the flag on" runs on
step "IoF did not show the flag confirmed" iof_shows confirmed
"$iof" flag set green-led off >/dev/null
step "the device did not turn the flag off" runs off
step "IoF did not show the flag off" iof_shows off
echo "PASS NuttX simulator: the serial transport takes a flag on and off, and IoF shows its report"
