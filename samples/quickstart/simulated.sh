# What the quickstart's start.sh and the demo image's share (samples/demo): a signing key
# made for this start, the Linux sample built with its public half, iof-server, and simulated
# devices that reach it through the serial connector. Sourced, after `set -euo pipefail`.
#
# Every start makes new keys, a new database and new devices: for trying IoF only. The
# programs started are in `pids`; the scripts end when one of them ends.
dir=/tmp/iof
rm -rf "$dir" /dev/shm/iof-*
mkdir -m 700 "$dir"
umask 077
pids=()
# The script's own stderr, the container's output, which a caller's redirection of a
# function leaves alone.
exec 3>&2
trap 'kill "${pids[@]}" 2>/dev/null || true; wait; exit 0' INT TERM

# wait_until <command...>: until it succeeds, or one of the programs ends, when it writes
# the server's log to the container's output and fails.
wait_until() {
  until "$@"; do
    for pid in "${pids[@]}"; do
      kill -0 "$pid" 2>/dev/null || { cat "$dir/server.log" >&3; exit 1; }
    done
    sleep 0.2
  done
}

# make_signing_key: the server's signing key, $dir/signing-key.pem. The devices accept flag
# sets from this key alone, so their program is built again with its public half, in place of
# the repository's published test key: in device_build, /opt/sample unless the caller sets it.
make_signing_key() {
  openssl ecparam -name prime256v1 -genkey -noout -out "$dir/signing-key.pem"
  openssl ec -in "$dir/signing-key.pem" -pubout -outform DER 2>/dev/null | tail -c 65 |
    od -An -v -tx1 | sed 's/\([0-9a-f][0-9a-f]\)/0x\1,/g' \
    >/src/samples/linux/serial/src/operator_key.inc
  cmake --build "${device_build:-/opt/sample}" --parallel >"$dir/build.log" 2>&1 || { cat "$dir/build.log" >&2; exit 1; }
}

# write_config <port> [<extra>]: the server's configuration, $dir/iof.toml, plain HTTP on
# <port>, with <extra> after the keys every start sets. A request may be max_body_bytes long,
# 65536 unless the caller sets it, and each peer may make rate_limit_requests a minute, 600
# unless the caller sets it: every device and the iof tool reach the server from one address.
write_config() {
  cat >"$dir/iof.toml" <<END
listen = "$1"
database = "$dir/iof.db"
insecure_http = true
max_body_bytes = ${max_body_bytes:-65536}
request_timeout_seconds = 30
database_wait_ms = 10000
rate_limit_requests = ${rate_limit_requests:-600}
rate_limit_window_seconds = 60
${2:-}
[signer]
kind = "file"
path = "$dir/signing-key.pem"
key_id = 1
END
}

# start_server <URL>: the first operator key, $dir/operator-key, then the server, whose log
# is $dir/server.log, at <URL>, which $dir/server-url keeps for the iof tool and the
# connectors. Returns once it serves.
start_server() {
  echo "$1" >"$dir/server-url"
  iof-server init "$dir/iof.toml" you >"$dir/operator-key" 2>"$dir/server.log"
  iof-server serve "$dir/iof.toml" 2>>"$dir/server.log" &
  pids+=($!)
  wait_until grep -q 'iof-server: serving' "$dir/server.log"
}

# launch_device <device ID> <connector key> [<option>...]: the Linux sample as a simulated
# device, or the program device_program names when the caller sets it, given the options,
# such as --firmware 1.2.0, and the serial connector between it and the server over a pseudo
# terminal. Their output is the caller's. The sample fails the trial of its flag while
# $dir/<device ID>.broken exists. Returns once the connector has started,
# before the device has checked in, so that several devices start side by side.
launch_device() {
  local id=$1 key=$2
  shift 2
  "${device_program:-/opt/sample/iof-linux-sample}" --pty --fail-file "$dir/$id.broken" \
    "$@" "$id" "$dir/state-$id" "/dev/shm/iof-$id" "$dir/tty-$id" &
  pids+=($!)
  wait_until test -L "$dir/tty-$id"
  IOF_CONNECTOR_KEY="$key" python3 /src/connectors/serial/serial_connector.py \
    --port "$dir/tty-$id" --baud 115200 --iof-url "$(cat "$dir/server-url")" --retry-ms 1000 \
    --retry-max-ms 60000 --timeout-ms 10000 --max-payload-bytes 512 &
  pids+=($!)
}

# start_device <device ID> <connector key> [<option>...]: launch_device, then returns once
# the device has checked in.
start_device() {
  launch_device "$@"
  wait_until checked_in "$1"
}

checked_in() { iof device show "$1" >/dev/null 2>&1; }

# connector_key: a new connector key for the serial connector.
connector_key() {
  iof key create serial connector | python3 -c 'import json, sys; print(json.load(sys.stdin)["key"])'
}

# wait_for_an_end: until one of the programs ends, then stops the rest and fails.
wait_for_an_end() {
  local code=0
  wait -n || code=$?
  echo "$1: one of its programs ended (exit $code)" >&2
  kill "${pids[@]}" 2>/dev/null || true
  exit 1
}
