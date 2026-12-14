#!/usr/bin/env bash
# Tests scripts/check-old-words.sh: in a small repository it names a line with an old name of
# disabling a flag, and passes a decision that has one and a process that is killed.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
failures=0
git init -q "$work"

# case_ <want pass|fail> <file> <line>: checks a repository with that one line.
case_() {
  local got=pass
  mkdir -p "$work/$(dirname "$2")"
  printf 'first\n%s\n' "$3" >"$work/$2"
  scripts/check-old-words.sh "$work" >"$work/.git/out" 2>&1 || got=fail
  if [ "$got" != "$1" ] || { [ "$1" = fail ] && ! grep -qF "$2:2:$3" "$work/.git/out"; }; then
    echo "$2: '$3': expected $1, got $got"; cat "$work/.git/out"
    failures=$((failures + 1))
  fi
  rm "$work/$2"
}

case_ fail docs/a.md '  iof flag kill fast_gps'
case_ fail web/src/a.ts '  api.PUT("/v1/flags/{name}/kill", at)'
case_ fail web/src/a.ts 'const off = { killed: null };'
case_ fail server/a.rs '    Permission::FlagsKill,'
case_ fail samples/a.c '    case IOF_REASON_KILL:'
case_ fail a.toml 'restore_on_lift = true'
case_ fail docs/a.md 'An operator kills a flag, then lifts the kill.'
case_ fail docs/a.md 'A kill waits for the next check-in.'
case_ pass design/x/decisions/2026-12-10-a.md 'An operator kills a flag.'
case_ pass docs/a.md 'A power cut killed the process, and kill -9 "$pid" is no flag.'
case_ pass docs/a.md 'It is no flag kind for permissions or a kill switch.'
case_ pass src/a.py '    process.kill()'
[ "$failures" = 0 ] || exit 1
echo 'check-old-words: every case is told'
