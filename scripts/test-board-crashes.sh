#!/usr/bin/env bash
# The agent's crash and power-cut tests on the board of the hardware tests (IOF-25,
# IOF-26, IOF-27, IOF-50; design/agent.md, Crash detection and read marks), the
# STM32L476 Discovery kit, through the Raspberry Pi it is plugged into.
# docs/hardware-tests.md says how to set up the rig.
#
# This machine builds the test application for the board in each form: "retained" and
# "flash", tests/board-crash with read marks in retained memory or in flash; "freertos",
# "threadx", "baremetal" and "rust", below. All print the same lines on the same console. For each form, each case
# erases all of the board's flash, its flag store with it, flashes the application and
# waits until it has taken a flag set that puts flag-a and flag-b on trial and read
# flag-a as on. It then ends the boot, through the console, one way:
#
# - watchdog: the application stops feeding the watchdog;
# - lockup: the core locks up, and the watchdog resets it;
# - fatal: a fatal error, whose handler calls iof_record_fatal;
# - power: the Pi cuts the board's power, turns it on again and asks for the start line
#   until the board answers;
# - confirmed: the application confirms flag-a, then stops feeding the watchdog.
#
# A case passes when the next start says the reset it expects, and after a watchdog reset,
# a lockup or a fatal error flag-a reverted and flag-b still on trial (IOF-25), after a
# power cut both still on trial (IOF-26), and after the confirmed case flag-a confirmed and
# flag-b still on trial (IOF-27). It prints PASS or FAIL for each case, and a failed case
# shows the board's console. It leaves the board powered and nothing running on the Pi.
#
# A third form runs the same cases on FreeRTOS (IOF-60, design/platforms.md): the example
# of the chip struct in agent/ports/freertos/examples/stm32l476, built with
# arm-none-eabi-gcc, or the compiler IOF_ARM_PREFIX names. A fatal error there ends in
# iof_freertos_record_fatal, which has the watchdog reset the device. "threadx" runs them
# on ThreadX the same way (IOF-147, design/platforms.md), with the application in
# agent/ports/threadx/examples/stm32l476. "baremetal" runs them with no operating system
# (IOF-148, design/platforms.md), with the application in
# agent/ports/baremetal/examples/stm32l476. A last form, "rust",
# runs the Rust bindings' Embassy firmware of the same test
# (tests/board-crash-embassy, design/rust-bindings.md), with read marks in
# retained memory; it needs cargo and arm-none-eabi-gcc.
#
# The Zephyr forms need ZEPHYR_BASE (a Zephyr 4.3 workspace, see
# scripts/zephyr-workspace.sh). All need ssh to the Pi without a password, and sudo on the
# Pi without a password, for the power cut.
# Usage: scripts/test-board-crashes.sh <pi> [retained|flash|freertos|threadx|baremetal|rust]...,
# <pi> an ssh destination such as pi@raspberrypi; with no form it runs retained, flash,
# freertos, threadx and baremetal.
# Exits 0 when every case passes.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
usage="usage: scripts/test-board-crashes.sh <pi> [retained|flash|freertos|threadx|baremetal|rust]..."
[ $# -ge 1 ] || { echo "$usage" >&2; exit 2; }
pi=$1
shift
forms=("$@")
# shellcheck source=scripts/checks/lib.sh
. scripts/checks/lib.sh
[ ${#forms[@]} -gt 0 ] || forms=(retained flash freertos threadx baremetal)
for form in "${forms[@]}"; do
  case $form in
    retained | flash) use_zephyr_workspace || true; : "${ZEPHYR_BASE:?$(zephyr_workspace_hint)}" ;;
    freertos | threadx | baremetal | rust) ;;
    *) echo "test-board-crashes: unknown form $form" >&2; echo "$usage" >&2; exit 2 ;;
  esac
done
# shellcheck source=scripts/board-lib.sh
. scripts/board-lib.sh
endings=(watchdog lockup fatal power confirmed)
# How long the application may take to be ready, a reset to end in the next start, and
# the console to come back after the power is turned on, in seconds.
step_limit=30
# OpenOCD connects under reset to erase: it cannot attach while Zephyr's idle loop has the
# core asleep.
under_reset="-c 'reset_config srst_only srst_nogate connect_assert_srst'"
# The Pi 4 switches the power of all its USB ports together, which cuts the board and its
# ST-Link. A port that holds a device with a bound driver is turned on again at once
# unless it is first disabled.
ports="/sys/bus/usb/devices/1-1:1.0/1-1-port{1..4}"
power_off="for p in $ports; do echo 1 | sudo tee \$p/disable >/dev/null; done; sudo uhubctl -l 1-1 -a off >/dev/null; sudo uhubctl -l 2 -a off >/dev/null"
power_on="for p in $ports; do echo 0 | sudo tee \$p/disable >/dev/null; done; sudo uhubctl -l 2 -a on >/dev/null; sudo uhubctl -l 1-1 -a on >/dev/null"

