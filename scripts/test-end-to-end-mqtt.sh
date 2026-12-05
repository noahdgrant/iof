#!/usr/bin/env bash
# The MQTT end-to-end test (IOF-62, IOF-137; design: MQTT v1, Validation): the agent on
# native_sim (tests/end-to-end/mqtt-device), Mosquitto, the MQTT example connector
# (connectors/mqtt-example) and iof-server, on MQTT 3.1.1 and 5.
#
# In each case an operator sets the flag e2e-flag off for every device, then the device
# starts on an empty store, checks in, takes that set and reports it. Once IoF holds that
# report, the operator turns the flag on. The case passes when the change reaches the
# device at a later check-in, the device runs the flag on and confirms it, and its report
# reaches IoF: the device says flag=on report=none, and IoF says it holds a set, refused
# none, and runs the flag confirmed with nothing pending. Mosquitto must have seen the
# device connect on that MQTT version.
#
# The broker is the mosquitto on PATH, or else Mosquitto in Docker, by the digest the
# connector's own tests use. Needs ZEPHYR_BASE (a Zephyr 4.3 workspace, see
# scripts/zephyr-workspace.sh), cargo and python3. Logs of a failed case are shown.
# Usage: scripts/test-end-to-end-mqtt.sh [VERSION...], VERSION 3.1.1 or 5, both by default.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
: "${ZEPHYR_BASE:?set ZEPHYR_BASE to the zephyr folder of a Zephyr 4.3 workspace}"
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
versions=("$@")
[ ${#versions[@]} -gt 0 ] || versions=(3.1.1 5)
mosquitto_image="eclipse-mosquitto@sha256:81a6193ae693942a3231cd3ac52875b02b7e3a19da671b2fb4b55cc874c5b279"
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
fail() { echo "test-end-to-end-mqtt: $1" >&2; exit 1; }
free_port() {
  python3 -c 'import socket
s = socket.socket()
s.bind(("127.0.0.1", 0))
print(s.getsockname()[1])'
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

if command -v mosquitto >/dev/null; then
  broker=local
elif docker info >/dev/null 2>&1; then
  broker=docker
else
  fail "needs mosquitto on PATH, or Docker running"
fi

# Builds: the server and the tool, the connector, and the device.
(cd server && cargo build --locked --quiet --bins)
iof_server=server/target/debug/iof-server
iof=server/target/debug/iof
(cd connectors/mqtt-example && cargo build --locked --quiet --bin iof-mqtt-connector)
connector=connectors/mqtt-example/target/debug/iof-mqtt-connector
for version in "${versions[@]}"; do
  case $version in
    3.1.1) extra=() ;;
    5) extra=(-DEXTRA_CONF_FILE=overlay-5.conf) ;;
    *) fail "unknown MQTT version $version: give 3.1.1 or 5" ;;
  esac
  cmake -GNinja -S tests/end-to-end/mqtt-device -B "$out/device-$version" -DBOARD=native_sim \
    "${extra[@]}" >"$out/device-$version.log" 2>&1 &&
    cmake --build "$out/device-$version" >>"$out/device-$version.log" 2>&1 ||
    { cat "$out/device-$version.log"; fail "the device for MQTT $version did not build"; }
done

# start_broker <dir> <port>: Mosquitto on 127.0.0.1:<port>, logging every packet.
start_broker() {
  local dir=$1 port=$2
  if [ "$broker" = local ]; then
    printf 'listener %s 127.0.0.1\nallow_anonymous true\n' "$port" >"$dir/mosquitto.conf"
    mosquitto -v -c "$dir/mosquitto.conf" >"$dir/mosquitto.log" 2>&1 &
  else
    local name="iof-e2e-mqtt-$$-$port"
    containers+=("$name")
    docker run --rm --name "$name" --publish "127.0.0.1:$port:1883" "$mosquitto_image" \
      mosquitto -v -c /mosquitto-no-auth.conf >"$dir/mosquitto.log" 2>&1 &
  fi
  pids+=($!)
  wait_for "$dir/mosquitto.log" "running" "$!"
}

# passed <dir> <off|on>: whether the device and IoF both say the flag runs off, or on and
# confirmed, with nothing left to deliver.
passed() {
  grep 'e2e: state' "$1/device.log" | tail -n 1 | grep -q "flag=$2 report=none" &&
    "$iof" device show dev-1 >"$1/device.json" 2>/dev/null &&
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

# failed <dir> <why>: shows a case's logs and fails the test.
failed() {
  for log in device.log mosquitto.log connector.log iof-server.log device.json; do
    echo "--- $log"
    cat "$1/$log" 2>/dev/null || true
  done >&2
  fail "$2"
}

# run_case <dir> <version>: one case, in a new folder. It runs in this shell, never in a
# subshell, so that fail ends the test and the trap stops what it started.
run_case() {
  local dir=$1 version=$2
  local what="MQTT $version"
  mkdir "$dir"
  local http_port mqtt_port
  http_port="$(free_port)"
  mqtt_port="$(free_port)"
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
  "$iof_server" init "$dir/iof.toml" e2e >"$dir/operator-key" 2>/dev/null
  "$iof_server" serve "$dir/iof.toml" >/dev/null 2>"$dir/iof-server.log" &
  pids+=($!)
  wait_for "$dir/iof-server.log" serving "$!"
  export IOF_SERVER="http://127.0.0.1:$http_port" IOF_KEY
  IOF_KEY="$(cat "$dir/operator-key")"
  local connector_key
  connector_key="$("$iof" key new mqtt connector | python3 -c 'import json, sys; print(json.load(sys.stdin)["key"])')"
  "$iof" flag new e2e-flag >/dev/null
  "$iof" flag set e2e-flag off >/dev/null

  start_broker "$dir" "$mqtt_port"
  IOF_CONNECTOR_KEY="$connector_key" "$connector" --broker "127.0.0.1:$mqtt_port" \
    --client-id e2e-connector --keep-alive-s 30 --max-packet-bytes 65536 --topic-root iof \
    --iof-url "$IOF_SERVER" --retry-ms 100 --retry-max-ms 1000 --timeout-ms 10000 \
    >"$dir/connector.log" 2>&1 &
  pids+=($!)
  # The broker drops a check-in no one subscribes to, so the device starts once the
  # connector's subscription stands.
  wait_for "$dir/mosquitto.log" "Sending SUBACK to e2e-connector" "$!"
  "$out/device-$version/zephyr/zephyr.exe" --flash="$dir/flash.bin" --flash_erase \
    -testargs 127.0.0.1 "$mqtt_port" >"$dir/device.log" 2>&1 &
  pids+=($!)

  local deadline=$((SECONDS + case_limit))
  until_by "$deadline" passed "$dir" off ||
    failed "$dir" "$what: the first flag set did not reach IoF's report within ${case_limit}s"
  "$iof" flag set e2e-flag on >/dev/null
  until_by "$deadline" passed "$dir" on ||
    failed "$dir" "$what: the flag change did not reach the device within ${case_limit}s"
  # Mosquitto names the protocol level a client connected with: p2 is 3.1.1, p5 is 5.
  local level
  case $version in 3.1.1) level=p2 ;; 5) level=p5 ;; esac
  grep -q "as dev-1 ($level," "$dir/mosquitto.log" ||
    failed "$dir" "$what: the device did not connect on MQTT $version"
  stop_all
}

for version in "${versions[@]}"; do
  run_case "$out/v$version" "$version"
  echo "PASS MQTT $version"
done
