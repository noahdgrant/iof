#!/usr/bin/env bash
# The end-to-end test (IOF-47, IOF-49; design/protocol.md, Validation): the agent on
# native_sim (tests/end-to-end/device), in Queue Mode, against the Leshan connector on
# a Leshan server (EndToEnd in connectors/lwm2m-leshan's tests) and iof-server, on LwM2M 1.0 and
# 1.1.
#
# In each case an operator sets the flag e2e-flag off for every device, then the device
# starts on an empty store, takes that set at its registration and reports it. Once IoF
# holds that report and the device has gone to sleep in Queue Mode, the operator turns the
# flag on. The change waits for the device's next registration update. The case passes when
# the change reaches the device, the device runs the flag on and confirms it, and its report
# reaches IoF: the device says flag=on report=none, and IoF says it holds a set, refused
# none, and runs the flag confirmed with nothing pending. Both must still hold a moment
# later. Leshan must have seen the device register on that LwM2M version in Queue Mode, and
# a registration update after the change.
#
# For each version a few first cases drop nothing and count the datagrams the device and
# Leshan exchanged until it passed, and the fewest counts. Then one case for each of them
# drops that datagram, once, on its way through the relay in front of Leshan, and must pass
# the same way. How many datagrams a run exchanges depends on timing: a quick run exchanges
# the number `least` gives its version below, and a slow one a few more. A case that passes
# before its datagram comes runs again. A datagram up to `least` that never comes fails the
# test, and one above it is skipped, with those after it (drop_each_datagram in
# scripts/end-to-end-lib.sh). The cases run side by side, each with a server, a connector
# and a device of its own, on ports of its own.
#
# Needs ZEPHYR_BASE (a Zephyr 4.3 workspace, see scripts/zephyr-workspace.sh), cargo, the
# JDK connectors/lwm2m-leshan/.java-version names, and python3. Logs of a failed case are shown,
# and every case's are kept (scripts/end-to-end-lib.sh, which also names the settings, such
# as how many cases run at once).
# Usage: scripts/test-end-to-end.sh [VERSION...], VERSION 1.0 or 1.1, both by default.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
# shellcheck source=scripts/checks/lib.sh
. scripts/checks/lib.sh
use_zephyr_workspace || true
: "${ZEPHYR_BASE:?$(zephyr_workspace_hint)}"
# The Leshan connector builds and runs on the JDK its .java-version pins.
use_jdk connectors/lwm2m-leshan
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
versions=("$@")
[ ${#versions[@]} -gt 0 ] || versions=(1.0 1.1)
object_id=32769
# How long one case may take to pass, in seconds.
case_limit=90
# How many cases count the datagrams, and how many times a case runs for its datagram.
attempts=3
# The datagrams every run of a version exchanges before it passes. A change to what the
# device and Leshan say to each other changes it.
declare -A least=([1.0]=16 [1.1]=14)
out="$(mktemp -d)"
pids=()
stop_all() {
  for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
  for pid in "${pids[@]}"; do wait "$pid" 2>/dev/null || true; done
  pids=()
}
trap 'stop_cases; stop_all; rm -rf "$out"' EXIT
fail() { echo "test-end-to-end: $1" >&2; exit 1; }
# shellcheck source=scripts/end-to-end-lib.sh
. scripts/end-to-end-lib.sh
e2e_dirs lwm2m

# Builds: the server and the tool, the connector with its test classes, and the device.
(cd server && cargo build --locked --quiet --bins)
iof_server=server/target/debug/iof-server
iof=server/target/debug/iof
(
  cd connectors/lwm2m-leshan
  ../../scripts/fetch-maven.sh . >/dev/null
  ./mvnw --batch-mode --quiet --no-transfer-progress test-compile \
    dependency:build-classpath \
    -Dmdep.includeScope=test -Dmdep.outputFile="$out/classpath"
)
classpath="connectors/lwm2m-leshan/target/classes:connectors/lwm2m-leshan/target/test-classes:$(cat "$out/classpath")"
for version in "${versions[@]}"; do
  case $version in
    1.0) extra=() ;;
    1.1) extra=(-DEXTRA_CONF_FILE=overlay-1.1.conf) ;;
    *) fail "unknown LwM2M version $version: give 1.0 or 1.1" ;;
  esac
  cmake -GNinja -S tests/end-to-end/device -B "$builds/device-$version" -DBOARD=native_sim \
    "${extra[@]}" >"$builds/device-$version.log" 2>&1 &&
    cmake --build "$builds/device-$version" >>"$builds/device-$version.log" 2>&1 ||
    { cat "$builds/device-$version.log"; fail "the device for LwM2M $version did not build"; }
done

# failed <dir> <why>: shows a case's logs and fails the test.
failed() {
  show_logs "$1"
  fail "$2"
}

# run_case <dir> <version> <drop>: one case, in a new folder. It writes the number of
# datagrams carried before it passed to <dir>/carried. A case that does not pass shows its
# logs and fails the test. It runs in this shell, never in a subshell, so that fail ends
# the test and the trap stops what it started.
run_case() {
  local dir=$1 version=$2 drop=$3
  local what="LwM2M $version, dropping datagram $drop"
  mkdir "$dir"
  local relay_port
  relay_port="$(free_port SOCK_DGRAM)"
  start_server "$dir"

  java -cp "$classpath" dev.iof.connector.leshan.EndToEnd "$relay_port" "$object_id" \
    "$IOF_SERVER" "$connector_key" "$drop" >"$dir/leshan.log" 2>&1 &
  pids+=($!)
  wait_for "$dir/leshan.log" listening "$!"
  "$builds/device-$version/zephyr/zephyr.exe" --flash="$dir/flash.bin" --flash_erase \
    -testargs "coap://127.0.0.1:$relay_port" >"$dir/device.log" 2>&1 &
  pids+=($!)

  local deadline=$((SECONDS + case_limit)) mark carried=""
  # The first set, at registration.
  until_by "$deadline" passed "$dir" "$version" off ||
    failed "$dir" "$what: the first flag set did not reach IoF's report within ${case_limit}s"
  # The change, made while the device sleeps.
  mark="$(wc -l <"$dir/device.log")"
  until_by "$deadline" logged_after "$dir/device.log" "$mark" 'e2e: asleep' ||
    failed "$dir" "$what: the device did not go to sleep within ${case_limit}s"
  mark="$(wc -l <"$dir/leshan.log")"
  "$iof" flag set e2e-flag on >/dev/null
  while [ -z "$carried" ]; do
    until_by "$deadline" passed "$dir" "$version" on "$mark" ||
      failed "$dir" "$what: the flag change did not reach the device within ${case_limit}s"
    carried="$(grep -c '^relay: #' "$dir/leshan.log")"
    # pause: still so a moment later, as nothing that was on its way changed it.
    sleep 2
    passed "$dir" "$version" on "$mark" || carried=""
  done
  stop_all
  echo "$carried" >"$dir/carried"
}

for version in "${versions[@]}"; do
  drop_each_datagram "$version" "${least[$version]}"
done
