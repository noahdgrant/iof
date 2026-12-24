#!/usr/bin/env bash
# The demo image (docs/demo.md), built from this checkout and run as the guide runs it,
# on two free loopback ports in place of the guide's: it says it is not for production in its
# log and on its pages, each person of samples/demo/people.txt signs in through its Dex at
# their role, an editor changes their team's flags and no other's, its simulated devices check
# in on the versions their list gives, each sample flag is set, owned and in the state on every
# device that the guide says, a retry of the failed flag ends as its description says, the
# fields have their values, and the rollout schedule is under way. Needs Docker, curl and
# python3.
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
scripts/retry.sh docker build -q --build-arg CARGO_PROFILE_RELEASE_OPT_LEVEL --target demo -t "$image" . >/dev/null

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

# Each person of the list signs in, with their role, and the log and the guide name them.
iof() { docker exec "$container" iof "$@"; }
while read -r name role team; do
  email="$name@example.com"
  grep -qF "iof-demo:   $email, ${role/-/ }${team:+ in the team $team}" "$work/log" ||
    fail "the log does not say who $email is"
  grep -qF "| \`$email\` |" docs/demo.md || fail "docs/demo.md does not list $email"
  samples/demo/sign-in.py "$web" "$email" try-iof >"$work/session" || fail "$email cannot sign in"
  python3 -I - "$work/session" "$name" "$role" <<'PY' || fail "$email is no $role: $(cat "$work/session")"
import json, sys
session = json.load(open(sys.argv[1]))
name, role = sys.argv[2:]
system = role == "system-admin"
want = (name, system, "project_admin" if system else role.replace("-", "_"))
sys.exit(0 if (session["name"], session["system_admin"], session["role"]) == want else 1)
PY
done < <(grep -Ev '^(#|$)' samples/demo/people.txt)

# The devices, as samples/demo/devices.txt lists them: each line is a device's ID, firmware
# version, hardware revision and region.
devices=samples/demo/devices.txt
mapfile -t ids < <(grep -Ev '^(#|$)' "$devices" | cut -d' ' -f1)
[ "${#ids[@]}" -ge 20 ] && [ "${#ids[@]}" -le 50 ] ||
  fail "the demo has ${#ids[@]} devices, not 20 to 50"
# The guide says how many, so it keeps up with the list.
grep -qF "${#ids[@]} devices, \`${ids[0]}\` to \`${ids[-1]}\`" docs/demo.md ||
  fail "docs/demo.md does not say the demo has ${#ids[@]} devices, ${ids[0]} to ${ids[-1]}"

# What the guide says the demo holds, as the iof tool shows it, each answer in a file.
flags=(new-greeting new-radio-driver quick-boot radio-power-save rapid-sync smart-sampling
  verbose-logging legacy-pairing)
show() {
  rm -rf "$work/shown"
  mkdir "$work/shown"
  for device in "${ids[@]}"; do iof device show "$device" >"$work/shown/device-$device" || return; done
  for flag in "${flags[@]}"; do iof flag show "$flag" >"$work/shown/flag-$flag" || return; done
  iof flag list >"$work/shown/list"
  iof field list >"$work/shown/fields"
  iof team list >"$work/shown/teams"
  iof person list >"$work/shown/people"
  iof flag stale --kept-days 0 >"$work/shown/stale"
  iof plugin show rollout-schedules >"$work/shown/plugin"
  iof schedule list >"$work/shown/schedules"
}
# holds <started|retried>: whether it does, once started or once rapid-sync was retried.
cat >"$work/holds.py" <<'PY'
import json, pathlib, sys

shown, devices_list, people_list = map(pathlib.Path, sys.argv[1:4])
retried = sys.argv[4] == "retried"
def read(name):
    return json.loads((shown / name).read_text())
def lines(path):
    return [line.split() for line in path.read_text().splitlines() if line and line[0] != "#"]

problems = []
def expect(holds, what):
    if not holds:
        problems.append(what)

fields = read("fields")
expect("region" in fields["device"], "the device field region is defined")
expect(list(fields["flag"]) == ["risk"], "the flag field risk is the one defined")

# The teams and their members, as the list of people gives them.
ids = {person["name"]: person["id"] for person in read("people")["people"]}
teams = {team["name"]: team for team in read("teams")["teams"]}
wanted = {}
for name, _, *team in lines(people_list):
    if team:
        wanted.setdefault(team[0], set()).add(ids.get(name))
expect({name: {member["id"] for member in team["members"] if member["kind"] == "person"}
        for name, team in teams.items()} == wanted, f"the teams have the members {wanted}")

# The flags as the web UI lists them with no order chosen: the active ones, by name.
active = [flag["name"] for flag in read("list")["flags"] if flag["state"] == "active"]
expect(active == sorted(active) and active[0] == "new-greeting", "new-greeting is the first flag listed")

def flag(name, team, risk, state="active", all_devices=None, groups={}, devices={}, disabled=False):
    got = read(f"flag-{name}")
    settings = got["settings"]
    expect(got["state"] == state, f"{name} is {state}")
    expect(bool(got["disabled"]) == disabled, f"{name} is {'' if disabled else 'not '}disabled")
    expect(settings["all_devices"] == all_devices, f"{name} is {all_devices} for all devices")
    expect(settings["groups"] == groups, f"{name} is set for the groups {groups}")
    expect(settings["devices"] == devices, f"{name} is set for the devices {devices}")
    expect(got["fields"] == {"risk": risk}, f"{name} has the risk {risk}")
    expect([(owner["kind"], owner["name"]) for owner in got["owners"]] == [("team", team)],
           f"{name} is owned by the team {team} alone")
    return got