out="$(mktemp -d)"
remote=""
reader=""
powered=true
# Stops the console reader, here and on the Pi, by a pattern that matches only it: one
# that matched the remote shell's own command line would kill that shell first.
stop_reader() {
  if [ -n "$reader" ]; then
    # shellcheck disable=SC2016
    ssh "$pi" 'pkill -f "^cat /dev/ttyACM0"' || true
    kill "$reader" 2>/dev/null || true
    wait "$reader" 2>/dev/null || true
    reader=""
  fi
}
cleanup() {
  stop_reader
  $powered || ssh "$pi" "$power_on" || true
  [ -z "$remote" ] || ssh "$pi" "rm -rf '$remote'" || true
  rm -rf "$out"
}
trap cleanup EXIT
fail() { echo "test-board-crashes: $1" >&2; exit 1; }
# shellcheck source=scripts/end-to-end-lib.sh
. scripts/end-to-end-lib.sh

# The application in each form, copied to a new folder on the Pi.
rust_crash=tests/board-crash-embassy
for form in "${forms[@]}"; do
  mkdir -p "$out/images/$form"
  if [ "$form" = rust ]; then
    (cd "$rust_crash" && cargo build --release --locked --target-dir "$out/build-rust") \
      >"$out/build-$form.log" 2>&1 ||
      { cat "$out/build-$form.log"; fail "the Rust application did not build"; }
    cp "$out/build-rust/thumbv7em-none-eabihf/release/iof-board-crash-embassy" \
      "$out/images/$form/image.elf"
    continue
  fi
  if [ "$form" = freertos ] || [ "$form" = threadx ] || [ "$form" = baremetal ]; then
    cmake -GNinja -S "agent/ports/$form/examples/stm32l476" -B "$out/build-$form" \
      -DCMAKE_TOOLCHAIN_FILE="$PWD/agent/ports/freertos/examples/stm32l476/toolchain.cmake" \
      ${IOF_ARM_PREFIX:+-DIOF_ARM_PREFIX="$IOF_ARM_PREFIX"} >"$out/build-$form.log" 2>&1 &&
      cmake --build "$out/build-$form" >>"$out/build-$form.log" 2>&1 ||
      { cat "$out/build-$form.log"; fail "the $form application did not build"; }
    cp "$out/build-$form/crash.elf" "$out/images/$form/image.elf"
    continue
  fi
  extra=()
  [ "$form" = retained ] || extra=(-DEXTRA_CONF_FILE=overlay-flash.conf)
  cmake -GNinja -S tests/board-crash -B "$out/build-$form" -DBOARD="$board" "${extra[@]}" \
    >"$out/build-$form.log" 2>&1 &&
    cmake --build "$out/build-$form" >>"$out/build-$form.log" 2>&1 ||
    { cat "$out/build-$form.log"; fail "the application with read marks in $form did not build"; }
  cp "$out/build-$form/zephyr/zephyr.elf" "$out/images/$form/image.elf"
done
remote="$(ssh "$pi" mktemp -d)" || fail "cannot reach the Pi at $pi"
scp -q -r "$out/images/." "$pi:$remote/" || fail "cannot copy the images to $pi"

# start_reader <log>: reads the board's console into the log, adding to it. It keeps only
# printable characters and line ends: a restart can put a stray byte on the console, which
# would make grep take the log for a binary file and print no line of it.
start_reader() {
  ssh "$pi" "stty -F $console 115200 raw -echo && exec stdbuf -oL cat $console" 2>&1 |
    LC_ALL=C stdbuf -oL tr -cd '[:print:]\t\n' >>"$1" &
  reader=$!
}

# send <command>: writes a line to the board's console.
send() { ssh "$pi" "printf '%s\n' '$1' >$console"; }

# logged_like_after <file> <line> <pattern>: whether a line of the file after that one
# matches the extended regular expression.
logged_like_after() { tail -n "+$(($2 + 1))" "$1" | grep -qE "$3"; }

# started_after <file> <line>: whether a line of the file after that one is a start line;
# when none is, asks for one. The board drops what reaches it just after the power comes
# back, so the script asks until it answers.
started_after() { logged_like_after "$1" "$2" '^crash: start ' || { send start; return 1; }; }

# console_is <present|absent>: whether the board's console is on the Pi, ready to open.
console_is() {
  if [ "$1" = present ]; then
    ssh "$pi" "stty -F $console 115200 raw -echo" 2>/dev/null
  else
    ssh "$pi" "! test -e $console"
  fi
}

