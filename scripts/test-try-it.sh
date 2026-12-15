#!/usr/bin/env bash
# The try-it image (docs/try-it.md), built from this checkout and run as the guide runs it,
# on two free loopback ports in place of the guide's: it says it is not for production in its
# log and on its pages, a person signs in through its Dex as the guide's user and is an
# install admin, and its simulated devices check in and run the sample flag as set. Needs
# Docker, curl and python3.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
. scripts/end-to-end-lib.sh
image=iof-try:check
work="$(mktemp -d)"
container=""
cleanup() {
  if [ -n "$container" ]; then docker rm -f "$container" >/dev/null 2>&1 || true; fi
  rm -rf "$work"
}
trap cleanup EXIT
fail() {
  if [ -n "$container" ]; then docker logs --tail 40 "$container" >&2 || true; fi
  echo "test-try-it: $1" >&2
  exit 1
}

# The guide's command publishes each port on loopback alone.
grep -qF 'docker run --rm -p 127.0.0.1:8080:8080 -p 127.0.0.1:5556:5556 ghcr.io/' docs/try-it.md ||
  fail "docs/try-it.md does not run the image on loopback ports alone"

# Its bases and crates are downloaded, so it is tried again as scripts/retry.sh says.
scripts/retry.sh docker build -q --target try -t "$image" . >/dev/null

# The browser and the server reach Dex at the same address, so each port is published as
# itself.
read -r port dex_port < <(python3 -c '
import socket
held = [socket.socket() for _ in range(2)]
for one in held:
    one.bind(("127.0.0.1", 0))
print(*(one.getsockname()[1] for one in held))')
container="$(docker run -d -e IOF_TRY_PORT="$port" -e IOF_TRY_DEX_PORT="$dex_port" \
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
grep -q "iof-try: NOT FOR PRODUCTION" "$work/log" || fail "the log does not say it is not for production"
grep -q "iof-server: this install is for trying IoF and not for production" "$work/log" ||
  fail "the server does not say it is not for production"

web="http://localhost:$port"
status="$(curl -s -o "$work/page" -w '%{http_code}' "$web/flags")"
[ "$status" = 200 ] && grep -q '<meta name="iof-not-for-production" content="true"' "$work/page" ||
  fail "GET /flags answered $status with no banner: $(cat "$work/page")"

samples/try-it/sign-in.py "$web" you@example.com try-iof >"$work/session" ||
  fail "the guide's user cannot sign in"
python3 -I - "$work/session" <<'PY' || fail "the user is not an install admin: $(cat "$work/session")"
import json, sys
session = json.load(open(sys.argv[1]))
sys.exit(0 if session["install_admin"] and session["name"] == "you" else 1)
PY

# The devices checked in and run the sample flag: on for linux-1 and the group lab, which
# holds linux-2, and off for linux-3.
iof() { docker exec "$container" iof "$@"; }
shows() { iof device show "$1" 2>/dev/null | report_holds new-greeting "$2"; }
for expected in "linux-1 confirmed" "linux-2 confirmed" "linux-3 off"; do
  # shellcheck disable=SC2086
  until_by "$((SECONDS + 60))" shows $expected || fail "IoF does not show $expected"
done
echo "try-it: the image serves its web UI, signs its user in, and its devices check in"
