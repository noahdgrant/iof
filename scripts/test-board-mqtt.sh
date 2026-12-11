#!/usr/bin/env bash
# The MQTT end-to-end test on the board of the hardware tests (IOF-62, IOF-137, IOF-50;
# design/mqtt.md, Validation), the STM32L476 Discovery kit, through the Raspberry Pi it is
# plugged into, on MQTT 3.1.1 and 5. docs/hardware-tests.md says how to set up the rig.
#
# This machine builds the device (tests/end-to-end/mqtt-device), iof-server and the MQTT
# example connector, and runs iof-server and the connector. The Pi flashes the board,
# reads its console and runs Mosquitto, which socat brings to the board's USB link, where
# the Pi is 192.168.7.1. The connector reaches the broker through `ssh -L`, and the Pi
# needs no way back to this machine, which may be behind NAT.
#
# For each version an operator sets the flag e2e-flag off for every device, and the board
# is erased, its flag store with it, and flashed. It passes a first step when it takes that
# set and IoF holds its report with the flag off. The operator then turns the flag on, and
# it passes a second step when the board says flag=on report=none and IoF says it holds a
# set, refused none, and runs the flag confirmed with nothing pending. Mosquitto must have
# seen the board connect on that MQTT version. It prints PASS or FAIL for each step, and a
# failed step shows the logs and ends that version.
#
# Needs ZEPHYR_BASE (a Zephyr 4.3 workspace, see scripts/zephyr-workspace.sh), cargo,
# python3, and ssh to the Pi without a password; on the Pi mosquitto and socat as well as
# what docs/hardware-tests.md lists.
# Usage: scripts/test-board-mqtt.sh <pi> [VERSION...], <pi> an ssh destination such as
# pi@raspberrypi, VERSION 3.1.1 or 5, both by default. Exits 0 when every step passes.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
usage="usage: scripts/test-board-mqtt.sh <pi> [3.1.1|5...]"
[ $# -ge 1 ] || { echo "$usage" >&2; exit 2; }
pi=$1
shift
# shellcheck source=scripts/checks/lib.sh
. scripts/checks/lib.sh
use_zephyr_workspace || true
: "${ZEPHYR_BASE:?$(zephyr_workspace_hint)}"
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
versions=("$@")
[ ${#versions[@]} -gt 0 ] || versions=(3.1.1 5)
for version in "${versions[@]}"; do
  case $version in
    3.1.1 | 5) ;;
    *) echo "test-board-mqtt: unknown MQTT version $version: give 3.1.1 or 5" >&2; exit 2 ;;
  esac
done
# The port the board's device is built to connect to on the Pi (CONFIG_E2E_BROKER_PORT in
# tests/end-to-end/mqtt-device/boards/stm32l476g_disco.conf). Not 1883, which the broker the
# Pi's mosquitto package starts already holds on its loopback.
board_port=18830
# How long each step may take to pass, in seconds: USB enumerates before the board
# connects.
step_limit=120
# shellcheck source=scripts/board-lib.sh
. scripts/board-lib.sh

out="$(mktemp -d)"
remote=""
pids=()
# Stops what a case started, here and on the Pi, by patterns that match only it: a
# pattern that matched the remote shell's own command line would kill that shell first.
stop_all() {
  if [ -n "$remote" ]; then
    board_console_stop
    ssh "$pi" "pkill -f '^socat TCP4-LISTEN:$board_port,'; pkill -f '^/usr/sbin/mosquitto -v -c '" || true
  fi
  for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
  for pid in "${pids[@]}"; do wait "$pid" 2>/dev/null || true; done
  pids=()
}
cleanup() {
  stop_all
  board_remote_remove
  rm -rf "$out"
}
trap cleanup EXIT
fail() { echo "test-board-mqtt: $1" >&2; exit 1; }
# shellcheck source=scripts/end-to-end-lib.sh
. scripts/end-to-end-lib.sh

# Builds: the server and the tool, the connector, and the device for the board on each
# version.
(cd server && cargo build --locked --quiet --bins)
iof_server=server/target/debug/iof-server
iof=server/target/debug/iof
(cd connectors/mqtt && cargo build --locked --quiet --bin iof-mqtt-connector)
connector=connectors/mqtt/target/debug/iof-mqtt-connector
for version in "${versions[@]}"; do
  extra=()
  [ "$version" = 3.1.1 ] || extra=(-DEXTRA_CONF_FILE=overlay-5.conf)
  cmake -GNinja -S tests/end-to-end/mqtt-device -B "$out/device-$version" -DBOARD="$board" \
    "${extra[@]}" >"$out/device-$version.log" 2>&1 &&
    cmake --build "$out/device-$version" >>"$out/device-$version.log" 2>&1 ||
    { cat "$out/device-$version.log"; fail "the device for MQTT $version did not build"; }
  mkdir -p "$out/images/device-$version"
  cp "$out/device-$version/zephyr/zephyr.elf" "$out/images/device-$version/"
done

# The images go to a new folder on the Pi.
board_remote_make || fail "cannot reach the Pi at $pi"
scp -q -r "$out/images/." "$pi:$remote/" || fail "cannot copy the images to $pi"

# step_failed <dir> <why>: prints FAIL and the case's logs.
step_failed() {
  echo "FAIL $2"
  for log in device.log mosquitto.log socat.log tunnel.log connector.log iof-server.log device.json; do
    echo "--- $log"
    cat "$1/$log" 2>/dev/null || true
  done >&2
}

# run_case <version>: one version on the board, in a new folder. Returns 1 when a step fails.
run_case() {
  local version=$1 dir="$out/v$1"
  local what="MQTT $version"
  mkdir "$dir"
  # Nothing runs on the board while its services start: erasing all of its flash erases
  # the flag store, so the device it is flashed with next starts fresh.
  board_erase "$dir/erase.log" || { cat "$dir/erase.log" >&2; step_failed "$dir" "$what: the board was not erased"; return 1; }

  # iof-server, on this machine, with the flag off for every device.
  start_server "$dir"

  # On the Pi: Mosquitto on its loopback, socat from the board's link to it, and the
  # board's console, read by one reader. The connector, here, reaches Mosquitto through
  # ssh -L.
  local broker_port tunnel_port
  broker_port="$(ssh "$pi" "python3 -c 'import socket; s = socket.socket(); s.bind((\"127.0.0.1\", 0)); print(s.getsockname()[1])'")"
  tunnel_port="$(free_port SOCK_STREAM)"
  ssh "$pi" "printf 'listener $broker_port 127.0.0.1\nallow_anonymous true\n' >'$remote/mosquitto.conf' && exec /usr/sbin/mosquitto -v -c '$remote/mosquitto.conf'" \
    >"$dir/mosquitto.log" 2>&1 &
  pids+=($!)
  wait_for "$dir/mosquitto.log" "running" "$!"
  # The test's broker takes anyone, so the relay takes only the board's link.
  ssh "$pi" "exec socat TCP4-LISTEN:$board_port,fork,reuseaddr,range=192.168.7.0/24 TCP4:127.0.0.1:$broker_port" \
    >"$dir/socat.log" 2>&1 &
  pids+=($!)
  ssh -N -o ExitOnForwardFailure=yes -L "127.0.0.1:$tunnel_port:127.0.0.1:$broker_port" "$pi" \
    >"$dir/tunnel.log" 2>&1 &
  pids+=($!)
  until_by $((SECONDS + 30)) python3 -c 'import socket, sys; socket.create_connection(("127.0.0.1", int(sys.argv[1])), 2).close()' "$tunnel_port" 2>/dev/null ||
    fail "the ssh tunnel to Mosquitto on the Pi did not open"
  IOF_CONNECTOR_KEY="$connector_key" "$connector" --broker "127.0.0.1:$tunnel_port" \
    --client-id e2e-connector --keep-alive-s 30 --max-packet-bytes 65536 --topic-root iof \
    --iof-url "$IOF_SERVER" --retry-ms 100 --retry-max-ms 1000 --timeout-ms 10000 \
    >"$dir/connector.log" 2>&1 &
  pids+=($!)
  # The broker drops a check-in no one subscribes to, so the board starts once the
  # connector's subscription stands.
  wait_for "$dir/mosquitto.log" "Sending SUBACK to e2e-connector" "$!"
  board_console "$dir/device.log"
  pids+=($!)

  # The device, flashed and started.
  board_flash "$remote/device-$version/zephyr.elf" "$dir/flash.log" || { cat "$dir/flash.log" >&2; step_failed "$dir" "$what: the board was not flashed"; return 1; }

  local deadline=$((SECONDS + step_limit))
  until_by "$deadline" device_passed "$dir" off || {
    step_failed "$dir" "$what: the first flag set did not reach IoF's report with the flag off within ${step_limit}s"
    return 1
  }
  echo "PASS $what: the first flag set reached IoF with the flag off"

  deadline=$((SECONDS + step_limit))
  "$iof" flag set e2e-flag on >/dev/null
  until_by "$deadline" device_passed "$dir" on || {
    step_failed "$dir" "$what: the flag turned on was not run and confirmed within ${step_limit}s"
    return 1
  }
  # Mosquitto names the protocol level a client connected with: p2 is 3.1.1, p5 is 5.
  local level
  case $version in 3.1.1) level=p2 ;; 5) level=p5 ;; esac
  grep -q "as dev-1 ($level," "$dir/mosquitto.log" || {
    step_failed "$dir" "$what: the board did not connect on MQTT $version"
    return 1
  }
  echo "PASS $what: the flag turned on was run and confirmed, as IoF and the board say"
}

failures=0
for version in "${versions[@]}"; do
  run_case "$version" || failures=$((failures + 1))
  stop_all
done
[ "$failures" -eq 0 ]
