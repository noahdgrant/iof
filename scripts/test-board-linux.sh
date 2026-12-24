#!/usr/bin/env bash
# The agent's crash and power-cut tests on a real Linux board (IOF-25, IOF-26, IOF-153,
# IOF-154; design/posix.md), the Raspberry Pi of the hardware tests. The Pi runs the
# agent itself, so nothing else is plugged in. docs/hardware-tests.md says how to set up
# the rig.
#
# This machine sends the agent's source to the Pi, which builds the test program
# (agent/ports/posix/board/board_test.c) with cmake and gcc. For each case the Pi starts
# the agent with a flag on trial that the program has read as on, ends the run one way,
# and starts the agent again, which says whether the flag is still on:
#
# - kill: the process is killed with SIGKILL; the flag reverts (IOF-153);
# - clean-exit: the process ends by SIGTERM and shuts the port down; the flag stays on;
# - clean-reboot: the same, then the board restarts with `reboot`; the flag stays on
#   (IOF-154);
# - power-cut: the board restarts at once with no sync (`echo b > /proc/sysrq-trigger`),
#   the nearest a Pi can come to a cut of power; the flag stays on (IOF-26, IOF-154);
# - watchdog: the program arms /dev/watchdog and stops feeding it; the flag reverts
#   (IOF-153);
# - panic: a kernel panic (`echo c > /proc/sysrq-trigger`, with kernel.panic set so the
#   board restarts); the flag reverts (IOF-153).
#
# The Pi's kernel names no reset cause (no /sys/class/watchdog/watchdog0/bootstatus), so
# the crash cases run with an unknown restart counted as a crash, and the cut of power
# with one counted as a cut of power: the choice iof_posix_config.unknown_reboot gives.
# A real cut of power, and a board whose watchdog names its reset, need a person.
#
# The port needs OpenSSL 3, which Raspberry Pi OS 11 lacks (it has 1.1.1). The first run
# builds OpenSSL 3 on the Pi from the source this machine downloads, in
# /var/tmp/iof-openssl3, and later runs reuse it.
#
# Needs ssh to the Pi without a password, sudo there without a password, and cmake, gcc,
# make and perl on it, and python3 here. Usage: scripts/test-board-linux.sh <pi>, <pi> an ssh
# destination such as pi@raspberrypi. Exits 0 when every case passes.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
[ $# -eq 1 ] || { echo "usage: scripts/test-board-linux.sh <pi>" >&2; exit 2; }
pi=$1
# How long the board may take to come back after a restart, in seconds.
boot_limit=240

out="$(mktemp -d)"
remote=""
cleanup() {
  [ -z "$remote" ] || ssh "$pi" "sudo pkill -f '^$remote/build/ports/posix/posix_board_test' ; rm -rf '$remote'" || true
  rm -rf "$out"
}
trap cleanup EXIT
fail() { echo "test-board-linux: $1" >&2; exit 1; }

# Under /var/tmp, which a restart keeps, as /tmp may not be.
remote="$(ssh "$pi" mktemp -d /var/tmp/iof-board-linux.XXXXXX)"
# OpenSSL 3, built once.
openssl_dir=/var/tmp/iof-openssl3
if ! ssh "$pi" "test -f '$openssl_dir/lib/libcrypto.so.3' || test -f '$openssl_dir/lib/libcrypto.a'"; then
  openssl_version=3.0.15
  openssl_sha256=23c666d0edf20f14249b3d8f0368acaee9ab585b09e1de82107c66e1f3ec9533
  # Tried again when it fails in a way that passes, and checked against its hash.
  scripts/fetch-pinned.py \
    "https://github.com/openssl/openssl/releases/download/openssl-$openssl_version/openssl-$openssl_version.tar.gz" \
    "$openssl_sha256" "$out/openssl.tar.gz" || fail "cannot download the OpenSSL source"
  echo "building OpenSSL $openssl_version on the Pi, which takes a while"
  ssh "$pi" "cat > '$remote/openssl.tar.gz'" <"$out/openssl.tar.gz"
  ssh "$pi" "cd '$remote' && tar -xzf openssl.tar.gz && cd openssl-$openssl_version &&
    target=\$(case \$(gcc -dumpmachine) in arm-*) echo linux-armv4;; esac) &&
    ./Configure \$target --prefix='$openssl_dir' --libdir=lib no-tests shared >/dev/null &&
    make -j4 build_libs >'$remote/openssl.log' 2>&1 && make install_dev install_runtime_libs >>'$remote/openssl.log' 2>&1" ||
    { ssh "$pi" "tail -20 '$remote/openssl.log'" >&2 || true; fail "the Pi could not build OpenSSL"; }
fi
# The sources, and the zcbor the build would download, which the Pi may not reach.
cmake -S agent -B "$out/local" >/dev/null
tar -C "$out/local/_deps" -cf - zcbor-src |
  ssh "$pi" "tar -C '$remote' -xf -"
tar -cf - agent protocol | ssh "$pi" "tar -C '$remote' -xf -"
ssh "$pi" "cd '$remote' && cmake -S agent -B build -DOPENSSL_ROOT_DIR='$openssl_dir' -DFETCHCONTENT_SOURCE_DIR_ZCBOR='$remote/zcbor-src' >/dev/null && cmake --build build --target posix_board_test >/dev/null" ||
  fail "the Pi could not build the test program"

