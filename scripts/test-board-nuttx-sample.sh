#!/usr/bin/env bash
# The NuttX sample (samples/nuttx/serial) on the board of the hardware tests (IOF-146,
# IOF-152), the STM32L476 Discovery kit, through the Raspberry Pi it is plugged into.
# docs/hardware-tests.md says how to set up the rig, and scripts/board-sample-lib.sh what
# the test does once the sample is built.
#
# Needs cargo, python3, what scripts/build-nuttx-sample.sh needs, and ssh to the Pi without
# a password.
# Usage: scripts/test-board-nuttx-sample.sh <pi>, <pi> an ssh destination such as
# pi@raspberrypi. Exits 0 when every step passes.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
[ $# -eq 1 ] || { echo "usage: scripts/test-board-nuttx-sample.sh <pi>" >&2; exit 2; }
pi=$1
# shellcheck source=scripts/board-sample-lib.sh
. scripts/board-sample-lib.sh

scripts/build-nuttx-sample.sh "$out/nuttx" >"$out/build.log" 2>&1 ||
  { cat "$out/build.log"; fail "the sample did not build"; }

board_sample_test "$out/nuttx/build/nuttx"
