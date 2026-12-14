#!/usr/bin/env bash
# Tests drop_each_datagram of scripts/end-to-end-lib.sh, the loop of
# scripts/test-end-to-end.sh that drops each datagram in turn, with a stub for run_case, and
# side_by_side, which runs the cases of the end-to-end tests several at once, the ports
# free_port gives them, and the folders e2e_dirs gives a test. It needs no device, no server and no Zephyr.
set -euo pipefail
# What a case here leaves out, the part does not (pass_not_kept in scripts/checks/lib.sh).
unset IOF_CHECK_NOT_KEPT
cd "$(git rev-parse --show-toplevel)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
fail() { echo "test-end-to-end-drops: $1" >&2; exit 1; }
# shellcheck source=scripts/end-to-end-lib.sh
. scripts/end-to-end-lib.sh
# What a script that sources the library stops after each case: nothing here.
stop_all() { :; }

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
    cases="$(mktemp -d -p "$tmp")" attempts=3 IOF_E2E_JOBS=4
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
expect "each datagram above the least that never comes is skipped" 0 "PASS LwM2M 1.0, nothing dropped: 4 datagrams
PASS LwM2M 1.0, dropping #1
PASS LwM2M 1.0, dropping #2
AGAIN LwM2M 1.0, dropping datagram 3: the case passed before it came
AGAIN LwM2M 1.0, dropping datagram 3: the case passed before it came
AGAIN LwM2M 1.0, dropping datagram 3: the case passed before it came
SKIP LwM2M 1.0, datagram 3: it came only in slow runs
AGAIN LwM2M 1.0, dropping datagram 4: the case passed before it came
AGAIN LwM2M 1.0, dropping datagram 4: the case passed before it came
AGAIN LwM2M 1.0, dropping datagram 4: the case passed before it came
SKIP LwM2M 1.0, datagram 4: it came only in slow runs"

loop 2 1 1 3 3 3
expect "a datagram up to the least that never comes fails its case alone" 1 "PASS LwM2M 1.0, nothing dropped: 3 datagrams
PASS LwM2M 1.0, dropping #1
AGAIN LwM2M 1.0, dropping datagram 2: the case passed before it came
AGAIN LwM2M 1.0, dropping datagram 2: the case passed before it came
AGAIN LwM2M 1.0, dropping datagram 2: the case passed before it came
LwM2M 1.0, dropping datagram 2: it never came in 3 runs
AGAIN LwM2M 1.0, dropping datagram 3: the case passed before it came
AGAIN LwM2M 1.0, dropping datagram 3: the case passed before it came
AGAIN LwM2M 1.0, dropping datagram 3: the case passed before it came
SKIP LwM2M 1.0, datagram 3: it came only in slow runs
failed: v1.0-datagram-2"

loop 3 3 1 3 2 3
expect "a clean run shorter than the least fails" 1 \
  "LwM2M 1.0: a run passed after 2 datagrams, and every run exchanges at least 3"

# side <jobs> <script>: runs the script in a shell of its own that has the library, as a
# test script does, so that a case stops at its first failing command. It sets status and
# output, and cases is the folder the case logs went to.
side() {
  cases="$(mktemp -d -p "$tmp")"
  status=0
  output="$(IOF_E2E_JOBS=$1 cases="$cases" bash -c '
    set -euo pipefail
    . scripts/end-to-end-lib.sh
    pids=()
    stop_all() { for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; echo "stopped"; done; }
    fail() { echo "$1"; exit 1; }
    trap stop_cases EXIT
    '"$2" 2>&1)" || status=$?
  # bash 5.2 says this now and then of a subshell that has background processes of its own.
  output="$(grep -v 'wait_for: No record of process' <<<"$output" || true)"
}

# A case that fails does so alone: the others run to their end, each case's output is whole
# and in the order given, and a command that fails ends only its case.
side 3 'one() { echo "start $1"; [ "$1" != b ] || false; echo "end $1"; }
side_by_side t one a b c'
expect "one failing case" 1 "start a
end a
start b
start c
end c
failed: t-b"
[ "$(cat "$cases/t-b.log")" = "start b" ] || fail "the failing case's log is not kept"
[ "$(cat "$cases/t-c.log")" = "start c
end c" ] || fail "a passing case's log is not kept"

# Cases run at once, and no more than IOF_E2E_JOBS of them. Each of the first two waits for
# the other to start, so they pass only when both run at once.
side 2 'one() {
  touch "$cases/here-$1"
  if [ "$1" -le 2 ]; then
    deadline=$((SECONDS + 30))
    until_by "$deadline" test -e "$cases/here-$((3 - $1))"
  else
    # The third starts only once one of the first two has ended.
    ls "$cases"/ended-* >/dev/null
  fi
  touch "$cases/ended-$1"
  echo "case $1"
}
side_by_side t one 1 2 3'
expect "two at once" 0 "case 1
case 2
case 3"

# What a case starts is stopped as it ends, and what it exports no other case sees.
side 1 'one() { [ -z "${SEEN:-}" ] || echo "saw $SEEN"; export SEEN=$1; sleep 5 & pids+=($!); echo "case $1"; }
side_by_side t one a b'
expect "each case has its own processes and variables" 0 "case a
stopped
case b
stopped"

