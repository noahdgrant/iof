# shellcheck shell=bash disable=SC2034,SC2154
# What the end-to-end tests share, sourced by scripts/test-end-to-end.sh (the device on
# native_sim), scripts/test-board.sh and scripts/test-board-mqtt.sh (the device on the board
# of the hardware tests): the helpers, iof-server with the flag off for every device, and
# the test that a step passed, so all mean the same by it. scripts/test-end-to-end-serial.sh
# and scripts/test-end-to-end-mqtt.sh source it too.
#
# The script that sources it defines fail <why>, which ends the test, the array pids, of
# the processes it stops after a case, and iof_server and iof, the paths of the two
# tools. It sets http_port and connector_key for that script (SC2034), and reads what that
# script defines (SC2154).

# free_port <SOCK_STREAM|SOCK_DGRAM>: a port on 127.0.0.1 that is free now.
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
  connector_key="$("$iof" key new leshan connector | python3 -c 'import json, sys; print(json.load(sys.stdin)["key"])')"
  "$iof" flag new e2e-flag >/dev/null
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
# comes, fails. A datagram above <least> that never comes ends the loop, skipping it and
# the ones after it.
# The script defines run_case <dir> <version> <drop>, which writes <dir>/carried and
# <dir>/leshan.log, out, the folder for the cases, and attempts.
drop_each_datagram() {
  local version=$1 least=$2 count="" carried attempt drop dropped dir
  for attempt in $(seq 1 "$attempts"); do
    run_case "$out/v$version-drop0-$attempt" "$version" 0
    carried="$(cat "$out/v$version-drop0-$attempt/carried")"
    if [ -z "$count" ] || [ "$carried" -lt "$count" ]; then count=$carried; fi
  done
  [ "$count" -ge "$least" ] ||
    fail "LwM2M $version: a run passed after $count datagrams, and every run exchanges at least $least"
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
    if [ -z "$dropped" ]; then
      [ "$drop" -gt "$least" ] ||
        fail "LwM2M $version, dropping datagram $drop: it never came in $attempts runs"
      echo "SKIP LwM2M $version, datagrams $drop to $count: they came only in slow runs"
      break
    fi
    echo "PASS LwM2M $version, dropping $dropped"
  done
}

# report_holds <flag> <off|confirmed>: reads `iof device show` on stdin, and succeeds when
# IoF holds a report of the device that runs the flag in that state, with no set refused
# and nothing pending.
report_holds() {
  python3 -I -c '
import json, sys
text = sys.stdin.read()
if not text:
    sys.exit(1)
device = json.loads(text)
flag = next((f for f in device["flags"] if f["name"] == sys.argv[1]), {})
ok = (device["held_set"] is not None and device["refusal"] is None
      and flag.get("state") == sys.argv[2] and not flag.get("pending"))
sys.exit(0 if ok else 1)
' "$1" "$2"
}
