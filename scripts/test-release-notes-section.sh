#!/usr/bin/env bash
# Tests scripts/release-notes-section.sh, which the release workflow uses to put the
# agent's flash and RAM (IOF-100) and the flag set sizes (IOF-255) in the release notes:
# it adds a section, replaces one an earlier run added, and keeps every other part of the
# notes.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
edit=scripts/release-notes-section.sh
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
status=0
printf '## Agent flash and RAM\n\n| new |\n' >"$work/section"

expect() { # expect "<case>" "<body>" "<notes>"
  printf '%s' "$2" >"$work/body"
  got="$("$edit" "$work/body" "$work/section")"
  if [ "$got" != "$3" ]; then
    printf 'release-notes-section: %s: expected\n%s\ngot\n%s\n' "$1" "$3" "$got" >&2
    status=1
  fi
}

expect "an empty body" "" '## Agent flash and RAM

| new |'
expect "no earlier section" "## What's Changed
* a change

" "## What's Changed
* a change

## Agent flash and RAM

| new |"
expect "an earlier section at the end" "## What's Changed
* a change

## Agent flash and RAM

| old |
" "## What's Changed
* a change

## Agent flash and RAM

| new |"
expect "an earlier section before another heading" "## What's Changed
* a change

## Agent flash and RAM

| old |

## New Contributors
* someone
" "## What's Changed
* a change

## New Contributors
* someone

## Agent flash and RAM

| new |"
expect "a body edited on the web, with CRLF" $'Notes\r\n\r\n## Agent flash and RAM\r\n\r\n| old |\r\n' \
  $'Notes\r\n\n## Agent flash and RAM\n\n| new |'

# The two sections of a release sit side by side, each replaced by its own heading.
printf '## Flag set size\n\n| sizes |\n' >"$work/sizes"
printf '## Agent flash and RAM\n\n| old |\n\n## Flag set size\n\n| old |\n' >"$work/body"
"$edit" "$work/body" "$work/section" >"$work/both"
got="$("$edit" "$work/both" "$work/sizes")"
want='## Agent flash and RAM

| new |

## Flag set size

| sizes |'
[ "$got" = "$want" ] ||
  { printf 'release-notes-section: both sections: expected\n%s\ngot\n%s\n' "$want" "$got" >&2; status=1; }

headless=0
printf '| no heading |\n' >"$work/headless"
"$edit" "$work/body" "$work/headless" >"$work/out" 2>/dev/null || headless=$?
[ "$headless" = 1 ] && [ ! -s "$work/out" ] ||
  { echo "release-notes-section: a section with no heading exited $headless and printed $(cat "$work/out")" >&2; status=1; }

usage=0
"$edit" "$work/body" >/dev/null 2>&1 || usage=$?
[ "$usage" = 2 ] || { echo "release-notes-section: with one argument it exited $usage, not 2" >&2; status=1; }
missing=0
"$edit" "$work/none" "$work/section" >"$work/out" 2>/dev/null || missing=$?
[ "$missing" = 1 ] && [ ! -s "$work/out" ] ||
  { echo "release-notes-section: with no body file it exited $missing and printed $(cat "$work/out")" >&2; status=1; }

[ "$status" = 0 ] && echo "release notes: each section is added once, and the rest kept"
exit "$status"