# A test that is stopped stops the cases it started, and what they started.
side 2 'one() { sleep 60 & pids+=($!); echo $! >"$cases/sleep-$1"; wait; }
# It is stopped once both sleeps are running: a signal that reaches a process the shell has
# just forked, before its program starts, is lost.
running() { [ -s "$cases/sleep-$1" ] && [ "$(cat "/proc/$(cat "$cases/sleep-$1")/comm")" = sleep ]; }
(until running a && running b; do sleep 0.05; done; kill -TERM $$) &
side_by_side t one a b'
[ "$status" = 143 ] || fail "a stopped test: status $status, wanted 143; output: $output"
for name in a b; do
  ! kill -0 "$(cat "$cases/sleep-$name")" 2>/dev/null || fail "a stopped test left case $name running"
done

# A case killed where it cannot say how it ended has failed.
side 1 'one() { kill -KILL "$BASHPID"; }
side_by_side t one a'
# The shell also says that it was killed.
[ "$status" = 1 ] && [[ "$output" == *"failed: t-a" ]] ||
  fail "a case killed outright: status $status; output: $output"

# IOF_E2E_JOBS must be a number of cases; without it, the machine's cores run.
side 0 'one() { :; }
side_by_side t one a'
expect "no cases at once" 1 "IOF_E2E_JOBS must be a number of cases to run at once, not '0'"
side many 'one() { :; }
side_by_side t one a'
expect "not a number" 1 "IOF_E2E_JOBS must be a number of cases to run at once, not 'many'"
[ "$(IOF_E2E_JOBS='' case_jobs)" = "$(nproc)" ] || fail "without IOF_E2E_JOBS, not one case a core"

# dirs <test> [<variable>=<value>...]: what e2e_dirs sets for the test of that name, in the
# folder $tmp/repo, with $tmp/out its temporary folder and only those variables set.
dirs() {
  local test=$1
  shift
  (cd "$tmp/repo" && env -u IOF_E2E_BUILD_DIR -u IOF_E2E_LOGS "$@" bash -c '
    set -euo pipefail
    . "$1/scripts/end-to-end-lib.sh"
    out=$2
    e2e_dirs "$3"
    for dir in "$builds" "$cases" "$port_dir"; do [ -d "$dir" ] || echo "no folder $dir"; done
    printf "%s\n" "$builds" "$cases" "$port_dir"
  ' dirs "$OLDPWD" "$tmp/out" "$test")
}
mkdir -p "$tmp/repo" "$tmp/out"
repo="$(realpath "$tmp/repo")" temp="$(realpath "$tmp")"

# Unset, the devices are built in the test's temporary folder and the logs are kept in the
# repository. A test empties its own log folder as it starts, and no other test's.
mkdir -p "$repo/build/end-to-end-logs/serial" "$repo/build/end-to-end-logs/mqtt"
touch "$repo/build/end-to-end-logs/serial/old.log" "$repo/build/end-to-end-logs/mqtt/kept.log"
got="$(dirs serial)"
[ "$got" = "$tmp/out
$repo/build/end-to-end-logs/serial
$tmp/out/ports" ] || fail "e2e_dirs with nothing set: $got"
[ ! -e "$repo/build/end-to-end-logs/serial/old.log" ] || fail "e2e_dirs kept the test's old logs"
[ -e "$repo/build/end-to-end-logs/mqtt/kept.log" ] || fail "e2e_dirs removed another test's logs"

# IOF_E2E_BUILD_DIR is where the devices are built and kept, for each test apart, and
# IOF_E2E_LOGS where the logs go. Either may be relative.
rm -rf "$tmp/out/ports"
mkdir -p "$repo/kept/serial"
touch "$repo/kept/serial/device"
got="$(dirs serial IOF_E2E_BUILD_DIR=kept IOF_E2E_LOGS="$temp/logs")"
[ "$got" = "$repo/kept/serial
$temp/logs/serial
$tmp/out/ports" ] || fail "e2e_dirs with both folders set: $got"
[ -e "$repo/kept/serial/device" ] || fail "e2e_dirs removed a device it was to keep"

# free_port gives no port twice to the cases of a run, and none that the kernel hands out
# by itself, so that no case's traffic reaches another's.
port_dir="$(mktemp -d -p "$tmp")"
low="$(cut -f1 /proc/sys/net/ipv4/ip_local_port_range)"
ports="$(for _ in $(seq 1 20); do free_port SOCK_DGRAM; free_port SOCK_STREAM; done)"
[ "$(sort -u <<<"$ports" | wc -l)" = 40 ] || fail "free_port gave a port twice: $ports"
for port in $ports; do
  [ "$low" -le 20000 ] || [ "$port" -lt "$low" ] || fail "free_port gave $port, which the kernel may hand out"
done
# A port already given to a case of the run is not given again.
rm -rf "$port_dir" && mkdir "$port_dir"
for port in $(seq 10000 "$((low - 1))"); do : >"$port_dir/$port"; done
rm "$port_dir/12345"
[ "$low" -le 20000 ] || [ "$(free_port SOCK_STREAM)" = 12345 ] || fail "free_port gave a port taken by another case"

echo "test-end-to-end-drops: passed"
