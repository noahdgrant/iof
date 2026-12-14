#!/usr/bin/env bash
# Tests scripts/cache-mtimes.py, which gives a fresh checkout's unchanged files the times
# they had when CI saved its builds, so cargo and ninja rebuild only what changed.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
script="$PWD/scripts/cache-mtimes.py"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
fail() { echo "test-cache-mtimes: $1" >&2; exit 1; }

repo="$tmp/repo"
git init -q "$repo"
cd "$repo"
echo same >same
echo before >changed
echo gone >removed
mkdir dir && echo deep >"dir/with space"
ln -s same link
git add -A
touch -d @1000000000 same changed removed "dir/with space"
python3 -I "$script" save "$tmp/record/mtimes.json"

# What a later checkout has: every file written now, one changed, one gone, one new.
echo after >changed
git rm -qf removed
echo new >new
git add -A
touch -d @2000000000 same changed new "dir/with space"
python3 -I "$script" restore "$tmp/record/mtimes.json"
mtime() { stat -c %Y "$1"; }
[ "$(mtime same)" = 1000000000 ] || fail "an unchanged file did not get its time back"
[ "$(mtime "dir/with space")" = 1000000000 ] || fail "a file in a folder did not get its time back"
[ "$(mtime changed)" = 2000000000 ] || fail "a changed file got its old time, so its build would be kept"
[ "$(mtime new)" = 2000000000 ] || fail "a new file lost its time"
[ ! -e removed ] || fail "a removed file came back"

# With no cache restored there is no record, and nothing changes.
python3 -I "$script" restore "$tmp/none.json"
[ "$(mtime same)" = 1000000000 ] || fail "a missing record changed a file"

# Builds from two caches: a file only one of them has seen as it is now stays new, or the
# other would keep what it built of the old one.
other="$tmp/record/other.json"
git add -A
touch -d @900000000 same
touch -d @1500000000 changed new "dir/with space"
echo deeper >"dir/with space"
git add -A
python3 -I "$script" save "$other"
echo deep >"dir/with space"
git add -A
touch -d @2000000000 same changed new "dir/with space"
python3 -I "$script" restore "$tmp/record/mtimes.json" "$other"
[ "$(mtime same)" = 900000000 ] || fail "a file both records have did not get the older of its times"
[ "$(mtime changed)" = 2000000000 ] || fail "a file one build saw with other content got an old time"
[ "$(mtime "dir/with space")" = 2000000000 ] || fail "a file the other build saw with other content got an old time"
[ "$(mtime new)" = 2000000000 ] || fail "a file only one record has got an old time"
# A cache that was not restored has no record, and no say.
python3 -I "$script" restore "$tmp/none.json" "$other"
[ "$(mtime changed)" = 1500000000 ] || fail "a missing record kept a file from getting its time back"

status=0
python3 -I "$script" forget "$tmp/none.json" >/dev/null 2>&1 || status=$?
[ "$status" = 2 ] || fail "an unknown command exits $status, not 2"
echo "test-cache-mtimes: passed"
