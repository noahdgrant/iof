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
# How long what the guide says "within a few seconds" may take, in seconds.
step_limit=60
# greets <line>: whether the device's last greeting is that line.
greets() {
  [ "$(docker compose -f samples/quickstart/compose.yaml logs --no-log-prefix 2>/dev/null |
    grep '^greeting: ' | tail -n 1)" = "$1" ]
}
# shows <off|confirmed>: whether IoF holds that report of the flag, through the guide's iof.
shows() { iof device show linux-1 2>/dev/null | report_holds new-greeting "$1"; }
expect_greeting() {
  until_by "$((SECONDS + step_limit))" greets "$1" || fail "the device did not print '$1'"
}
expect_report() {
  until_by "$((SECONDS + step_limit))" shows "$1" || fail "IoF did not show the flag $1"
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
echo "quickstart: a flag changes the simulated device's greeting, as docs/quickstart.md says"
