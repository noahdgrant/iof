#!/usr/bin/env bash
# The demo image (docs/demo.md), built from this checkout and run as the guide runs it,
# on two free loopback ports in place of the guide's: it says it is not for production in its
# log and on its pages, a person signs in through its Dex as the guide's user and is a
# system admin, its simulated devices check in on the versions their list gives and run the
# sample flag as set, every sample flag is in its state, the device field and the flag field
# have their values, and the rollout schedules plugin is installed and off. Needs Docker,
# curl and python3.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
. scripts/end-to-end-lib.sh
image=iof-demo:check
work="$(mktemp -d)"
container=""
cleanup() {
  if [ -n "$container" ]; then docker rm -f "$container" >/dev/null 2>&1 || true; fi
  rm -rf "$work"
}
trap cleanup EXIT
fail() {
  if [ -n "$container" ]; then docker logs --tail 40 "$container" >&2 || true; fi
  echo "test-demo: $1" >&2
  exit 1
}

# The guide's command publishes each port on loopback alone.
grep -qF 'docker run --rm -p 127.0.0.1:8080:8080 -p 127.0.0.1:5556:5556 ghcr.io/' docs/demo.md ||
  fail "docs/demo.md does not run the image on loopback ports alone"

# Its bases and crates are downloaded, so it is tried again as scripts/retry.sh says.
scripts/retry.sh docker build -q --target demo -t "$image" . >/dev/null

