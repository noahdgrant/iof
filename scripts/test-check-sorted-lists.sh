#!/usr/bin/env bash
# Tests scripts/check-sorted-lists.sh: a marked list passes only in order, a link sorts by
# its text, a table's header is not an entry, a file with no list or an unclosed one fails, and with
# --paths a whole file of patterns is the list.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failures=0

# check <case> <want exit code> <text the output must contain> <the file's lines>
check() {
  local out code=0
  printf '%s\n' "$4" >"$work/$1"
  out=$(scripts/check-sorted-lists.sh ${options:-} "$work/$1" 2>&1) || code=$?
  if [ "$code" != "$2" ] || [[ "$out" != *"$3"* ]]; then
    echo "FAIL $1: exit $code (want $2, with '$3'), output: $out"
    failures=$((failures + 1))
  fi
}

check sorted 0 "" $'z\n# sorted:start\nadd(a)\nadd(b)\n# sorted:end\na'
check unsorted 1 "unsorted:3: 'add(a)' sorts before the entry above it" $'# sorted:start\nadd(b)\nadd(a)\n# sorted:end'
check table 0 "" $'<!-- sorted:start -->\n\n| Part | Folder |\n|---|---|\n| A | a |\n| B | b |\n\n<!-- sorted:end -->'
check unsorted-table 1 "'| A | a |' sorts before" $'<!-- sorted:start -->\n| Part | Folder |\n|---|---|\n| B | b |\n| A | a |\n<!-- sorted:end -->'
check linked 0 "" $'# sorted:start\nSerial\n[ThreadX](x.md) sample\nZephyr ([guide](a.md))\n# sorted:end'
check linked-by-bracket 1 "'[ThreadX](x.md)' sorts before" $'# sorted:start\nZephyr\n[ThreadX](x.md)\n# sorted:end'
check second-link 1 "'[A](x.md) [B](y.md)' sorts before" $'# sorted:start\n[A](x.md) [C](a.md)\n[A](x.md) [B](y.md)\n# sorted:end'
check second-list 1 "'c' sorts before" $'# sorted:start\na\n# sorted:end\n# sorted:start\nd\nc\n# sorted:end'
check no-list 1 "no list marked sorted:start" $'a\nb'
check unclosed 1 "a list has no sorted:end" $'# sorted:start\na'

# With --paths the whole file is the list: patterns, compared as written, under the comments.
check_paths() { options=--paths check "$@"; }
check_paths paths-sorted 0 "" $'# What it reads.\n# More.\n^a/\n^b/'
check_paths paths-unsorted 1 "paths-unsorted:2: '^a/' sorts before the entry above it" $'^b/\n^a/'
# A bracket and a group that read as a Markdown link are still a pattern.
check_paths paths-not-links 1 "'^[ab](c)' sorts before" $'^[z](a)\n^[ab](c)'
check_paths paths-comment-below 1 "paths-comment-below:2: only the comments at the top" $'^a/\n# Why.\n^b/'
check_paths paths-blank 1 "paths-blank:2: only the comments at the top" $'^a/\n\n^b/'
check_paths paths-empty 0 "" '# Nothing yet.'

if [ "$failures" -ne 0 ]; then
  echo "test-check-sorted-lists: $failures case(s) failed" >&2
  exit 1
fi
echo "sorted lists: every case passes"
