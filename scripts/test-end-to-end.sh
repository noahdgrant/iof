#!/usr/bin/env bash
# The end-to-end test (IOF-47, IOF-49; protocol design 1.1, Validation): the agent on
# native_sim (tests/end-to-end/device), in Queue Mode, against the reference connector on
# a Leshan server (EndToEnd in connectors/leshan's tests) and iof-server, on LwM2M 1.0 and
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
# For each version a first case drops nothing and counts the datagrams the device and
# Leshan exchanged until it passed. Then one case for each of them drops that datagram,
# once, on its way through the relay in front of Leshan, and must pass the same way. How
# many datagrams a run exchanges depends on timing, so a case that passes before its
# datagram comes runs again, and one that never sees it fails the test.
#
# Needs ZEPHYR_BASE (a Zephyr 4.3 workspace, see scripts/zephyr-workspace.sh), cargo, the
# JDK connectors/leshan/.java-version names, and python3. Logs of a failed case are shown.
# Usage: scripts/test-end-to-end.sh [VERSION...], VERSION 1.0 or 1.1, both by default.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
: "${ZEPHYR_BASE:?set ZEPHYR_BASE to the zephyr folder of a Zephyr 4.3 workspace}"
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
versions=("$@")
[ ${#versions[@]} -gt 0 ] || versions=(1.0 1.1)
object_id=32769
# How long one case may take to pass, in seconds.
case_limit=90
# How many times a case runs before a datagram it never saw fails the test.
attempts=3
out="$(mktemp -d)"
pids=()
stop_all() {
  for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
  for pid in "${pids[@]}"; do wait "$pid" 2>/dev/null || true; done
  pids=()
}
trap 'stop_all; rm -rf "$out"' EXIT
fail() { echo "test-end-to-end: $1" >&2; exit 1; }
free_port() {
  python3 -c 'import socket, sys
s = socket.socket(socket.AF_INET, getattr(socket, sys.argv[1]))
s.bind(("127.0.0.1", 0))
print(s.getsockname()[1])' "$1"
}
# wait_for <file> <text> <pid>: waits until the file holds the text, or the process ends.
wait_for() {
  until grep -q "$2" "$1" 2>/dev/null; do
    kill -0 "$3" 2>/dev/null || { cat "$1" >&2; fail "$1 ended before it printed: $2"; }
    sleep 0.1
  done
}
# until_by <deadline> <command...>: runs the command each half second until it succeeds;
# fails once SECONDS reaches the deadline.
until_by() {
  local deadline=$1
  shift
  until "$@"; do
    [ "$SECONDS" -lt "$deadline" ] || return 1
    sleep 0.5
  done
}
# logged_after <file> <line> <text>: whether a line of the file after that one is the text.
logged_after() { tail -n "+$(($2 + 1))" "$1" | grep -qx "$3"; }

# Builds: the server and the tool, the connector with its test classes, and the device.
(cd server && cargo build --locked --quiet --bins)
iof_server=server/target/debug/iof-server
iof=server/target/debug/iof
(
  cd connectors/leshan
  ./mvnw --batch-mode --quiet --no-transfer-progress test-compile \
    org.apache.maven.plugins:maven-dependency-plugin:3.8.1:build-classpath \
    -Dmdep.includeScope=test -Dmdep.outputFile="$out/classpath"
)
classpath="connectors/leshan/target/classes:connectors/leshan/target/test-classes:$(cat "$out/classpath")"
for version in "${versions[@]}"; do
  case $version in
    1.0) extra=() ;;
    1.1) extra=(-DEXTRA_CONF_FILE=overlay-1.1.conf) ;;
    *) fail "unknown LwM2M version $version: give 1.0 or 1.1" ;;
  esac
  cmake -GNinja -S tests/end-to-end/device -B "$out/device-$version" -DBOARD=native_sim \
    "${extra[@]}" >"$out/device-$version.log" 2>&1 &&
    cmake --build "$out/device-$version" >>"$out/device-$version.log" 2>&1 ||
    { cat "$out/device-$version.log"; fail "the device for LwM2M $version did not build"; }
done

