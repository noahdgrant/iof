# shellcheck shell=bash disable=SC2034,SC2154
# What the end-to-end tests share, sourced by scripts/test-end-to-end.sh (the device on
# native_sim) and scripts/test-board.sh (the device on the board of the hardware tests):
# the helpers, iof-server with the flag off for every device, and the test that a step
# passed, so both mean the same by it.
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

# show_logs <dir>: prints a case's logs to stderr.
show_logs() {
  for log in device.log leshan.log iof-server.log device.json; do
    echo "--- $log"
    cat "$1/$log" 2>/dev/null || true
  done >&2
}
