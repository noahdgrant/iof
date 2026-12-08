#!/usr/bin/env bash
# What the quickstart's container runs (docs/quickstart.md): iof-server, the Linux sample
# as a simulated device and the serial example connector between them. Every start makes
# new keys, a new database and a new device: for trying IoF only.
#
# The container's output is the device's and the connector's; the server's log is
# /tmp/iof/server.log. It ends when any of the three does.
set -euo pipefail
dir=/tmp/iof
retained=/dev/shm/iof-linux-1
rm -rf "$dir" "$retained"
mkdir -m 700 "$dir"
umask 077
pids=()
trap 'kill "${pids[@]}" 2>/dev/null || true; wait; exit 0' INT TERM

# wait_until <command...>: until it succeeds, or one of the programs ends.
wait_until() {
  until "$@"; do
    for pid in "${pids[@]}"; do
      kill -0 "$pid" 2>/dev/null || { cat "$dir/server.log" >&2; exit 1; }
    done
    sleep 0.2
  done
}

openssl ecparam -name prime256v1 -genkey -noout -out "$dir/signing-key.pem"
# Plain HTTP, on the container's own loopback address.
cat >"$dir/iof.toml" <<END
listen = "127.0.0.1:8080"
database = "$dir/iof.db"
insecure_http = true
max_body_bytes = 65536
request_timeout_seconds = 30
rate_limit_requests = 600
rate_limit_window_seconds = 60

[signer]
kind = "file"
path = "$dir/signing-key.pem"
key_id = 1
END

# The device accepts flag sets from this key alone, so the sample is built again with its
# public half, in place of the repository's published test key.
openssl ec -in "$dir/signing-key.pem" -pubout -outform DER 2>/dev/null | tail -c 65 |
  od -An -v -tx1 | sed 's/\([0-9a-f][0-9a-f]\)/0x\1,/g' \
  >/src/samples/linux/serial/src/operator_key.inc
cmake --build /opt/sample >"$dir/build.log" 2>&1 || { cat "$dir/build.log" >&2; exit 1; }

iof-server init "$dir/iof.toml" you >"$dir/operator-key" 2>"$dir/server.log"
iof-server serve "$dir/iof.toml" 2>>"$dir/server.log" &
pids+=($!)
wait_until grep -q 'iof-server: serving' "$dir/server.log"
connector_key="$(iof key new serial connector |
  python3 -c 'import json, sys; print(json.load(sys.stdin)["key"])')"

/opt/sample/iof-linux-sample --pty linux-1 "$dir/state" "$retained" "$dir/tty" &
pids+=($!)
wait_until test -L "$dir/tty"
IOF_CONNECTOR_KEY="$connector_key" python3 /src/connectors/serial-example/serial_connector.py \
  --port "$dir/tty" --baud 115200 --iof-url http://127.0.0.1:8080 --retry-ms 1000 \
  --retry-max-ms 60000 --timeout-ms 10000 --max-payload-bytes 512 &
pids+=($!)

checked_in() { iof device show linux-1 >/dev/null 2>&1; }
wait_until checked_in
touch "$dir/ready"

code=0
wait -n || code=$?
echo "quickstart: one of its programs ended (exit $code)" >&2
kill "${pids[@]}" 2>/dev/null || true
exit 1
