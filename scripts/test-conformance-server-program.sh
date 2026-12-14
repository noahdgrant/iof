#!/usr/bin/env bash
# Checks that each workspace scripts/conformance-workspaces.sh lists runs its conformance
# tests against the iof-server IOF_CONFORMANCE_SERVER_PROGRAM names, as
# scripts/check-earlier-connectors.sh relies on (IOF-110): with it naming a program that
# records it was started and fails, the real `cargo test` must start it and fail. A
# workspace whose run needs Docker is checked when Docker is running.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
. scripts/conformance-workspaces.sh
# shellcheck source=scripts/checks/lib.sh
. scripts/checks/lib.sh
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
fail() { echo "test-conformance-server-program: $1" >&2; exit 1; }

printf '#!/bin/sh\necho started >>"%s/started"\nexit 1\n' "$work" >"$work/iof-server"
chmod +x "$work/iof-server"

for entry in "${conformance_workspaces[@]}"; do
  read -r dir needs args <<<"$entry"
  # Its directory now; the others it names are earlier releases'.
  dir=${dir%%|*}
  if [ "$needs" = docker ] && ! docker info >/dev/null 2>&1; then
    pass_not_kept "$dir not checked: Docker is not running"
    continue
  fi
  rm -f "$work/started"
  status=0
  # shellcheck disable=SC2086 # args are separate words
  (cd "$dir" && IOF_CONFORMANCE_SERVER_PROGRAM="$work/iof-server" cargo test --locked $args) \
    >"$work/out" 2>&1 || status=$?
  [ "$status" != 0 ] || fail "$dir passed against a server that fails: $(cat "$work/out")"
  [ -s "$work/started" ] ||
    fail "$dir did not start the server IOF_CONFORMANCE_SERVER_PROGRAM names: $(tail -n 30 "$work/out")"
  echo "$dir uses the server IOF_CONFORMANCE_SERVER_PROGRAM names"
done
