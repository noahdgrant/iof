# shellcheck shell=bash disable=SC2034,SC2154
# What the end-to-end tests share, sourced by scripts/test-end-to-end.sh (the device on
# native_sim), scripts/test-board.sh and scripts/test-board-mqtt.sh (the device on the board
# of the hardware tests): the helpers, iof-server with the flag off for every device, and
# the test that a step passed, so all mean the same by it. scripts/test-end-to-end-serial.sh,
# scripts/test-end-to-end-mqtt.sh, the sample tests and the BLE tests source it too.
#
# The script that sources it defines fail <why>, which ends the test, the array pids, of
# the processes it stops after a case, and iof_server and iof, the paths of the two
# tools. It sets http_port and connector_key for that script (SC2034), and reads what that
# script defines (SC2154).
#
# The tests on native_sim build in e2e_dirs' $builds and put each case's folder and log in
# its $cases:
#
#   IOF_E2E_JOBS       how many cases run at once (side_by_side), the machine's cores when
#                      unset
#   IOF_E2E_LOGS       the folder the cases' logs are kept in, build/end-to-end-logs when
#                      unset; a test empties its own folder there as it starts
#   IOF_E2E_BUILD_DIR  a folder to build the devices in and keep them, as CI does to cache
#                      them; unset, they go in the test's temporary folder

# e2e_dirs <test>: sets builds, cases and port_dir for the test of that name, which has set
# out to its temporary folder.
e2e_dirs() {
  builds="$out"
  if [ -n "${IOF_E2E_BUILD_DIR:-}" ]; then
    builds="$(realpath -m "$IOF_E2E_BUILD_DIR")/$1"
  fi
  cases="$(realpath -m "${IOF_E2E_LOGS:-build/end-to-end-logs}")/$1"
  port_dir="$out/ports"
  rm -rf "$cases"
  mkdir -p "$builds" "$cases" "$port_dir"
}

# free_port <SOCK_STREAM|SOCK_DGRAM>: a port on 127.0.0.1 that is free now. With port_dir
# set, no call gives a port another was given, so cases that run at once keep apart. It
# takes one below those the kernel hands out by itself, when there is room below them, so
# that no other socket takes it before its program binds it.
free_port() {
  python3 -I -c 'import os, random, socket, sys
kind, taken = getattr(socket, sys.argv[1]), sys.argv[2]
try:
    low = int(open("/proc/sys/net/ipv4/ip_local_port_range").read().split()[0])
except OSError:
    low = 0
ports = list(range(10000, low)) if low > 20000 else [0] * 1000
random.shuffle(ports)
for port in ports:
    s = socket.socket(socket.AF_INET, kind)
    try:
        s.bind(("127.0.0.1", port))
        port = s.getsockname()[1]
        if taken:
            os.mkdir(os.path.join(taken, str(port)))
    except OSError:
        continue
    finally:
        s.close()
    print(port)
    sys.exit(0)
sys.exit("no free port")' "$1" "${port_dir:-}"
}

# case_jobs: how many cases run at once.
case_jobs() {
  local jobs=${IOF_E2E_JOBS:-$(nproc)}
  [[ $jobs =~ ^[1-9][0-9]*$ ]] ||
    fail "IOF_E2E_JOBS must be a number of cases to run at once, not '$jobs'"
  echo "$jobs"
}

# The cases side_by_side has started, which stop_cases stops.
case_pids=()

# stop_cases: stops the cases still running, each of which stops what it started. A test
# that uses side_by_side runs it as it ends.
stop_cases() {
  local pid
  for pid in "${case_pids[@]}"; do kill "$pid" 2>/dev/null || true; done
  for pid in "${case_pids[@]}"; do wait "$pid" 2>/dev/null || true; done
  case_pids=()
}

