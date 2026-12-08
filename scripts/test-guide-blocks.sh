#!/usr/bin/env bash
# Tests scripts/guide-blocks.py, which turns a guide's ```sh blocks into the script
# scripts/test-guides.sh runs. Each case gives it small guides and checks the exact
# script it writes, or that it refuses them. Needs no Docker.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
failures=0
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# check <case> <want pass|fail> <expected stdout, or text stderr must contain> <guide>...
# Each guide is the text of a file named a.md, b.md... in that order.
check() {
  local name=$1 want=$2 expected=$3 got letter=a guides=()
  shift 3
  rm -rf "${work:?}"/*
  for text in "$@"; do
    printf '%s' "$text" >"$work/$letter.md"
    guides+=("$work/$letter.md")
    letter=$(echo "$letter" | tr a-y b-z)
  done
  if python3 scripts/guide-blocks.py "${guides[@]}" >"$work/out" 2>"$work/err"; then
    got=pass
  else
    got=fail
  fi
  local where=${work}/
  if [ "$got" != "$want" ]; then
    echo "$name: expected $want, got $got"; cat "$work/out" "$work/err"
    failures=$((failures + 1))
  elif [ "$want" = pass ] && [ "$(sed "s|$where||g" "$work/out")" != "$expected" ]; then
    echo "$name: wrote"; sed "s|$where||g" "$work/out"; echo "expected"; echo "$expected"
    failures=$((failures + 1))
  elif [ "$want" = fail ] && ! sed "s|$where||g" "$work/err" | grep -qF "$expected"; then
    echo "$name: stderr lacks \"$expected\""; cat "$work/err"
    failures=$((failures + 1))
  fi
}

check "a block with no marker runs" pass \
'echo "--- a.md:3"
echo one
echo two' \
'# Guide

```sh
echo one
echo two
```
'

check "blocks of several guides run in order" pass \
'echo "--- a.md:1"
echo a
echo "--- b.md:1"
echo b' \
'```sh
echo a
```
' \
'```sh
echo b
```
'

check "skip covers the next block only, across blank lines" pass \
'echo "--- a.md:3: not run (skip, it needs a phone)"
echo "--- a.md:7"
echo runs' \
'<!-- guide-test: skip, it needs a phone -->

```sh
call-a-phone
```

```sh
echo runs
```
'

check "text between a marker and a block cancels the marker" pass \
'echo "--- a.md:3"
echo runs' \
'<!-- guide-test: skip, why -->
Some text.
```sh
echo runs
```
'

check "a plain block cancels the marker" pass \
'echo "--- a.md:5"
echo runs' \
'<!-- guide-test: skip, why -->
```
POST /somewhere
```
```sh
echo runs
```
'

check "a marker that is not one the test knows is no marker" pass \
'echo "--- a.md:2"
echo runs' \
'<!-- guide-test: sometimes -->
```sh
echo runs
```
'

check "background starts the block and waits for the server" pass \
'echo "--- a.md:2: in the background"
(
serve
) >/tmp/background.log 2>&1 &
pid=$!
grep -q -m1 "iof-server: serving" < <(tail -n +1 -f --pid="$pid" /tmp/background.log) || { cat /tmp/background.log; echo "a.md:2: the server did not start" >&2; exit 1; }' \
'<!-- guide-test: background -->
```sh
serve
```
'

check "again runs the block a second time" pass \
'echo "--- a.md:2"
back-up
echo "--- a.md:2: again"
back-up' \
'<!-- guide-test: again -->
```sh
back-up
```
'

check "then runs a command after the next block only" pass \
'echo "--- a.md:2"
turn-it-on
echo "--- a.md:2: then"
expect_on '\''new greeting'\''
echo "--- a.md:5"
echo runs' \
'<!-- guide-test: then expect_on '\''new greeting'\'' -->
```sh
turn-it-on
```
```sh
echo runs
```
'

check "a block that is not closed fails" fail "a.md:1: the block is not closed" \
'```sh
echo one
'

check "a guide with no sh block fails" fail "b.md: holds no \`\`\`sh block to run" \
'```sh
echo a
```
' \
'Only text, and a plain block:
```
text
```
'

check "no guide fails" fail "usage: guide-blocks.py"

if [ "$failures" -gt 0 ]; then
  echo "test-guide-blocks: $failures case(s) failed" >&2
  exit 1
fi
echo "guide blocks: runs sh blocks in order; skip, background, again and then apply to the next block only"
