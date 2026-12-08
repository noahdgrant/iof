#!/usr/bin/env bash
# The ThreadX sample (samples/threadx/serial) on the board of the hardware tests (IOF-146,
# IOF-147, IOF-150), the STM32L476 Discovery kit, through the Raspberry Pi it is plugged
# into. docs/hardware-tests.md says how to set up the rig, and scripts/board-sample-lib.sh
# what the test does once the sample is built.
#
# Needs cargo, python3, cmake, ninja, arm-none-eabi-gcc (or the compiler IOF_ARM_PREFIX
# names), and ssh to the Pi without a password.
# Usage: scripts/test-board-threadx.sh <pi>, <pi> an ssh destination such as
# pi@raspberrypi. Exits 0 when every step passes.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
[ $# -eq 1 ] || { echo "usage: scripts/test-board-threadx.sh <pi>" >&2; exit 2; }
pi=$1
# shellcheck source=scripts/board-sample-lib.sh
. scripts/board-sample-lib.sh

cmake -GNinja -S samples/threadx/serial -B "$out/build" \
  -DCMAKE_TOOLCHAIN_FILE="$PWD/agent/ports/freertos/examples/stm32l476/toolchain.cmake" \
  ${IOF_ARM_PREFIX:+-DIOF_ARM_PREFIX="$IOF_ARM_PREFIX"} >"$out/build.log" 2>&1 &&
  cmake --build "$out/build" >>"$out/build.log" 2>&1 ||
  { cat "$out/build.log"; fail "the sample did not build"; }

board_sample_test "$out/build/app.elf"
