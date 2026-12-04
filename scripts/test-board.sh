#!/usr/bin/env bash
# The end-to-end happy path on the board of the hardware tests (IOF-50; agent design 1.5),
# the STM32L476 Discovery kit, through the Raspberry Pi it is plugged into, on LwM2M 1.0
# and 1.1. docs/hardware-tests.md says how to set up the rig.
#
# This machine builds the device (tests/end-to-end/device), iof-server and the Leshan
# connector's EndToEnd, and runs iof-server; the Pi reaches it through `ssh -R`, so this
# machine may be behind NAT. The Pi flashes the board, reads its console and runs Leshan
# with the reference connector, and socat brings the board's datagrams to it on the
# board's USB link, where the Pi is 192.168.7.1.
#
# For each version an operator sets the flag e2e-flag off for every device, and the board
# is erased, its flag store with it, and flashed. It passes a first step when it takes that
# set at its registration and IoF holds its report with the flag off. Once it has gone to
# sleep in Queue Mode the operator turns the flag on, and it passes a second step when the
# board says flag=on report=none and IoF says it holds a set, refused none, and runs the
# flag confirmed with nothing pending. It prints PASS or FAIL for each step, and a failed
# step shows the logs and ends that version.
#
# Needs ZEPHYR_BASE (a Zephyr 4.3 workspace, see scripts/zephyr-workspace.sh), cargo, the
# JDK connectors/leshan/.java-version names, python3, and ssh to the Pi without a password.
# Usage: scripts/test-board.sh <pi> [VERSION...], <pi> an ssh destination such as
# pi@raspberrypi, VERSION 1.0 or 1.1, both by default. Exits 0 when every step passes.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
usage="usage: scripts/test-board.sh <pi> [1.0|1.1...]"
[ $# -ge 1 ] || { echo "$usage" >&2; exit 2; }
pi=$1
shift
: "${ZEPHYR_BASE:?set ZEPHYR_BASE to the zephyr folder of a Zephyr 4.3 workspace}"
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
versions=("$@")
[ ${#versions[@]} -gt 0 ] || versions=(1.0 1.1)
for version in "${versions[@]}"; do
  case $version in
    1.0 | 1.1) ;;
    *) echo "test-board: unknown LwM2M version $version: give 1.0 or 1.1" >&2; exit 2 ;;
  esac
done
board=stm32l476g_disco
object_id=32769
# How long each step may take to pass, in seconds: USB enumerates before the board
# registers.
step_limit=120
# The board's console: the ST-Link's serial port on the Pi.
console=/dev/ttyACM0
# OpenOCD flashes it: st-flash 1.6.1, the one Raspberry Pi OS 11 has, fails on this chip.
openocd="openocd -f board/stm32l4discovery.cfg"

out="$(mktemp -d)"
remote=""
pids=()
# Stops what a case started, here and on the Pi, by patterns that match only it: a
# pattern that matched the remote shell's own command line would kill that shell first.
stop_all() {
  if [ -n "$remote" ]; then
    # shellcheck disable=SC2016
    ssh "$pi" 'pkill -x socat; pkill -f "^cat /dev/ttyACM0"; pkill -f "^java .*dev\.iof\.connector\.leshan\.EndToEnd"' ||
      true
  fi
  for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
  for pid in "${pids[@]}"; do wait "$pid" 2>/dev/null || true; done
  pids=()
}
cleanup() {
  stop_all
  [ -z "$remote" ] || ssh "$pi" "rm -rf '$remote'" || true
  rm -rf "$out"
}
trap cleanup EXIT
fail() { echo "test-board: $1" >&2; exit 1; }
# shellcheck source=scripts/end-to-end-lib.sh
. scripts/end-to-end-lib.sh

# Builds: the server and the tool, the connector with its test classes and the jars they
# need, and the device for the board on each version.
(cd server && cargo build --locked --quiet --bins)
iof_server=server/target/debug/iof-server
iof=server/target/debug/iof
(
  cd connectors/leshan
  ./mvnw --batch-mode --quiet --no-transfer-progress test-compile \
    org.apache.maven.plugins:maven-dependency-plugin:3.8.1:copy-dependencies \
    -DincludeScope=test -DoutputDirectory="$out/connector/lib"
)
cp -r connectors/leshan/target/classes connectors/leshan/target/test-classes "$out/connector/"
for version in "${versions[@]}"; do
  extra=()
  [ "$version" = 1.0 ] || extra=(-DEXTRA_CONF_FILE=overlay-1.1.conf)
  cmake -GNinja -S tests/end-to-end/device -B "$out/device-$version" -DBOARD="$board" \
    "${extra[@]}" >"$out/device-$version.log" 2>&1 &&
    cmake --build "$out/device-$version" >>"$out/device-$version.log" 2>&1 ||
    { cat "$out/device-$version.log"; fail "the device for LwM2M $version did not build"; }
  mkdir -p "$out/connector/device-$version"
  cp "$out/device-$version/zephyr/zephyr.elf" "$out/connector/device-$version/"
done

# The connector and the images go to a new folder on the Pi.
remote="$(ssh "$pi" mktemp -d)" || fail "cannot reach the Pi at $pi"
scp -q -r "$out/connector/." "$pi:$remote/" || fail "cannot copy the connector and the images to $pi"

# step_failed <dir> <why>: prints FAIL and the case's logs.
step_failed() {
  echo "FAIL $2"
  show_logs "$1"
}

# run_case <version>: one version on the board, in a new folder. Returns 1 when a step fails.
run_case() {
  local version=$1 dir="$out/v$1"
  local what="LwM2M $version"
  mkdir "$dir"
  # Nothing runs on the board while its services start: erasing all of its flash erases
  # the flag store, so the device it is flashed with next starts fresh.
  ssh "$pi" "$openocd -c 'init; reset halt; stm32l4x mass_erase 0; shutdown'" \
    >"$dir/erase.log" 2>&1 || { cat "$dir/erase.log" >&2; step_failed "$dir" "$what: the board was not erased"; return 1; }

  # iof-server, on this machine, with the flag off for every device.
  start_server "$dir"

  # On the Pi: Leshan, which reaches iof-server through the ssh tunnel on the same port,
  # socat from the board's link to it, and the board's console, read by one reader.
  local relay_port
  relay_port="$(ssh "$pi" "python3 -c 'import socket; s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); s.bind((\"127.0.0.1\", 0)); print(s.getsockname()[1])'")"
  ssh -o ExitOnForwardFailure=yes -R "127.0.0.1:$http_port:127.0.0.1:$http_port" "$pi" \
    "exec java -cp '$remote/classes:$remote/test-classes:$remote/lib/*' dev.iof.connector.leshan.EndToEnd $relay_port $object_id http://127.0.0.1:$http_port $connector_key 0" \
    >"$dir/leshan.log" 2>&1 &
  pids+=($!)
  wait_for "$dir/leshan.log" listening "$!"
  ssh "$pi" "exec socat UDP4-LISTEN:5683,fork,reuseaddr UDP4:127.0.0.1:$relay_port" \
    >"$dir/socat.log" 2>&1 &
  pids+=($!)
  ssh "$pi" "stty -F $console 115200 raw -echo && exec stdbuf -oL cat $console" 2>&1 |
    stdbuf -oL tr -d '\r' >"$dir/device.log" &
  pids+=($!)

  # The device, flashed and started.
  ssh "$pi" "$openocd -c 'program $remote/device-$version/zephyr.elf verify reset exit'" \
    >"$dir/flash.log" 2>&1 || { cat "$dir/flash.log" >&2; step_failed "$dir" "$what: the board was not flashed"; return 1; }

  local deadline=$((SECONDS + step_limit)) mark
  until_by "$deadline" passed "$dir" "$version" off || {
    step_failed "$dir" "$what: the first flag set did not reach IoF's report with the flag off within ${step_limit}s"
    return 1
  }
  echo "PASS $what: the first flag set reached IoF at registration with the flag off"

  # The change, made while the board sleeps.
  deadline=$((SECONDS + step_limit))
  mark="$(wc -l <"$dir/device.log")"
  until_by "$deadline" logged_after "$dir/device.log" "$mark" 'e2e: asleep' || {
    step_failed "$dir" "$what: the board did not go to sleep within ${step_limit}s"
    return 1
  }
  mark="$(wc -l <"$dir/leshan.log")"
  "$iof" flag set e2e-flag on >/dev/null
  until_by "$deadline" passed "$dir" "$version" on "$mark" || {
    step_failed "$dir" "$what: the flag turned on was not run and confirmed within ${step_limit}s"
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