# run_case <form> <ending>: one case on the board, in a new folder. Returns 1 when it fails.
run_case() {
  local form=$1 ending=$2 dir="$out/$1-$2" log="$out/$1-$2/device.log"
  local what="read marks in $form, $ending"
  [ "$form" != freertos ] || what="FreeRTOS, $ending"
  [ "$form" != threadx ] || what="ThreadX, $ending"
  [ "$form" != baremetal ] || what="bare metal, $ending"
  [ "$form" != rust ] || what="Rust bindings, $ending"
  local mark deadline resets states start
  mkdir "$dir"
  : >"$log"
  # Erasing all of the board's flash erases the flag store, so the application starts
  # fresh.
  ssh "$pi" "$openocd $under_reset -c 'init; reset halt; stm32l4x mass_erase 0; shutdown'" \
    >"$dir/erase.log" 2>&1 || { cat "$dir/erase.log" >&2; echo "FAIL $what: the board was not erased"; return 1; }
  start_reader "$log"
  ssh "$pi" "$openocd -c 'program $remote/$form/image.elf verify reset exit'" \
    >"$dir/flash.log" 2>&1 || { cat "$dir/flash.log" >&2; echo "FAIL $what: the board was not flashed"; return 1; }

  deadline=$((SECONDS + step_limit))
  until_by "$deadline" logged_after "$log" 0 'crash: ready' || {
    echo "FAIL $what: the application was not ready within ${step_limit}s"
    cat "$log" >&2
    return 1
  }
  if ! grep -qx 'crash: flag-a=on' "$log"; then
    echo "FAIL $what: flag-a must read on before the boot ends"
    cat "$log" >&2
    return 1
  fi

  mark="$(wc -l <"$log")"
  case $ending in
    watchdog | lockup | fatal) send "$ending" ;;
    confirmed)
      send confirm
      until_by "$((SECONDS + step_limit))" logged_after "$log" "$mark" 'crash: confirmed flag-a' || {
        echo "FAIL $what: the application did not confirm flag-a within ${step_limit}s"
        cat "$log" >&2
        return 1
      }
      mark="$(wc -l <"$log")"
      send watchdog
      ;;
    power)
      send power
      until_by "$((SECONDS + step_limit))" logged_after "$log" "$mark" 'crash: waiting for the power cut' || {
        echo "FAIL $what: the application did not wait for the power cut within ${step_limit}s"
        cat "$log" >&2
        return 1
      }
      # The console goes with the ST-Link, so it is read again once the power is back,
      # and the application prints its start line again.
      stop_reader
      powered=false
      ssh "$pi" "$power_off"
      until_by "$((SECONDS + step_limit))" console_is absent || {
        echo "FAIL $what: the board's console was still there ${step_limit}s after the power cut"
        return 1
      }
      ssh "$pi" "$power_on"
      powered=true
      until_by "$((SECONDS + step_limit))" console_is present || {
        echo "FAIL $what: the board's console did not come back within ${step_limit}s"
        return 1
      }
      mark="$(wc -l <"$log")"
      start_reader "$log"
      until_by "$((SECONDS + step_limit))" started_after "$log" "$mark" || true
      ;;
  esac

  deadline=$((SECONDS + step_limit))
  until_by "$deadline" logged_like_after "$log" "$mark" '^crash: start ' || {
    echo "FAIL $what: the board did not start again within ${step_limit}s"
    cat "$log" >&2
    return 1
  }
  # The start must give one of the resets the ending makes, as a regular expression, and
  # the states it leaves.
  case $ending in
    watchdog | lockup) resets=watchdog states="flag-a=reverted flag-b=trial" ;;
    # In retained memory the fatal error leaves a mark and restarts; in flash it waits for
    # the watchdog.
    fatal)
      resets=watchdog states="flag-a=reverted flag-b=trial"
      case $form in retained | rust) resets=software ;; esac
      ;;
    # Only a power-on or a brown-out reset sets these.
    power) resets="power-on|brownout" states="flag-a=trial flag-b=trial" ;;
    confirmed) resets=watchdog states="flag-a=confirmed flag-b=trial" ;;
  esac
  start="$(tail -n "+$((mark + 1))" "$log" | grep -m 1 '^crash: start ')"
  if grep -qE "^crash: start reset=([a-z-]+,)*($resets)(,[a-z-]+)* $states\$" <<<"$start"; then
    echo "PASS $what: $start"
  else
    echo "FAIL $what: expected a reset of $resets with $states, got: $start"
    cat "$log" >&2
    return 1
  fi
}

failures=0
for form in "${forms[@]}"; do
  for ending in "${endings[@]}"; do
    run_case "$form" "$ending" || failures=$((failures + 1))
    stop_reader
  done
done
[ "$failures" -eq 0 ]
