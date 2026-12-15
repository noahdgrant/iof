#!/usr/bin/env bash
# Builds firmware for the STM32L476 on a system that is not Zephyr, such as a port's
# examples/stm32l476 or a sample, with the Zephyr SDK's Arm compiler: the image must fit the
# first flash bank, as the second is the agent's store. Prints `PASS build_<name>`, or the
# build's output and `FAIL build_<name>` and exits 1.
#
#   scripts/build-chip-firmware.sh [--refuses <message>] <name> <folder> [<cmake argument>...]
#
# With --refuses the build must not configure, and must say that message. Needs
# ZEPHYR_SDK_INSTALL_DIR (use_chip_compiler in scripts/checks/lib.sh), cmake, ninja and the
# network, for the kernel, ST's HAL and its device files.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
refuses=""
if [ "${1:-}" = --refuses ]; then refuses=${2:?no message}; shift 2; fi
[ $# -ge 2 ] || { echo "usage: scripts/build-chip-firmware.sh [--refuses <message>] <name> <folder> [<cmake argument>...]" >&2; exit 2; }
name=$1 source=$2
shift 2
sdk="${ZEPHYR_SDK_INSTALL_DIR:?set it to the Zephyr SDK}"
out="$(mktemp -d)"
trap 'rm -rf "$out"' EXIT
fail() { cat "$out/log"; echo "FAIL build_$name$1"; exit 1; }
configure=(cmake -GNinja -S "$source" -B "$out/build"
  -DCMAKE_TOOLCHAIN_FILE="$PWD/agent/ports/chip/examples/stm32l476/toolchain.cmake"
  -DIOF_ARM_PREFIX="$sdk/arm-zephyr-eabi/bin/arm-zephyr-eabi-" "$@")
if [ -n "$refuses" ]; then
  ! "${configure[@]}" >"$out/log" 2>&1 || fail ": built, but should fail"
  tr -s ' \n' ' ' <"$out/log" | grep -qF -- "$refuses" || fail ": failed without the message"
else
  { "${configure[@]}" && cmake --build "$out/build"; } >"$out/log" 2>&1 || fail ""
fi
echo "PASS build_$name"
