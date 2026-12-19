#!/usr/bin/env bash
# What the demo image runs (docs/demo.md): iof-server with its web UI, Dex as the OIDC
# provider people sign in with, the rollout schedules plugin installed and off, sample flags
# in each state, a device field and a flag field, and simulated devices checking in. NOT FOR
# PRODUCTION: every start makes new keys, secrets, a new database and new devices, and keeps
# none of them.
#
# The devices are those /etc/iof-demo/devices.txt lists. The web UI is plain HTTP at
# http://localhost:$IOF_DEMO_PORT (8080 when unset) and Dex at
# http://localhost:$IOF_DEMO_DEX_PORT (5556). The browser reaches both, so the container
# publishes each on the same port. The container's output is the server's log; the devices'
# is in /tmp/iof/<device>.log. It ends when any of its programs does.
set -euo pipefail
# shellcheck source=samples/quickstart/simulated.sh
. /usr/local/lib/iof/simulated.sh
port="${IOF_DEMO_PORT:-8080}"
dex_port="${IOF_DEMO_DEX_PORT:-5556}"
web="http://localhost:$port"
user=you@example.com
password=try-iof
say() { echo "iof-demo: $*" >&2; }

say "NOT FOR PRODUCTION: this install is for trying IoF. Its keys, secrets and data are made" \
  "at this start and are gone when it stops."

make_signing_key

# Dex, with a client secret made for this start.
openssl rand -hex 32 >"$dir/oidc-secret"
sed -e "s/@IOF_PORT@/$port/g" -e "s/@DEX_PORT@/$dex_port/g" /etc/iof-demo/dex.yaml >"$dir/dex.yaml"
IOF_DEMO_CLIENT_SECRET="$(cat "$dir/oidc-secret")" dex serve "$dir/dex.yaml" >"$dir/dex.log" 2>&1 &
pids+=($!)
dex_ready() { python3 -c 'import sys, urllib.request; urllib.request.urlopen(sys.argv[1])' \
  "http://localhost:$dex_port/dex/.well-known/openid-configuration" 2>/dev/null; }
wait_until dex_ready

# The devices, from their list: each line is a device's ID, firmware version, hardware
# revision and region.
mapfile -t devices < <(grep -Ev '^(#|$)' /etc/iof-demo/devices.txt)
[ "${#devices[@]}" -gt 0 ] || { say "no devices in /etc/iof-demo/devices.txt"; exit 1; }

# Every address of the container, so the port it publishes reaches the server. The plugin's
# file travels in the request that installs it, a third larger than on disk. Every device
# and the iof tool reach the server from one address, and each device checks in every two
# seconds, so that address may make 60 requests a minute for each device and 600 besides.
max_body_bytes=1048576
rate_limit_requests=$((${#devices[@]} * 60 + 600))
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

# The person the guide signs in as is a system admin. They are known to IoF once they have
# signed in, so the image signs them in once itself.
python3 /usr/local/bin/sign-in.py "$web" "$user" "$password" >/dev/null
person="$(iof person list | python3 -c 'import json, sys; print(json.load(sys.stdin)["people"][0]["id"])')"
iof system-admin add "$person" >/dev/null

# The rollout schedules plugin, installed off and granted what docs/plugins.md gives it, so
# that turning it on on the Plugins page is all it takes.
{
  iof plugin install /usr/local/lib/iof/iof-plugin-rollout-schedules.wasm
  iof plugin grant rollout-schedules --in-project default --level project-admin \
    --event flag.setting_set --event flag.limits_set --event flag.disabled \
    --event flag.enabled --event flag.deleted --event flag.state_set \
    --event flag.frozen \
    --storage-bytes 65536 --clock
} >/dev/null

# A device field, region, which the group eu-west is defined by, and a flag field,
# owner-team.
{
  iof field create device region --choice eu-west --choice us-east --choice ap-south
  iof field create flag owner-team --choice firmware --choice radio --choice connectivity
  iof group create eu-west
  iof group match eu-west region=eu-west
} >/dev/null

# The simulated devices, on several firmware versions and hardware revisions, in three
# regions. Each starts side by side with the others: the start waits for every one to check
# in once they have all been launched, and only then gives each its region.
key="$(connector_key)"
for line in "${devices[@]}"; do
  read -r device firmware hardware _ <<<"$line"
  launch_device "$device" "$key" --firmware "$firmware" --hardware "$hardware" \
    >"$dir/$device.log" 2>&1
done
for line in "${devices[@]}"; do
  read -r device _ _ region <<<"$line"
  wait_until checked_in "$device"
  iof device fields "$device" "region=$region" >/dev/null
done

# The sample flags, one in each state, each with its owner-team. new-greeting is the one the
# devices' firmware declares, so the devices show it running.
{
  iof flag create new-greeting --description "The simulated devices' new greeting"
  iof flag set new-greeting on --group eu-west
  iof flag fields new-greeting owner-team=firmware
  iof flag create faster-sync --description "Check in more often"
  iof flag set faster-sync on
  iof flag fields faster-sync owner-team=connectivity
  iof flag create low-power-radio --description "Lower the radio's transmit power"
  iof flag set low-power-radio off
  iof flag fields low-power-radio owner-team=radio
  iof flag create verbose-logging --description "Log every message to the console"
  iof flag set verbose-logging on --device linux-4
  iof flag set verbose-logging on --device linux-7
  iof flag fields verbose-logging owner-team=firmware
  iof flag create new-radio-driver --description "The new radio driver, for the r3 board" \
    --firmware-range 2.0.0.. --hardware r3
  iof flag set new-radio-driver on
  iof flag fields new-radio-driver owner-team=radio
  # Closed as kept: the behaviour stays in the firmware for good, and the check can come
  # out, so the stale report lists it.
  iof flag create legacy-pairing --description "Pair with the button held for five seconds"
  iof flag set legacy-pairing on
  iof flag fields legacy-pairing owner-team=connectivity
  iof flag close legacy-pairing --kept --yes
} >/dev/null

touch "$dir/ready"
say "ready: open $web and sign in as $user with the password $password"
wait_for_an_end iof-demo
