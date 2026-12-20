#!/usr/bin/env bash
# The Azure IoT Hub device twin end-to-end test (IOF-62, IOF-137, IOF-140, IOF-141;
# design/azure-twin.md, Validation): the agent on native_sim in the MQTT transport's twin
# mode (tests/end-to-end/mqtt-device with overlay-twin.conf), Mosquitto, the stand-in for
# IoT Hub and the connector (connectors/azure-twin), and iof-server, on MQTT 3.1.1 and 5. It
# never touches an Azure account.
#
# In each case an operator sets the flag e2e-flag off for every device, then the device
# starts on an empty store, asks for its full twin, checks in with a reported patch, takes
# that set from a desired patch and reports it. Once IoF holds that report, the operator
# turns the flag on. The case passes when the change reaches the device at a later
# check-in, the device runs the flag on and confirms it, and its report reaches IoF: the
# device says flag=on report=none, and IoF says it holds a set, refused none, and runs the
# flag confirmed with nothing pending. Mosquitto must have seen the device connect on that
# MQTT version.
#
# The broker is the mosquitto on PATH, or else Mosquitto in Docker (scripts/end-to-end-lib.sh).
# Needs ZEPHYR_BASE (a Zephyr 4.3 workspace, see scripts/zephyr-workspace.sh), cargo and
# python3. Logs of a failed case are shown.
# Usage: scripts/test-end-to-end-azure-twin.sh [VERSION...], VERSION 3.1.1 or 5, both by default.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
# shellcheck source=scripts/checks/lib.sh
. scripts/checks/lib.sh
use_zephyr_workspace || true
: "${ZEPHYR_BASE:?$(zephyr_workspace_hint)}"
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
versions=("$@")
[ ${#versions[@]} -gt 0 ] || versions=(3.1.1 5)
# How long one case may take to pass, in seconds.
case_limit=90
out="$(mktemp -d)"
pids=()
containers=()
stop_all() {
  for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
  for pid in "${pids[@]}"; do wait "$pid" 2>/dev/null || true; done
  for container in "${containers[@]}"; do docker rm -f "$container" >/dev/null 2>&1 || true; done
  pids=()
  containers=()
}
trap 'stop_all; rm -rf "$out"' EXIT
fail() { echo "test-end-to-end-azure-twin: $1" >&2; exit 1; }
# shellcheck source=scripts/end-to-end-lib.sh
. scripts/end-to-end-lib.sh
e2e_dirs azure-twin

find_broker

# Builds: the server and the tool, the connector and the stand-in, and the device.
(cd server && cargo build --locked --quiet --bins)
iof_server=server/target/debug/iof-server
iof=server/target/debug/iof
(cd connectors/azure-twin && cargo build --locked --quiet --bin iof-azure-twin-connector --bin iof-azure-twin-stand-in)
connector=connectors/azure-twin/target/debug/iof-azure-twin-connector
stand_in=connectors/azure-twin/target/debug/iof-azure-twin-stand-in
# The stand-in's own hub: the connector signs its REST calls with this key, and nothing
# else has it.
hub_key="$(head -c 32 /dev/urandom | base64)"
export IOTHUB_CONNECTION_STRING="HostName=fleet.azure-devices.net;SharedAccessKeyName=service;SharedAccessKey=$hub_key"
for version in "${versions[@]}"; do
  case $version in
    3.1.1) conf=overlay-twin.conf ;;
    5) conf="overlay-5.conf;overlay-twin.conf" ;;
    *) fail "unknown MQTT version $version: give 3.1.1 or 5" ;;
  esac
  cmake -GNinja -S tests/end-to-end/mqtt-device -B "$builds/device-$version" -DBOARD=native_sim \
    "-DEXTRA_CONF_FILE=$conf" >"$builds/device-$version.log" 2>&1 &&
    cmake --build "$builds/device-$version" >>"$builds/device-$version.log" 2>&1 ||
    { cat "$builds/device-$version.log"; fail "the device for MQTT $version did not build"; }
done

# failed <dir> <why>: shows a case's logs and fails the test.
failed() {
  for log in device.log mosquitto.log stand-in.log connector.log iof-server.log device.json; do
    echo "--- $log"
    cat "$1/$log" 2>/dev/null || true
  done >&2
  fail "$2"
}

# run_case <dir> <version>: one case, in a new folder. It runs in this shell, never in a
# subshell, so that fail ends the test and the trap stops what it started.
run_case() {
  local dir=$1 version=$2
  local what="Azure IoT Hub device twin on MQTT $version"
  mkdir "$dir"
  local mqtt_port
  mqtt_port="$(free_port SOCK_STREAM)"
  start_server "$dir"

  start_broker "$dir" "$mqtt_port"
  local hub_port
  hub_port="$(free_port SOCK_STREAM)"
  "$stand_in" --listen "127.0.0.1:$hub_port" --broker "127.0.0.1:$mqtt_port" --device-id dev-1 \
    >"$dir/stand-in.log" 2>&1 &
  pids+=($!)
  # The device's GET and reported patches reach no one until the stand-in subscribes.
  wait_for "$dir/stand-in.log" subscribed "$!"
  IOF_CONNECTOR_KEY="$connector_key" "$connector" --stand-in-feed "http://127.0.0.1:$hub_port" \
    --hub-url "http://127.0.0.1:$hub_port" --key iof --max-desired-bytes 4096 \
    --iof-url "$IOF_SERVER" --retry-ms 100 --retry-max-ms 1000 --timeout-ms 10000 \
    >"$dir/connector.log" 2>&1 &
  pids+=($!)
  # The connector reads the change feed from its first event, so the device need not wait.
  wait_for "$dir/connector.log" "reading the change feed" "$!"
  "$builds/device-$version/zephyr/zephyr.exe" --flash="$dir/flash.bin" --flash_erase \
    -testargs 127.0.0.1 "$mqtt_port" >"$dir/device.log" 2>&1 &
  pids+=($!)

  local deadline=$((SECONDS + case_limit))
  until_by "$deadline" device_passed "$dir" off ||
    failed "$dir" "$what: the first flag set did not reach IoF's report within ${case_limit}s"
  "$iof" flag set e2e-flag on >/dev/null
  until_by "$deadline" device_passed "$dir" on ||
    failed "$dir" "$what: the flag change did not reach the device within ${case_limit}s"
  # Mosquitto names the protocol level a client connected with: p2 is 3.1.1, p5 is 5.
  local level
  case $version in 3.1.1) level=p2 ;; 5) level=p5 ;; esac
  grep -q "as dev-1 ($level," "$dir/mosquitto.log" ||
    failed "$dir" "$what: the device did not connect on MQTT $version"
  grep -q 'Received PUBLISH from dev-1 .*\$iothub/twin/GET/' "$dir/mosquitto.log" ||
    failed "$dir" "$what: the device did not ask for its full twin"
  grep -q 'Received PUBLISH from dev-1 .*\$iothub/twin/PATCH/properties/reported/' "$dir/mosquitto.log" ||
    failed "$dir" "$what: the device did not check in through its twin"
  stop_all
}

for version in "${versions[@]}"; do
  run_case "$cases/v$version" "$version"
  echo "PASS Azure IoT Hub device twin on MQTT $version"
done
