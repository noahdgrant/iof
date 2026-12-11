#!/usr/bin/env bash
# Measures on the board of the hardware tests, through the Raspberry Pi it is plugged
# into, how long checking a flag set's signature takes (IOF-51, IOF-52): one ECDSA P-256
# verification and SHA-256 over 256 bytes to 1 KB, with Zephyr's default mbedTLS and with
# the p256-m driver. docs/hardware-tests.md says how to set up the rig; this needs only the
# ST-Link cable, and OpenOCD on the Pi.
#
# For each configuration this machine builds tests/signing-time for the board, and the
# Pi flashes it with OpenOCD and reads the board's console until the application says
# it is done. It prints the configuration, the build's flash and RAM, and the
# application's lines, each starting "sigtime:".
#
# Needs ZEPHYR_BASE (a Zephyr 4.3 workspace, see scripts/zephyr-workspace.sh) and ssh to
# the Pi without a password.
# Usage: scripts/measure-board-signing.sh <pi>, <pi> an ssh destination such as
# pi@raspberrypi. Exits 0 when the application finished on the board in each
# configuration.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
[ $# -eq 1 ] || { echo "usage: scripts/measure-board-signing.sh <pi>" >&2; exit 2; }
pi=$1
# shellcheck source=scripts/checks/lib.sh
. scripts/checks/lib.sh
use_zephyr_workspace || true
: "${ZEPHYR_BASE:?$(zephyr_workspace_hint)}"
# shellcheck source=scripts/board-lib.sh
. scripts/board-lib.sh
app=tests/signing-time
# Ten verifications take about 45 s with Zephyr's default mbedTLS.
limit_s=180

out="$(mktemp -d)"
remote=""
reader=""
stop_reader() {
  if [ -n "$reader" ]; then
    board_console_stop
    kill "$reader" 2>/dev/null || true
    wait "$reader" 2>/dev/null || true
    reader=""
  fi
}
cleanup() {
  stop_reader
  board_remote_remove
  rm -rf "$out"
}
trap cleanup EXIT
fail() { echo "measure-board-signing: $1" >&2; exit 1; }

configs=(default p256m)
for config in "${configs[@]}"; do
  extra=()
  [ "$config" = default ] || extra=(-DEXTRA_CONF_FILE=p256m.conf)
  { cmake -GNinja -S "$app" -B "$out/$config" -DBOARD="$board" "${extra[@]}" &&
    cmake --build "$out/$config"; } >"$out/$config.log" 2>&1 ||
    { cat "$out/$config.log" >&2; fail "the $config build failed"; }
done

board_remote_make || fail "cannot reach the Pi at $pi"
for config in "${configs[@]}"; do
  scp -q "$out/$config/zephyr/zephyr.elf" "$pi:$remote/$config.elf" ||
    fail "cannot copy the $config image to $pi"
done

for config in "${configs[@]}"; do
  echo "## $config"
  sed -n 's/^ *\(FLASH\|RAM\): *\([0-9]* B\) .*/\1: \2/p' "$out/$config.log"
  log="$out/$config.console"
  board_console "$log"
  reader=$!
  board_flash "$remote/$config.elf" "$out/$config.flash.log" ||
    { cat "$out/$config.flash.log" >&2; fail "the board was not flashed with the $config image"; }
  deadline=$((SECONDS + limit_s))
  until grep -qE '^sigtime: (done|.* failed)' "$log"; do
    [ "$SECONDS" -lt "$deadline" ] || { cat "$log" >&2; fail "$config: the application did not finish within ${limit_s}s"; }
    sleep 1
  done
  stop_reader
  grep '^sigtime:' "$log"
  grep -q '^sigtime: done$' "$log" || fail "$config: the application failed on the board"
done