# passed <dir> <version> <off|on> [<line>]: whether the device registered on that LwM2M
# version in Queue Mode, and the device and IoF both say the flag runs off, or on and
# confirmed, with nothing left to deliver. With a line, Leshan must also have logged a
# registration update after that line of its log.
passed() {
  grep -q "^registered lwm2m=$2 queue-mode=true$" "$1/leshan.log" &&
    { [ -z "${4:-}" ] || logged_after "$1/leshan.log" "$4" updated; } &&
    grep 'e2e: state' "$1/device.log" | tail -n 1 | grep -q "flag=$3 report=none" &&
    IOF_SERVER="$(cat "$1/url")" IOF_KEY="$(cat "$1/operator-key")" "$iof" device show dev-1 \
      >"$1/device.json" 2>/dev/null &&
    python3 - "$1/device.json" "$3" <<'PY'
import json, sys
device = json.load(open(sys.argv[1]))
flag = next(f for f in device["flags"] if f["name"] == "e2e-flag")
state = {"off": "off", "on": "confirmed"}[sys.argv[2]]
ok = (device["held_set"] is not None and device["refusal"] is None
      and flag["state"] == state and not flag["pending"])
sys.exit(0 if ok else 1)
PY
}

# failed <dir> <why>: shows a case's logs and fails the test.
failed() {
  for log in device.log leshan.log iof-server.log device.json; do
    echo "--- $log"
    cat "$1/$log" 2>/dev/null || true
  done >&2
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
  local http_port relay_port
  http_port="$(free_port SOCK_STREAM)"
  relay_port="$(free_port SOCK_DGRAM)"
  cp protocol/vectors/keys/key-1-private.pem "$dir/signing-key.pem"
  chmod 600 "$dir/signing-key.pem"
  cat >"$dir/iof.toml" <<EOF
listen = "127.0.0.1:$http_port"
database = "$dir/iof.db"
insecure_http = true
max_body_bytes = 65536
request_timeout_seconds = 30
rate_limit_requests = 10000
rate_limit_window_seconds = 60

[signer]
kind = "file"
path = "$dir/signing-key.pem"
key_id = 1
EOF
  echo "http://127.0.0.1:$http_port" >"$dir/url"
  "$iof_server" init "$dir/iof.toml" e2e >"$dir/operator-key" 2>/dev/null
  "$iof_server" serve "$dir/iof.toml" >/dev/null 2>"$dir/iof-server.log" &
  pids+=($!)
  wait_for "$dir/iof-server.log" serving "$!"
  export IOF_SERVER="http://127.0.0.1:$http_port" IOF_KEY
  IOF_KEY="$(cat "$dir/operator-key")"
  local connector_key
  connector_key="$("$iof" key new leshan connector | python3 -c 'import json, sys; print(json.load(sys.stdin)["key"])')"
  "$iof" flag new e2e-flag >/dev/null
  "$iof" flag set e2e-flag off >/dev/null

  java -cp "$classpath" dev.iof.connector.leshan.EndToEnd "$relay_port" "$object_id" \
    "$IOF_SERVER" "$connector_key" "$drop" >"$dir/leshan.log" 2>&1 &
  pids+=($!)
  wait_for "$dir/leshan.log" listening "$!"
  "$out/device-$version/zephyr/zephyr.exe" --flash="$dir/flash.bin" --flash_erase \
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
    # Still so a moment later: nothing that was on its way changed it.
    sleep 2
    passed "$dir" "$version" on "$mark" || carried=""
  done
  stop_all
  echo "$carried" >"$dir/carried"
}

for version in "${versions[@]}"; do
  run_case "$out/v$version-drop0" "$version" 0
  count="$(cat "$out/v$version-drop0/carried")"
  echo "PASS LwM2M $version, nothing dropped: $count datagrams"
  for drop in $(seq 1 "$count"); do
    dropped=""
    for attempt in $(seq 1 "$attempts"); do
      dir="$out/v$version-drop$drop-$attempt"
      run_case "$dir" "$version" "$drop"
      dropped="$(grep -m1 DROPPED "$dir/leshan.log" | sed 's/^relay: //; s/ DROPPED$//')" || true
      [ -z "$dropped" ] || break
      echo "AGAIN LwM2M $version, dropping datagram $drop: the case passed before it came"
    done
    [ -n "$dropped" ] ||
      fail "LwM2M $version, dropping datagram $drop: it never came in $attempts runs"
    echo "PASS LwM2M $version, dropping $dropped"
  done
done