# side_by_side <prefix> <command> <arg>...: the case <prefix>-<arg> runs <command> <arg>,
# for each arg, at most case_jobs at once. Each case runs in a subshell of its own, with
# pids empty, so what it starts and exports no other case sees, and the script's stop_all
# runs as it ends. Its output is kept in $cases/<prefix>-<arg>.log and printed whole, in
# the order given. Every case runs, even after one has failed, and then the test fails,
# naming those that did. Call it as a plain command, never in a condition, where a case
# would run on past a failing command.
side_by_side() {
  local prefix=$1 command=$2 jobs arg name running=0 printed=0 failed=()
  shift 2
  local args=("$@")
  jobs="$(case_jobs)" || { echo "$jobs"; exit 1; }
  # print_ended: the output of the cases that have ended, up to the first that has not.
  print_ended() {
    local name code
    while [ "$printed" -lt "${#args[@]}" ]; do
      name="$prefix-${args[printed]}"
      [ -s "$cases/$name.status" ] || break
      cat "$cases/$name.log"
      read -r code <"$cases/$name.status"
      [ "$code" = 0 ] || failed+=("$name")
      printed=$((printed + 1))
    done
  }
  for arg in "${args[@]}"; do
    rm -f "$cases/$prefix-$arg.status"
  done
  for arg in "${args[@]}"; do
    if [ "$running" -ge "$jobs" ]; then
      wait -n || true
      running=$((running - 1))
      print_ended
    fi
    (
      pids=()
      case_pids=()
      trap 'code=$?; stop_all; echo "$code" >"$cases/$prefix-$arg.status"' EXIT
      trap 'exit 143' TERM
      set -e
      "$command" "$arg"
    ) >"$cases/$prefix-$arg.log" 2>&1 &
    case_pids+=($!)
    running=$((running + 1))
  done
  while [ "$running" -gt 0 ]; do
    wait -n || true
    running=$((running - 1))
    print_ended
  done
  case_pids=()
  # A case with no status was killed before it could say how it ended.
  while [ "$printed" -lt "${#args[@]}" ]; do
    name="$prefix-${args[printed]}"
    [ -s "$cases/$name.status" ] || echo 137 >"$cases/$name.status"
    print_ended
  done
  [ "${#failed[@]}" -eq 0 ] || fail "failed: ${failed[*]}"
}

# wait_for <file> <text> <pid>: waits until the file holds the text, or the process ends.
wait_for() {
  until grep -q "$2" "$1" 2>/dev/null; do
    kill -0 "$3" 2>/dev/null || { cat "$1" >&2; fail "$1 ended before it printed: $2"; }
    # pause: a file tells no shell when it grows.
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
    # pause: what the command asks tells nobody when it changes.
    sleep 0.5
  done
}

# logged_after <file> <line> <text>: whether a line of the file after that one is the text.
logged_after() { tail -n "+$(($2 + 1))" "$1" | grep -qx "$3"; }

# The MQTT tests' broker: the mosquitto on PATH, or else Mosquitto in Docker, by the digest
# the MQTT connector's own tests use. The script that uses it also defines the array
# containers, of those it removes after a case.
mosquitto_image="eclipse-mosquitto@sha256:81a6193ae693942a3231cd3ac52875b02b7e3a19da671b2fb4b55cc874c5b279"

# find_broker: sets broker to local or docker, for start_broker, or ends the test.
find_broker() {
  if command -v mosquitto >/dev/null; then
    broker=local
  elif docker info >/dev/null 2>&1; then
    broker=docker
    # Pulled first, where a registry's bad moment is tried again; docker run tries nothing
    # again.
    scripts/retry.sh docker pull -q "$mosquitto_image" >/dev/null
  else
    fail "needs mosquitto on PATH, or Docker running"
  fi
}

# start_broker <dir> <port>: Mosquitto on 127.0.0.1:<port>, logging every packet to
# <dir>/mosquitto.log.
start_broker() {
  local dir=$1 port=$2
  if [ "$broker" = local ]; then
    printf 'listener %s 127.0.0.1\nallow_anonymous true\n' "$port" >"$dir/mosquitto.conf"
    mosquitto -v -c "$dir/mosquitto.conf" >"$dir/mosquitto.log" 2>&1 &
  else
    local name="iof-e2e-mqtt-$$-$port-${#containers[@]}"
    containers+=("$name")
    docker run --rm --name "$name" --publish "127.0.0.1:$port:1883" "$mosquitto_image" \
      mosquitto -v -c /mosquitto-no-auth.conf >"$dir/mosquitto.log" 2>&1 &
  fi
  pids+=($!)
  wait_for "$dir/mosquitto.log" "running" "$!"
}

# start_server <dir>: starts iof-server in that folder on 127.0.0.1, with an operator, a
# connector key and the flag e2e-flag set off for every device. It sets http_port, the
# port it listens on, and connector_key, and exports IOF_SERVER and IOF_KEY for iof.
start_server() {
  local dir=$1
  http_port="$(free_port SOCK_STREAM)"
  cp protocol/vectors/keys/key-1-private.pem "$dir/signing-key.pem"
  chmod 600 "$dir/signing-key.pem"
  cat >"$dir/iof.toml" <<EOF
listen = "127.0.0.1:$http_port"
database = "$dir/iof.db"
insecure_http = true
max_body_bytes = 65536
request_timeout_seconds = 30
database_wait_ms = 10000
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
  connector_key="$("$iof" key create leshan connector | python3 -c 'import json, sys; print(json.load(sys.stdin)["key"])')"
  "$iof" flag create e2e-flag >/dev/null
  "$iof" flag set e2e-flag off >/dev/null
}

