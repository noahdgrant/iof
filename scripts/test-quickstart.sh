#!/usr/bin/env bash
# Follows docs/quickstart.md from this checkout, as its reader would (IOF-56, IOF-146):
# every ```sh block in order, in one shell. After a block, the guide's own
# `<!-- guide-test: then ... -->` marker calls a check below of what the guide says the
# reader sees. scripts/guide-blocks.py writes the blocks as one script.
#
# First, the image runs scripts copied from the reader's checkout, so they must have LF line
# endings even where Git writes CRLF, as Git for Windows commonly does.
#
# It runs under a Compose project of its own, so it leaves a reader's running quickstart
# alone. Needs Docker with Compose, and python3.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
export COMPOSE_PROJECT_NAME=iof-quickstart-test
compose=(docker compose -f samples/quickstart/compose.yaml)
work="$(mktemp -d)"
trap '"${compose[@]}" down >/dev/null 2>&1 || true; rm -rf "$work"' EXIT

# What the Dockerfile copies in as a program: every source of a COPY --chmod=755.
read -ra programs <<<"$(sed -n 's/^COPY --chmod=755 \(.*\) [^ ]*$/\1/p' Dockerfile | tr '\n' ' ')"
git -c core.autocrlf=true checkout-index --prefix="$work/crlf/" -- "${programs[@]}"
if grep -rl $'\r' "$work/crlf"; then
  echo "test-quickstart: Git writes CRLF into a script the image runs (see .gitattributes)" >&2
  exit 1
fi

{
  cat <<'SH'
set -euo pipefail
. scripts/end-to-end-lib.sh
fail() { echo "test-quickstart: $1" >&2; exit 1; }
# How long what the guide says "within a few seconds" may take, in seconds, and how long
# the guide's rollout schedule may: its steps' waits, and the plugin's looks between them.
step_limit=60
schedule_limit=240
devices=(linux-1 linux-2 linux-3)
# greets <line> [<device>]: whether the device's last greeting is that line. linux-1's is
# the container's output; the others' are in their logs in the container.
greets() {
  local device=${2:-linux-1} log
  if [ "$device" = linux-1 ]; then
    log="$(docker compose -f samples/quickstart/compose.yaml logs --no-log-prefix 2>/dev/null)"
  else
    log="$(docker compose -f samples/quickstart/compose.yaml exec -T quickstart \
      cat "/tmp/iof/$device.log" 2>/dev/null)" || return 1
  fi
  [ "$(grep '^greeting: ' <<<"$log" | tail -n 1)" = "$1" ]
}
# shows <device> <off|confirmed|reverted> [<revert reason>]: whether IoF holds that report
# of the flag from the device, through the guide's iof.
shows() { iof device show "$1" 2>/dev/null | report_holds new-greeting "${@:2}"; }
expect_greeting() {
  until_by "$((SECONDS + step_limit))" greets "$1" || fail "the device did not print '$1'"
}
# expect_device_greeting <device> <line>: the device prints that line.
expect_device_greeting() {
  until_by "$((SECONDS + step_limit))" greets "$2" "$1" || fail "$1 did not print '$2'"
}
# expect_report <off|confirmed|reverted> [<revert reason>]: of linux-1.
expect_report() {
  until_by "$((SECONDS + step_limit))" shows linux-1 "$@" ||
    fail "IoF did not show the flag $* on linux-1"
}
# schedule_is <state>: whether `iof schedule list` has the flag's schedule in that state.
schedule_is() {
  iof schedule list 2>/dev/null | python3 -I -c '
import json, sys
def found(value):
    if isinstance(value, dict):
        if value.get("flag") == "new-greeting" and value.get("state") == sys.argv[1]:
            return True
        value = list(value.values())
    return isinstance(value, list) and any(found(item) for item in value)
sys.exit(0 if found(json.load(sys.stdin)) else 1)
' "$1"
}
expect_schedule() {
  until_by "$((SECONDS + schedule_limit))" schedule_is "$1" ||
    fail "iof schedule list did not show the schedule of new-greeting $1"
}
# expect_every_device <state> <greeting>: every device reports the flag in that state and
# prints that greeting.
expect_every_device() {
  local device
  for device in "${devices[@]}"; do
    until_by "$((SECONDS + step_limit))" shows "$device" "$1" ||
      fail "IoF did not show the flag $1 on $device"
    until_by "$((SECONDS + step_limit))" greets "$2" "$device" ||
      fail "$device did not print '$2'"
  done
}
SH
  scripts/guide-blocks.py docs/quickstart.md
} >"$work/quickstart.sh"

# The image, built first, where a download that fails in a way that passes is tried again
# (scripts/retry.sh), so the guide's own build finds it in the cache.
scripts/retry.sh "${compose[@]}" build --quiet
bash "$work/quickstart.sh" || {
  "${compose[@]}" logs --tail 40 >&2 || true
  echo "test-quickstart: a step of the quickstart failed (the last --- line names its block)" >&2
  exit 1
}
echo "quickstart: a flag changes the simulated devices' greeting, reverts on a failed trial and" \
  "rolls out by a schedule, as docs/quickstart.md says"
