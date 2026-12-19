#!/usr/bin/env bash
# Builds and tests the MQTT sample of one platform (samples/<platform>/mqtt): the program, with
# coreMQTT and that port's MQTT transport, on Linux (FreeRTOS's POSIX port, IOF-325;
# ThreadX's Linux port, IOF-326; a main loop with no operating system, IOF-327), against
# Mosquitto, the MQTT connector and iof-server, with no board.
#
# An operator turns the flag status-led on and then off: the program shows it each time,
# and IoF shows the flag confirmed, then off, with nothing pending. The broker then goes
# and comes back, and a change still reaches the program. Also: the build stops without the
# operator's key, and the program without its arguments.
#
# The broker is the mosquitto on PATH, or else Mosquitto in Docker. Needs cargo, cmake, a C
# compiler, OpenSSL 3's headers, the openssl command and python3. The first build downloads
# coreMQTT, zcbor and the kernel there is one. Usage:
# scripts/test-mqtt-sample.sh baremetal|freertos|threadx
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
case "${1:-}" in
baremetal | freertos | threadx) platform=$1 ;;
*)
  echo "usage: scripts/test-mqtt-sample.sh baremetal|freertos|threadx" >&2
  exit 2
  ;;
esac
device="$platform-1"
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
  echo "test-mqtt-sample $platform: $1" >&2
  for log in "$out"/*.log "$out"/run/*.log; do
    [ -f "$log" ] || continue
    echo "--- ${log##*/}" >&2
    tail -n 20 "$log" >&2
  done
  exit 1
}
# shellcheck source=scripts/end-to-end-lib.sh
. scripts/end-to-end-lib.sh
find_broker

# The build stops without the operator's key, which has no default (IOF-323).
if cmake -S "samples/$platform/mqtt" -B "$out/no-key" >"$out/no-key.log" 2>&1; then
  fail "the sample configured with no operator key"
fi
grep -q "Set IOF_OPERATOR_KEY" "$out/no-key.log" ||
  fail "the build with no operator key did not say to set it"
echo "PASS settings: the build stops without the operator's key"

# The public half of the key start_server signs with.
openssl ec -in protocol/vectors/keys/key-1-private.pem -pubout -outform DER 2>/dev/null |
  tail -c 65 >"$out/operator-key.bin"
cmake -S "samples/$platform/mqtt" -B "$out/build" -DIOF_OPERATOR_KEY="$out/operator-key.bin" \
  >"$out/build.log" 2>&1 &&
  cmake --build "$out/build" >>"$out/build.log" 2>&1 || fail "the sample did not build"
sample="$out/build/iof-$platform-mqtt-sample"
code=0
"$sample" >"$out/usage.log" 2>&1 || code=$?
[ "$code" = 2 ] && grep -q '^usage:' "$out/usage.log" ||
  fail "with no arguments the sample exited $code, not 2 with its usage"

(cd server && cargo build --locked --quiet --bins)
iof_server=server/target/debug/iof-server
iof=server/target/debug/iof
(cd connectors/mqtt && cargo build --locked --quiet --bin iof-mqtt-connector)
connector=connectors/mqtt/target/debug/iof-mqtt-connector

# shows <line>: whether the program's last line about the flag is that one.
shows() { [ "$(grep '^status-led: ' "$run/sample.log" 2>/dev/null | tail -n 1)" = "$1" ]; }
# iof_shows <off|confirmed>: whether IoF holds a report of the device that runs the flag
# in that state, with no set refused and nothing pending.
iof_shows() {
  "$iof" device show "$device" 2>/dev/null | report_holds status-led "$1"
}
step() { # step <what> <command...>
  local what=$1
  shift
  until_by "$((SECONDS + step_limit))" "$@" || fail "$what, not within ${step_limit}s"
}

run="$out/run"
mkdir "$run"
start_server "$run"
"$iof" flag create status-led >/dev/null
"$iof" flag set status-led off >/dev/null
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
"$sample" 127.0.0.1 "$port" iof "$device" "$run/state" "$run/retained" >"$run/sample.log" 2>&1 &
pids+=($!)

step "IoF did not show the device's first report" iof_shows off
shows "status-led: off" || fail "the program did not start with the flag off"
"$iof" flag set status-led on >/dev/null
step "the program did not show the flag on" shows "status-led: on"
step "IoF did not show the flag confirmed" iof_shows confirmed
"$iof" flag set status-led off >/dev/null
step "the program did not show the flag off" shows "status-led: off"
step "IoF did not show the flag off" iof_shows off
# Mosquitto names the protocol level a client connected with: p2 is MQTT 3.1.1.
grep -q "as $device (p2," "$run/mosquitto.log" || fail "the program did not connect on MQTT 3.1.1"
echo "PASS end to end: the flag change reaches the sample, and IoF shows its report"

kill "$broker_pid"
wait "$broker_pid" 2>/dev/null || true
step "the program did not see the broker go" grep -q '^the connection was lost' "$run/sample.log"
"$iof" flag set status-led on >/dev/null
start_broker "$run" "$port"
step "the change did not reach the program after the broker came back" shows "status-led: on"
step "IoF did not show the flag confirmed after the broker came back" iof_shows confirmed
echo "PASS reconnect: the sample subscribes and checks in again after the broker is back"