# device_passed <dir> <off|on>: whether the device and IoF both say the flag runs off, or
# on and confirmed, with nothing left to deliver.
device_passed() {
  grep 'e2e: state' "$1/device.log" | tail -n 1 | grep -q "flag=$2 report=none" &&
    IOF_SERVER="$(cat "$1/url")" IOF_KEY="$(cat "$1/operator-key")" "$iof" device show dev-1 \
      >"$1/device.json" 2>/dev/null &&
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

# passed <dir> <version> <off|on> [<line>]: whether the device registered on that LwM2M
# version in Queue Mode, and device_passed. With a line, Leshan must also have logged a
# registration update after that line of its log.
passed() {
  grep -q "^registered lwm2m=$2 queue-mode=true$" "$1/leshan.log" &&
    { [ -z "${4:-}" ] || logged_after "$1/leshan.log" "$4" updated; } &&
    device_passed "$1" "$3"
}

# show_logs <dir>: prints a case's logs to stderr.
show_logs() {
  for log in device.log leshan.log iof-server.log device.json; do
    echo "--- $log"
    cat "$1/$log" 2>/dev/null || true
  done >&2
}

# drop_each_datagram <version> <least>: the cases of scripts/test-end-to-end.sh on one
# LwM2M version (scripts/test-end-to-end-drops.sh tests it). It runs a few cases that drop
# nothing and takes the fewest datagrams they carried, then for each of those a case that
# drops it, again when the case passed before it came. Every run exchanges at least <least>
# datagrams, so each of those must be dropped: a shorter run, or one of them that never
# comes, fails. A datagram above <least> that never comes is skipped. The cases run side by
# side. The script defines run_case <dir> <version> <drop>, which writes <dir>/carried and
# <dir>/leshan.log, cases, the folder for the cases, and attempts.
drop_each_datagram() {
  local version=$1 least=$2 count="" carried attempt
  # shellcheck disable=SC2046
  side_by_side "v$version-clean" clean_case $(seq 1 "$attempts")
  for attempt in $(seq 1 "$attempts"); do
    carried="$(cat "$cases/v$version-drop0-$attempt/carried")"
    if [ -z "$count" ] || [ "$carried" -lt "$count" ]; then count=$carried; fi
  done
  [ "$count" -ge "$least" ] ||
    fail "LwM2M $version: a run passed after $count datagrams, and every run exchanges at least $least"
  echo "PASS LwM2M $version, nothing dropped: $count datagrams"
  # shellcheck disable=SC2046
  side_by_side "v$version-datagram" datagram_case $(seq 1 "$count")
}

# clean_case <attempt>: one of drop_each_datagram's cases that drop nothing.
clean_case() { run_case "$cases/v$version-drop0-$1" "$version" 0; }

# datagram_case <drop>: drop_each_datagram's case for one datagram.
datagram_case() {
  local drop=$1 attempt dir dropped=""
  for attempt in $(seq 1 "$attempts"); do
    dir="$cases/v$version-drop$drop-$attempt"
    run_case "$dir" "$version" "$drop"
    dropped="$(grep -m1 DROPPED "$dir/leshan.log" | sed 's/^relay: //; s/ DROPPED$//')" || true
    [ -z "$dropped" ] || break
    echo "AGAIN LwM2M $version, dropping datagram $drop: the case passed before it came"
  done
  if [ -n "$dropped" ]; then
    echo "PASS LwM2M $version, dropping $dropped"
  else
    [ "$drop" -gt "$least" ] ||
      fail "LwM2M $version, dropping datagram $drop: it never came in $attempts runs"
    echo "SKIP LwM2M $version, datagram $drop: it came only in slow runs"
  fi
}

# report_holds <flag> <off|confirmed|reverted> [<revert reason>]: reads `iof device show` on
# stdin, and succeeds when IoF holds a report of the device that runs the flag in that
# state, with no set refused and nothing pending, and, when one is given, that it reverted
# the flag for that reason.
report_holds() {
  python3 -I -c '
import json, sys
text = sys.stdin.read()
if not text:
    sys.exit(1)
device = json.loads(text)
flag = next((f for f in device["flags"] if f["name"] == sys.argv[1]), {})
ok = (device["held_set"] is not None and device["refusal"] is None
      and flag.get("state") == sys.argv[2] and not flag.get("pending")
      and (len(sys.argv) < 4 or flag.get("revert_reason") == sys.argv[3]))
sys.exit(0 if ok else 1)
' "$@"
}