# The schedule is at its first step, or a later one when the test was slow.
[schedule] = read("schedules")["schedules"]
expect(schedule["flag"] == "smart-sampling" and schedule["state"] == "running",
       "smart-sampling has a running schedule")
percent = read("flag-smart-sampling")["settings"]["all_devices"]
expect(percent in (25, "25%", 50, "50%"), "smart-sampling is on for 25% or 50% of devices")

flag("new-greeting", "firmware", "low", groups={"eu-west": "on"})
limited = flag("new-radio-driver", "radio", "high", all_devices="on")
expect(limited["limits"] == {"firmware": [{"min": "2.0.0"}], "hardware": ["r3"]},
       "new-radio-driver runs on firmware 2.0.0 and later on hardware r3 alone")
flag("quick-boot", "firmware", "medium", all_devices="on")
flag("radio-power-save", "radio", "high", all_devices="on", disabled=True)
flag("rapid-sync", "radio", "medium", all_devices="on")
flag("smart-sampling", "firmware", "medium", all_devices=percent)
flag("verbose-logging", "firmware", "low", devices={"linux-4": "on", "linux-7": "on"})
flag("legacy-pairing", "radio", "low", state="kept", all_devices="on")

# What each device reports of each flag, against what its line of the list gives.
sampling = 0
for id, firmware, hardware, region, *fails in lines(devices_list):
    device = read(f"device-{id}")
    expect(device["firmware_version"] == firmware, f"{id} runs firmware {firmware}")
    expect(device["hardware_revision"] == hardware, f"{id} is hardware {hardware}")
    expect(device["fields"] == {"region": region}, f"{id} is in the region {region}")
    expect(device["refusal"] is None and not device["unknown_flags"], f"{id} refuses nothing")
    reported = {flag["name"]: flag for flag in device["flags"]}
    def runs(name, state, reason=None):
        got = reported[name]
        expect((got["state"], got["revert_reason"]) == (state, reason) and not got["pending"],
               f"{id} reports {name} {state} {reason or ''}, not {got}")
    def on_where(name, holds):
        runs(name, "confirmed" if holds else "off")
    on_where("new-greeting", region == "eu-west")
    on_where("new-radio-driver", firmware >= "2.0.0" and hardware == "r3")
    on_where("radio-power-save", False)
    on_where("verbose-logging", id in ("linux-4", "linux-7"))
    on_where("legacy-pairing", True)
    if fails and (fails[1] == "always" or not retried):
        runs("rapid-sync", "reverted", "failure")
    else:
        on_where("rapid-sync", True)
    if firmware == "2.1.0":
        on_where("quick-boot", True)
    else:
        expect(reported["quick-boot"]["resolution"] == "unsupported"
               and reported["quick-boot"]["state"] is None, f"{id} has no quick-boot")
    on = reported["smart-sampling"]["resolution"] == "on"
    on_where("smart-sampling", on)
    sampling += on
expect(0 < sampling < len(lines(devices_list)), f"smart-sampling is on for some devices, not {sampling}")

expect([flag["name"] for flag in read("stale")["flags"] if flag["stale"]] == ["legacy-pairing"],
       "the stale report lists legacy-pairing alone for a flag kept 0 days")
plugin = read("plugin")
expect(plugin["enabled"] and plugin["state"] == "running", f"the plugin runs, not {plugin['state']}")

for problem in problems:
    print(f"not so: {problem}", file=sys.stderr)
sys.exit(1 if problems else 0)
PY
holds() {
  show && python3 -I "$work/holds.py" "$work/shown" "$devices" samples/demo/people.txt "$1" \
    2>"$work/problems"
}
until_by "$((SECONDS + 60))" holds started ||
  fail "the demo does not hold what docs/demo.md says: $(cat "$work/problems")"

# An editor changes a flag their team owns, and not another team's, and a viewer none. The
# change sets the risk each flag has already.
python3 -I - "$web" <<'PY' || fail "a person may change other flags than docs/demo.md says"
import importlib.util, json, sys, urllib.error, urllib.request

web = sys.argv[1]
sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("sign_in", "samples/demo/sign-in.py")
demo = importlib.util.module_from_spec(spec)
spec.loader.exec_module(demo)
FIRMWARE, RADIO = ("new-greeting", "low"), ("new-radio-driver", "high")
wrong = False
for name, may in (("pat", [FIRMWARE, RADIO]), ("fran", [FIRMWARE]), ("ray", [RADIO]), ("vic", [])):
    browser, session = demo.sign_in(web, f"{name}@example.com", "try-iof")
    for flag, risk in (FIRMWARE, RADIO):
        change = urllib.request.Request(
            f"{web}/api/v1/flags/{flag}/fields", method="PUT",
            data=json.dumps({"fields": {"risk": risk}}).encode(),
            headers={"Content-Type": "application/json", "X-IoF-CSRF": json.loads(session)["csrf"]})
        try:
            status = browser.open(change).status
        except urllib.error.HTTPError as error:
            status = error.code
        if status != (204 if (flag, risk) in may else 403):
            print(f"{name} changing {flag}: {status}", file=sys.stderr)
            wrong = True
sys.exit(wrong)
PY

# The retry the description of rapid-sync says to try.
iof flag retry rapid-sync >/dev/null
until_by "$((SECONDS + 60))" holds retried ||
  fail "a retry of rapid-sync does not end as its description says: $(cat "$work/problems")"
echo "demo: the image serves its web UI, signs in each person with their role, and its devices run each flag as its guide says"
