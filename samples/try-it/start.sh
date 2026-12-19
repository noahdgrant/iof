#!/usr/bin/env bash
# What the try-it image runs (docs/try-it.md): iof-server with its web UI, Dex as the OIDC
# provider people sign in with, sample flags, and simulated devices checking in. NOT FOR
# PRODUCTION: every start makes new keys, secrets, a new database and new devices, and keeps
# none of them.
#
# The web UI is plain HTTP at http://localhost:$IOF_TRY_PORT (8080 when unset) and Dex at
# http://localhost:$IOF_TRY_DEX_PORT (5556). The browser reaches both, so the container
# publishes each on the same port. The container's output is the server's log; the devices'
# is in /tmp/iof/<device>.log. It ends when any of its programs does.
set -euo pipefail
# shellcheck source=samples/quickstart/simulated.sh
. /usr/local/lib/iof/simulated.sh
port="${IOF_TRY_PORT:-8080}"
dex_port="${IOF_TRY_DEX_PORT:-5556}"
web="http://localhost:$port"
user=you@example.com
password=try-iof
say() { echo "iof-try: $*" >&2; }

say "NOT FOR PRODUCTION: this install is for trying IoF. Its keys, secrets and data are made" \
  "at this start and are gone when it stops."

make_signing_key

# Dex, with a client secret made for this start.
openssl rand -hex 32 >"$dir/oidc-secret"
sed -e "s/@IOF_PORT@/$port/g" -e "s/@DEX_PORT@/$dex_port/g" /etc/iof-try/dex.yaml >"$dir/dex.yaml"
IOF_TRY_CLIENT_SECRET="$(cat "$dir/oidc-secret")" dex serve "$dir/dex.yaml" >"$dir/dex.log" 2>&1 &
pids+=($!)
dex_ready() { python3 -c 'import sys, urllib.request; urllib.request.urlopen(sys.argv[1])' \
  "http://localhost:$dex_port/dex/.well-known/openid-configuration" 2>/dev/null; }
wait_until dex_ready

# Every address of the container, so the port it publishes reaches the server.
write_config "0.0.0.0:$port" "not_for_production = true

[oidc]
issuer = \"http://localhost:$dex_port/dex\"
client_id = \"iof\"
client_secret_file = \"$dir/oidc-secret\"
redirect_url = \"$web/callback\"
session_seconds = 86400
"
start_server "http://127.0.0.1:$port"
tail -n +1 -f "$dir/server.log" &
pids+=($!)

# The person the guide signs in as is an install admin. They are known to IoF once they have
# signed in, so the image signs them in once itself.
python3 /usr/local/bin/sign-in.py "$web" "$user" "$password" >/dev/null
person="$(iof person list | python3 -c 'import json, sys; print(json.load(sys.stdin)["people"][0]["id"])')"
iof install-admin add "$person" >/dev/null

# Three simulated devices, and the sample flags: the one the devices' firmware declares,
# on for one device and for the group lab, and two more no device has yet.
key="$(connector_key)"
for device in linux-1 linux-2 linux-3; do
  start_device "$device" "$key" >"$dir/$device.log" 2>&1
done
{
  iof flag create new-greeting --description "The simulated devices' new greeting"
  iof flag set new-greeting on --device linux-1
  iof group create lab
  iof group add lab linux-2
  iof flag set new-greeting on --group lab
  iof flag create faster-sync --description "Check in more often"
  iof flag create low-power-radio --description "Lower the radio's transmit power"
} >/dev/null

touch "$dir/ready"
say "ready: open $web and sign in as $user with the password $password"
wait_for_an_end iof-try
