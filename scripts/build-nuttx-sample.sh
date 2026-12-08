#!/usr/bin/env bash
# Builds the NuttX sample (samples/nuttx/serial) for the STM32L476 Discovery kit
# (IOF-146, IOF-152) in the directory given, which it makes: NuttX and its apps are
# cloned there, and the image is <directory>/build/nuttx. Run again, it rebuilds what
# changed.
#
#   scripts/build-nuttx-sample.sh <directory>
#
# It needs git, cmake, ninja, make, arm-none-eabi-gcc, python3 with pip (or pip3), and the
# network, for NuttX, its apps, mbedTLS, littlefs and zcbor.
set -euo pipefail
[ $# -eq 1 ] || { echo "usage: scripts/build-nuttx-sample.sh <directory>" >&2; exit 2; }
mkdir -p "$1"
work="$(cd "$1" && pwd)"
cd "$(git -C "$(dirname "$0")" rev-parse --show-toplevel)"
for tool in git cmake ninja make python3 arm-none-eabi-gcc; do
  command -v "$tool" >/dev/null || { echo "scripts/build-nuttx-sample.sh: missing: $tool" >&2; exit 1; }
done
# shellcheck source=scripts/nuttx-lib.sh
. scripts/nuttx-lib.sh
nuttx_fetch "$work" "$PWD/samples/nuttx/serial"
# The application is the system's first program, on a stack that holds a signature check.
# USART2 is the link to the connector and no console, takes a whole flag set while the
# application is busy, and can be set to raw bytes. The LEDs are the application's.
nuttx_disco_config "$work" 'CONFIG_INIT_ENTRYPOINT="iof_sample_main"' CONFIG_INIT_STACKSIZE=16384 \
  CONFIG_IOF_SAMPLE_SERIAL=y CONFIG_USART2_SERIAL_CONSOLE=n CONFIG_NO_SERIAL_CONSOLE=y \
  CONFIG_SERIAL_TERMIOS=y CONFIG_USART2_RXBUFSIZE=2048 CONFIG_ARCH_LEDS=n
nuttx_disco_build "$work"
echo "built $work/build/nuttx"
