#!/usr/bin/env bash
# What the demo image runs (docs/demo.md): iof-server with its web UI, Dex as the OIDC
# provider people sign in with, the rollout schedules plugin, people at each access level,
# two teams, a device field and a flag field, simulated devices checking in, and sample
# flags that each show one thing IoF does on them. NOT FOR PRODUCTION: every start makes new
# keys, secrets, a new database and new devices, and keeps none of them.
#
# The devices are those /etc/iof-demo/devices.txt lists and the people those people.txt
# does. The web UI is plain HTTP at http://localhost:$IOF_DEMO_PORT (8080 when unset) and
# Dex at http://localhost:$IOF_DEMO_DEX_PORT (5556). The browser reaches both, so the
# container publishes each on the same port. The container's output is the server's log; the
# devices' is in /tmp/iof/<device>.log. It ends when any of its programs does.
set -euo pipefail
# shellcheck source=samples/quickstart/simulated.sh
. /usr/local/lib/iof/simulated.sh
port="${IOF_DEMO_PORT:-8080}"
dex_port="${IOF_DEMO_DEX_PORT:-5556}"
web="http://localhost:$port"
password=try-iof
# The bcrypt hash of that password, for Dex.
# shellcheck disable=SC2016 # The hash's own dollar signs.
password_hash='$2b$10$X2hrPx/t.XPMRn7jANnGT.g5Hr7wqbsRfXmhz9i/HU3YOCsgdvXhq'
# Read by simulated.sh: the devices' program is the demo's own.
export device_build=/opt/demo-device
say() { echo "iof-demo: $*" >&2; }
# field <expression>: what the Python expression of `answer`, the JSON on stdin, gives.
field() { python3 -c 'import json, sys; answer = json.load(sys.stdin); print(eval(f"({sys.argv[1]})"))' "$1"; }

say "NOT FOR PRODUCTION: this install is for trying IoF. Its keys, secrets and data are made" \
  "at this start and are gone when it stops."

make_signing_key

# Each line is a person's name, level and, for a member, team.
mapfile -t people < <(grep -Ev '^(#|$)' /etc/iof-demo/people.txt)
# Each line is a device's ID, firmware version, hardware revision and region, and the flag
# it fails trials of with how many.
mapfile -t devices < <(grep -Ev '^(#|$)' /etc/iof-demo/devices.txt)
[ "${#people[@]}" -gt 0 ] && [ "${#devices[@]}" -gt 0 ] ||
  { say "no people or no devices in /etc/iof-demo"; exit 1; }

# Dex, with the people and a client secret made for this start.
openssl rand -hex 32 >"$dir/oidc-secret"
{
  sed -e "s/@IOF_PORT@/$port/g" -e "s/@DEX_PORT@/$dex_port/g" /etc/iof-demo/dex.yaml
  echo "staticPasswords:"
  for line in "${people[@]}"; do
    read -r name _ <<<"$line"
    printf '  - {email: %s@example.com, username: %s, userID: %s, hash: "%s"}\n' \
      "$name" "$name" "$name" "$password_hash"
  done
} >"$dir/dex.yaml"
IOF_DEMO_CLIENT_SECRET="$(cat "$dir/oidc-secret")" dex serve "$dir/dex.yaml" >"$dir/dex.log" 2>&1 &
pids+=($!)
dex_ready() { python3 -c 'import sys, urllib.request; urllib.request.urlopen(sys.argv[1])' \
  "http://localhost:$dex_port/dex/.well-known/openid-configuration" 2>/dev/null; }
wait_until dex_ready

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

# The teams that own the flags, and the people, each at their level and in their team. IoF
# knows a person once they have signed in, so the start signs each in once itself.
declare -A team
for name in firmware radio; do team[$name]="$(iof team create "$name" | field 'answer["id"]')"; done
declare -A members
for line in "${people[@]}"; do
  read -r name level of <<<"$line"
  python3 /usr/local/bin/sign-in.py "$web" "$name@example.com" "$password" >/dev/null
  person="$(iof person list | field "next(p['id'] for p in answer['people'] if p['name'] == '$name')")"
  if [ "$level" = system-admin ]; then
    iof system-admin add "$person" >/dev/null
  else
    iof person set "$person" "$level" >/dev/null
  fi
  [ -z "$of" ] || members[$of]+=" --person $person"
done
for name in "${!members[@]}"; do
  # shellcheck disable=SC2086 # The options, one word each.
  iof team set "${team[$name]}" ${members[$name]} >/dev/null
done

# The rollout schedules plugin, granted what docs/plugins.md gives it, and on.
{
  iof plugin install /usr/local/lib/iof/iof-plugin-rollout-schedules.wasm
  iof plugin grant rollout-schedules --in-project default --level project-admin \
    --event flag.setting_set --event flag.limits_set --event flag.disabled \
    --event flag.enabled --event flag.deleted --event flag.state_set \
    --event flag.frozen \
    --storage-bytes 65536 --clock
  iof plugin enable rollout-schedules
} >/dev/null