prog="$remote/build/ports/posix/posix_board_test"
export_libs="LD_LIBRARY_PATH=$openssl_dir/lib"
state="/var/tmp/iof-board-linux"
retained="/run/iof-board-linux.retained"

# later <command>: has the Pi run a command in two seconds, detached, so ssh returns before
# the command takes the board down.
# pause: nothing tells the Pi that ssh has returned.
later() { on_pi "sudo sh -c '(sleep 2; $1) >/dev/null 2>&1 </dev/null &'"; }
# on_pi <command>: runs a command on the Pi.
on_pi() { ssh "$pi" "$1"; }
boot_id() { on_pi "cat /proc/sys/kernel/random/boot_id" 2>/dev/null; }
# wait_reboot <old boot id>: waits until the Pi answers with another boot.
wait_reboot() {
  local waited=0 now
  while [ "$waited" -lt "$boot_limit" ]; do
    # pause: a board that starts tells nobody.
    sleep 5
    waited=$((waited + 5))
    now="$(ssh -o ConnectTimeout=3 -o BatchMode=yes "$pi" "cat /proc/sys/kernel/random/boot_id" 2>/dev/null || true)"
    if [ -n "$now" ] && [ "$now" != "$1" ]; then return 0; fi
  done
  return 1
}
# fresh: a new device, with no record of an earlier run.
fresh() { on_pi "sudo rm -rf '$state' '$retained'"; }
# hold <unknown> [watchdog]: starts the program, which holds a flag on trial it has read,
# and waits until it says READY.
hold() {
  on_pi "sudo rm -f '$remote/hold.log'; sudo sh -c \"$export_libs nohup setsid '$prog' '$state' '$retained' $1 hold ${2:-} >'$remote/hold.log' 2>&1 </dev/null &\""
  local i
  for i in $(seq 30); do
    on_pi "grep -q READY '$remote/hold.log'" 2>/dev/null && return 0
    # pause: before ssh asks again.
    sleep 1
  done
  on_pi "cat '$remote/hold.log'" >&2 || true
  return 1
}
# end <signal>: sends the program the signal, and gives it a moment to end.
end() {
  on_pi "sudo pkill -$1 -f '^$prog'"
  # pause: a process tells no other shell when it ends.
  sleep 1
}
# query <unknown>: starts the agent again and prints "on" or "off".
query() {
  on_pi "sudo env $export_libs '$prog' '$state' '$retained' $1 query" | sed -n 's/^new-filter //p'
}

failures=0
# verdict <case> <expected> <got> <what the case shows>
verdict() {
  if [ "$3" = "$2" ]; then
    echo "PASS $1: new-filter $3 ($4)"
  else
    echo "FAIL $1: new-filter $3, expected $2 ($4)"
    failures=$((failures + 1))
  fi
}

run_case() {
  local name=$1
  echo "-- $name"
  fresh
  case $name in
  kill)
    hold crash || fail "kill: the program did not start"
    end 9
    verdict kill off "$(query crash)" "a process that died abnormally, IOF-153"
    ;;
  clean-exit)
    hold crash || fail "clean-exit: the program did not start"
    end TERM
    verdict clean-exit on "$(query crash)" "a clean shutdown, IOF-154"
    ;;
  clean-reboot)
    hold crash || fail "clean-reboot: the program did not start"
    end TERM
    local old; old="$(boot_id)"
    later "reboot"
    wait_reboot "$old" || fail "clean-reboot: the board did not come back"
    verdict clean-reboot on "$(query crash)" "a clean restart, IOF-154"
    ;;
  power-cut)
    hold power-cut || fail "power-cut: the program did not start"
    local old; old="$(boot_id)"
    on_pi "sudo sh -c 'echo 1 > /proc/sys/kernel/sysrq'" && later "echo b > /proc/sysrq-trigger"
    wait_reboot "$old" || fail "power-cut: the board did not come back"
    verdict power-cut on "$(query power-cut)" "a restart with no sync, as a cut of power ends a run, IOF-26"
    ;;
  watchdog)
    hold crash watchdog || fail "watchdog: the program did not start"
    local old; old="$(boot_id)"
    wait_reboot "$old" || fail "watchdog: the board did not reset"
    verdict watchdog off "$(query crash)" "a watchdog reset, IOF-153"
    ;;
  panic)
    hold crash || fail "panic: the program did not start"
    local old; old="$(boot_id)"
    on_pi "sudo sysctl -w kernel.panic=5 >/dev/null && sudo sh -c 'echo 1 > /proc/sys/kernel/sysrq'" && later "echo c > /proc/sysrq-trigger"
    wait_reboot "$old" || fail "panic: the board did not restart after the panic"
    verdict panic off "$(query crash)" "a kernel panic, IOF-153"
    ;;
  esac
}

for c in kill clean-exit clean-reboot power-cut watchdog panic; do
  run_case "$c"
done
fresh
[ "$failures" -eq 0 ] || fail "$failures case(s) failed"
echo "test-board-linux: all cases passed"
