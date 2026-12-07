#!/usr/bin/env bash
# Tests drop_each_datagram of scripts/end-to-end-lib.sh, the loop of
# scripts/test-end-to-end.sh that drops each datagram in turn, with a stub for run_case, so
# it needs no device, no server and no Zephyr.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
fail() { echo "test-end-to-end-drops: $1" >&2; exit 1; }
# shellcheck source=scripts/end-to-end-lib.sh
. scripts/end-to-end-lib.sh

# run_case <dir> <version> <drop>, standing in for the real one. A case that drops nothing
# carries the next number in clean. One that drops a datagram sees it when it is at most
# comes, from its run number late on.
run_case() {
  local dir=$1 drop=$3
  mkdir "$dir"
  : >"$dir/leshan.log"
  if [ "$drop" = 0 ]; then
    echo "${clean[${dir##*-} - 1]}" >"$dir/carried"
  elif [ "$drop" -le "$comes" ] && [ "${dir##*-}" -ge "$late" ]; then
    echo "relay: #$drop DROPPED" >"$dir/leshan.log"
  fi
}

# loop <least> <comes> <late> <clean>...: runs the loop in a shell of its own, as fail ends
# it. It sets status and output.
loop() {
  local least=$1
  comes=$2 late=$3
  shift 3
  clean=("$@")
  status=0
  output="$(
    # Read by drop_each_datagram.
    out="$(mktemp -d -p "$tmp")" attempts=3
    fail() { echo "$1"; exit 1; }
    drop_each_datagram 1.0 "$least"
  )" || status=$?
}

# expect <what> <status> <output>
expect() {
  [ "$status" = "$2" ] && [ "$output" = "$3" ] ||
    fail "$1: status $status, wanted $2; output:
$output
wanted:
$3"
}

loop 2 3 1 3 3 3
expect "every datagram comes" 0 "PASS LwM2M 1.0, nothing dropped: 3 datagrams
PASS LwM2M 1.0, dropping #1
PASS LwM2M 1.0, dropping #2
PASS LwM2M 1.0, dropping #3"

loop 2 2 1 4 2 4
expect "the fewest of the clean runs counts" 0 "PASS LwM2M 1.0, nothing dropped: 2 datagrams
PASS LwM2M 1.0, dropping #1
PASS LwM2M 1.0, dropping #2"

loop 1 1 2 1 1 1
expect "a datagram that comes on the second run" 0 "PASS LwM2M 1.0, nothing dropped: 1 datagrams
AGAIN LwM2M 1.0, dropping datagram 1: the case passed before it came
PASS LwM2M 1.0, dropping #1"

loop 2 2 1 4 4 4
expect "a tail above the least that never comes is skipped" 0 "PASS LwM2M 1.0, nothing dropped: 4 datagrams
PASS LwM2M 1.0, dropping #1
PASS LwM2M 1.0, dropping #2
AGAIN LwM2M 1.0, dropping datagram 3: the case passed before it came
AGAIN LwM2M 1.0, dropping datagram 3: the case passed before it came
AGAIN LwM2M 1.0, dropping datagram 3: the case passed before it came
SKIP LwM2M 1.0, datagrams 3 to 4: they came only in slow runs"

loop 2 1 1 4 4 4
expect "a datagram up to the least that never comes fails" 1 "PASS LwM2M 1.0, nothing dropped: 4 datagrams
PASS LwM2M 1.0, dropping #1
AGAIN LwM2M 1.0, dropping datagram 2: the case passed before it came
AGAIN LwM2M 1.0, dropping datagram 2: the case passed before it came
AGAIN LwM2M 1.0, dropping datagram 2: the case passed before it came
LwM2M 1.0, dropping datagram 2: it never came in 3 runs"

loop 3 3 1 3 2 3
expect "a clean run shorter than the least fails" 1 \
  "LwM2M 1.0: a run passed after 2 datagrams, and every run exchanges at least 3"

echo "test-end-to-end-drops: passed"
