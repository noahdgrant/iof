#!/usr/bin/env bash
# Two branches that each add a flag file merge with no conflict, and the merged folder
# makes one header with both flags (design: agent v1.6). Usage: flags_merge.sh <iof_flags.cmake>
set -euo pipefail
generator="$1"
repo="$(mktemp -d)"
trap 'rm -rf "$repo"' EXIT
cd "$repo"
git init -q -b main
git config user.name test
git config user.email test@example.com
git config commit.gpgsign false
mkdir flags
: > flags/existing.live
git add flags
git commit -q -m "one flag"
git checkout -q -b first
: > flags/new-filter.live
git add flags
git commit -q -m "add new-filter"
git checkout -q main
git checkout -q -b second
: > flags/new-modem.restart
git add flags
git commit -q -m "add new-modem"
git merge --no-edit first >/dev/null
cmake -DIOF_FLAGS_FOLDER="$repo/flags" -DIOF_FLAGS_HEADER_OUT="$repo/flags.h" -P "$generator"
for expected in 'X(EXISTING, "existing", IOF_LIVE)' 'X(NEW_FILTER, "new-filter", IOF_LIVE)' \
  'X(NEW_MODEM, "new-modem", IOF_RESTART)'; do
  grep -qF "$expected" flags.h || { echo "merged header lacks $expected" >&2; exit 1; }
done
