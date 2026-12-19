#!/usr/bin/env bash
# The MQTT transport of Rust firmware end to end (IOF-328; design/transports.md,
# Validation): the crate agent/rust/mqtt-link on the real core, with the Embassy sample's
# session, on this computer (agent/rust/mqtt-link/examples/mqtt_device.rs), against
# Mosquitto, the MQTT connector and iof-server, with no board.
#
# An operator turns the flag fast-boot on and then off: the device shows it each time, and
# IoF shows the flag confirmed, then off, with nothing pending. The broker then goes and
# comes back, and a change still reaches the device.
#
# The broker is the mosquitto on PATH, or else Mosquitto in Docker. Needs cargo, a C
# compiler, the openssl command and python3. Usage: scripts/test-rust-mqtt.sh
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
# The vectors' device, which the test platform is.
device=dev-1
# How long one step may take to pass, in seconds.
step_limit=60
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
fail() {
  echo "test-rust-mqtt: $1" >&2
  for log in "$out"/run/*.log; do
    [ -f "$log" ] || continue
    echo "--- ${log##*/}" >&2
    tail -n 20 "$log" >&2
  done
  exit 1
}
# shellcheck source=scripts/end-to-end-lib.sh
. scripts/end-to-end-lib.sh
find_broker

(cd server && cargo build --locked --quiet --bins)
iof_server=server/target/debug/iof-server
iof=server/target/debug/iof
(cd connectors/mqtt && cargo build --locked --quiet --bin iof-mqtt-connector)
connector=connectors/mqtt/target/debug/iof-mqtt-connector
(cd agent/rust && cargo build --locked --quiet -p iof-mqtt-link --example mqtt_device)
program=agent/rust/target/debug/examples/mqtt_device

# shows <line>: whether the device's last line about the flag is that one.
shows() { [ "$(grep '^fast-boot: ' "$run/device.log" 2>/dev/null | tail -n 1)" = "$1" ]; }
# iof_shows <off|confirmed>: whether IoF holds a report of the device that runs the flag
# in that state, with no set refused and nothing pending.
iof_shows() {
  "$iof" device show "$device" 2>/dev/null | report_holds fast-boot "$1"
}
step() { # step <what> <command...>
  local what=$1
  shift
  until_by "$((SECONDS + step_limit))" "$@" || fail "$what, not within ${step_limit}s"
}

run="$out/run"
mkdir "$run"
start_server "$run"
"$iof" flag create fast-boot >/dev/null
"$iof" flag set fast-boot off >/dev/null
port="$(free_port SOCK_STREAM)"
start_broker "$run" "$port"
broker_pid=${pids[-1]}
IOF_CONNECTOR_KEY="$connector_key" "$connector" --broker "127.0.0.1:$port" \
  --client-id iof-connector --keep-alive-s 30 --max-packet-bytes 65536 --topic-root iof \
  --iof-url "$IOF_SERVER" --retry-ms 100 --retry-max-ms 1000 --timeout-ms 10000 \
  >"$run/connector.log" 2>&1 &
pids+=($!)
# The broker drops a check-in no one subscribes to.
wait_for "$run/mosquitto.log" "Sending SUBACK to iof-connector" "$!"
"$program" "127.0.0.1:$port" iof >"$run/device.log" 2>&1 &
pids+=($!)

step "IoF did not show the device's first report" iof_shows off
shows "fast-boot: off" || fail "the device did not start with the flag off"
"$iof" flag set fast-boot on >/dev/null
step "the device did not show the flag on" shows "fast-boot: on"
step "IoF did not show the flag confirmed" iof_shows confirmed
"$iof" flag set fast-boot off >/dev/null
step "the device did not show the flag off" shows "fast-boot: off"
step "IoF did not show the flag off" iof_shows off
# Mosquitto names the protocol level a client connected with: p5 is MQTT 5.
grep -q "as $device (p5," "$run/mosquitto.log" || fail "the device did not connect on MQTT 5"
echo "PASS end to end: the flag change reaches the Rust device, and IoF shows its report"

kill "$broker_pid"
wait "$broker_pid" 2>/dev/null || true
step "the device did not see the broker go" grep -q '^session ended' "$run/device.log"
"$iof" flag set fast-boot on >/dev/null
start_broker "$run" "$port"
step "the change did not reach the device after the broker came back" shows "fast-boot: on"
step "IoF did not show the flag confirmed after the broker came back" iof_shows confirmed
echo "PASS reconnect: the device subscribes and checks in again after the broker is back"