# A device field, region, which the group eu-west is defined by, and a flag field, risk.
{
  iof field create device region --choice eu-west --choice us-east --choice ap-south
  iof field create flag risk --choice low --choice medium --choice high
  iof group create eu-west
  iof group match eu-west region=eu-west
} >/dev/null

# The key this script acts with, the only one so far, which owns each flag it creates.
own_key="$(iof key list | field 'answer["keys"][0]["id"]')"
# create_flag <name> <team> <risk> <description> [<limit>...]: a flag its team alone owns.
create_flag() {
  local name=$1 owner=$2 risk=$3 description=$4
  shift 4
  iof flag create "$name" --description "$description" "$@" >/dev/null
  iof flag own "$name" team "${team[$owner]}" >/dev/null
  iof flag disown "$name" key "$own_key" >/dev/null
  iof flag fields "$name" "risk=$risk" >/dev/null
}

# The sample flags. Each description says what the flag shows and what to try. The web UI
# lists them by name, so new-greeting, the healthy one, is the first. They are set before the
# devices start, which then have them from their first check-in.
create_flag new-greeting firmware low \
  "A healthy flag: on for the group eu-west, and every device there has confirmed it. Turn it on for every device and watch the rest confirm it."
iof flag set new-greeting on --group eu-west >/dev/null
create_flag rapid-sync radio medium \
  "On for every device, but three on firmware 1.2.0 failed it and turned it off by themselves. Retry it: linux-5 and linux-14 pass the second time, and linux-22 fails again."
iof flag set rapid-sync on >/dev/null
create_flag smart-sampling firmware medium \
  "A percentage rollout that a rollout schedule raises: 25%, 50% after 5 minutes, 75% after 30 more, which it holds for 30 days before every device gets it. Open its schedule, and pause it or resume it."
create_flag new-radio-driver radio high \
  "On for every device, but its limits let only hardware r3 on firmware 2.0.0 and later have it. Open a device outside the limits to see why it is off there." \
  --firmware-range 2.0.0.. --hardware r3
iof flag set new-radio-driver on >/dev/null
create_flag verbose-logging firmware low \
  "On for two devices only, linux-4 and linux-7, as when looking into a problem. Turn it on for one more device."
iof flag set verbose-logging on --device linux-4 >/dev/null
iof flag set verbose-logging on --device linux-7 >/dev/null
create_flag radio-power-save radio high \
  "Was on for every device, then disabled, which turned it off everywhere at once. Enable it: it stays off until you turn it on again."
iof flag set radio-power-save on >/dev/null
create_flag quick-boot firmware medium \
  "On for every device, but only firmware 2.1.0 has it. The others get it when they are updated to firmware that does, with nothing to change here."
iof flag set quick-boot on >/dev/null
# Closed as kept: the behaviour stays in the firmware for good, and the check can come out.
create_flag legacy-pairing radio low \
  "Finished with: closed as kept, so it is on for good on every device. The Stale flags page lists it, as its check can come out of the firmware."
iof flag set legacy-pairing on >/dev/null
iof flag close legacy-pairing --kept --yes >/dev/null

# The simulated devices, on several firmware versions and hardware revisions, in three
# regions. Each starts side by side with the others: the start waits for every one to check
# in once they have all been launched, and only then gives each its region. A firmware
# version with a build of its own runs that one.
key="$(connector_key)"
for line in "${devices[@]}"; do
  read -r device firmware hardware _ fails <<<"$line"
  [ -z "$fails" ] || echo "$fails" >"$dir/$device.broken"
  device_program="$device_build/iof-demo-device-$firmware"
  [ -x "$device_program" ] || device_program="$device_build/iof-demo-device"
  launch_device "$device" "$key" --firmware "$firmware" --hardware "$hardware" \
    >"$dir/$device.log" 2>&1
done
for line in "${devices[@]}"; do
  read -r device _ _ region _ <<<"$line"
  wait_until checked_in "$device"
  iof device fields "$device" "region=$region" >/dev/null
done

# settled <flag>: whether every device the flag is on for has confirmed or reverted it, and
# no other still runs it.
settled() {
  [ "$(iof flag status "$1" | field 'answer["on_for"] > 0 and
    answer["not_yet_reported"] + answer["on_trial"] + answer["turning_off"] == 0')" = True ]
}
# Disabled once every device has run it, so that they had it and lost it.
wait_until settled radio-power-save
iof flag disable radio-power-save >/dev/null
# The schedule's first steps are short enough to see one taken, and the last before every
# device long enough to find it under way for as long as a demo runs.
iof schedule create smart-sampling --step 25:300 --step 50:1800 --step 75:2592000 --step 100:0 \
  --confirmed 90 --revert-limit 2 >/dev/null
for flag in new-greeting rapid-sync smart-sampling; do wait_until settled "$flag"; done

touch "$dir/ready"
say "ready: open $web and sign in with the password $password as one of:"
for line in "${people[@]}"; do
  read -r name level of <<<"$line"
  say "  $name@example.com, ${level/-/ }${of:+ in the team $of}"
done
wait_for_an_end iof-demo