# The browser and the server reach Dex at the same address, so each port is published as
# itself.
read -r port dex_port < <(python3 -c '
import socket
held = [socket.socket() for _ in range(2)]
for one in held:
    one.bind(("127.0.0.1", 0))
print(*(one.getsockname()[1] for one in held))')
container="$(docker run -d -e IOF_DEMO_PORT="$port" -e IOF_DEMO_DEX_PORT="$dex_port" \
  -p "127.0.0.1:$port:$port" -p "127.0.0.1:$dex_port:$dex_port" "$image")"

healthy() {
  local state
  state="$(docker inspect -f '{{.State.Status}} {{.State.Health.Status}}' "$container")"
  [ "$state" = "running healthy" ] && return 0
  [ "${state%% *}" = running ] || fail "the container stopped: $state"
  return 1
}
until_by "$((SECONDS + 600))" healthy || fail "the container was not ready in time"

docker logs "$container" >"$work/log" 2>&1
grep -q "iof-demo: NOT FOR PRODUCTION" "$work/log" || fail "the log does not say it is not for production"
grep -q "iof-server: this install is for trying IoF and not for production" "$work/log" ||
  fail "the server does not say it is not for production"

web="http://localhost:$port"
status="$(curl -s -o "$work/page" -w '%{http_code}' "$web/flags")"
[ "$status" = 200 ] && grep -q '<meta name="iof-not-for-production" content="true"' "$work/page" ||
  fail "GET /flags answered $status with no banner: $(cat "$work/page")"

samples/demo/sign-in.py "$web" you@example.com try-iof >"$work/session" ||
  fail "the guide's user cannot sign in"
python3 -I - "$work/session" <<'PY' || fail "the user is not a system admin: $(cat "$work/session")"
import json, sys
session = json.load(open(sys.argv[1]))
sys.exit(0 if session["system_admin"] and session["name"] == "you" else 1)
PY

# The devices, as samples/demo/devices.txt lists them: each line is a device's ID, firmware
# version, hardware revision and region.
devices=samples/demo/devices.txt
mapfile -t ids < <(grep -Ev '^(#|$)' "$devices" | cut -d' ' -f1)
[ "${#ids[@]}" -ge 20 ] && [ "${#ids[@]}" -le 50 ] ||
  fail "the demo has ${#ids[@]} devices, not 20 to 50"
# The guide says how many, so it keeps up with the list.
grep -qF "${#ids[@]} devices, \`${ids[0]}\` to \`${ids[-1]}\`" docs/demo.md ||
  fail "docs/demo.md does not say the demo has ${#ids[@]} devices, ${ids[0]} to ${ids[-1]}"

# The devices checked in and run the sample flag: on for the group eu-west, which holds
# the devices whose region is eu-west, and off for the rest.
iof() { docker exec "$container" iof "$@"; }
shows() { iof device show "$1" </dev/null 2>/dev/null | report_holds new-greeting "$2"; }
while read -r device _ _ region; do
  expected=off
  [ "$region" = eu-west ] && expected=confirmed
  until_by "$((SECONDS + 60))" shows "$device" "$expected" ||
    fail "IoF does not show $device $expected"
done < <(grep -Ev '^(#|$)' "$devices")

# What the guide says the demo holds, as the iof tool shows it, each answer in a file.
mkdir "$work/shown"
for device in "${ids[@]}"; do iof device show "$device" >"$work/shown/device-$device"; done
iof field list >"$work/shown/fields"
for flag in new-greeting faster-sync low-power-radio verbose-logging new-radio-driver \
  legacy-pairing; do
  iof flag show "$flag" >"$work/shown/flag-$flag"
done
iof flag stale --kept-days 0 >"$work/shown/stale"
iof plugin show rollout-schedules >"$work/shown/plugin"
python3 -I - "$work/shown" "$devices" <<'PY' || fail "the demo does not hold what docs/demo.md says"
import json, pathlib, sys

shown = pathlib.Path(sys.argv[1])
def each(kind):
    """The answers in the files whose names start with kind."""
    return [json.loads(path.read_text()) for path in sorted(shown.glob(f"{kind}*"))]

problems = []
def expect(holds, what):
    if not holds:
        problems.append(what)

devices = {device["id"]: device for device in each("device-")}
for line in pathlib.Path(sys.argv[2]).read_text().splitlines():
    if not line.strip() or line.startswith("#"):
        continue
    id, firmware, hardware, region = line.split()
    device = devices.get(id, {})
    expect(device.get("firmware_version") == firmware, f"{id} runs firmware {firmware}")
    expect(device.get("hardware_revision") == hardware, f"{id} is hardware {hardware}")
    expect(device.get("fields") == {"region": region}, f"{id} is in the region {region}")

[fields] = each("fields")
expect("region" in fields["device"], "the device field region is defined")
expect("owner-team" in fields["flag"], "the flag field owner-team is defined")

flags = {flag["name"]: flag for flag in each("flag-")}
def flag(name, state="active", all_devices=None, groups={}, devices={}, team=None):
    got = flags.get(name)
    if got is None:
        return problems.append(f"the flag {name} exists")
    settings = got["settings"]
    expect(got["state"] == state, f"{name} is {state}")
    expect(settings["all_devices"] == all_devices, f"{name} is {all_devices} for all devices")
    expect(settings["groups"] == groups, f"{name} is set for the groups {groups}")
    expect(settings["devices"] == devices, f"{name} is set for the devices {devices}")
    expect(got.get("fields") == {"owner-team": team}, f"{name} is owned by the team {team}")
    return got

flag("new-greeting", groups={"eu-west": "on"}, team="firmware")
flag("faster-sync", all_devices="on", team="connectivity")
flag("low-power-radio", all_devices="off", team="radio")
flag("verbose-logging", devices={"linux-4": "on", "linux-7": "on"}, team="firmware")
limited = flag("new-radio-driver", all_devices="on", team="radio")
expect(limited and limited["limits"] == {"firmware": [{"min": "2.0.0"}], "hardware": ["r3"]},
       "new-radio-driver runs on firmware 2.0.0 and later on hardware r3 alone")
flag("legacy-pairing", state="kept", all_devices="on", team="connectivity")

[stale] = each("stale")
expect([flag["name"] for flag in stale["flags"] if flag["stale"]] == ["legacy-pairing"],
       "the stale report lists legacy-pairing alone for a flag kept 0 days")

[plugin] = each("plugin")
expect(not plugin["enabled"] and plugin["state"] == "off", "the rollout schedules plugin is off")
expect(plugin["grant"] is not None, "the rollout schedules plugin is granted the project")

for problem in problems:
    print(f"not so: {problem}", file=sys.stderr)
sys.exit(1 if problems else 0)
PY
echo "demo: the image serves its web UI, signs its user in, its devices check in, and it holds what its guide says"
