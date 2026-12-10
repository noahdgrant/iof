#!/usr/bin/env bash
# Creates the Zephyr 4.3.0 workspace that scripts/check-zephyr.sh builds in, with only
# the modules the Zephyr package needs. Usage: scripts/zephyr-workspace.sh <folder>.
# Needs west and the Zephyr SDK; then set ZEPHYR_BASE=<folder>/zephyr.
set -euo pipefail
folder=${1:?usage: scripts/zephyr-workspace.sh <folder>}
# west clones with git, which tries nothing again, so each clone goes through scripts/retry.sh.
# shellcheck source=scripts/retry.sh
. "$(dirname "$0")/retry.sh"
# v4.3.0. A tag can move, so the clone is checked against its commit.
zephyr_commit=3568e1b6d5cdd51a6b964a2a1d6d29200fea2056
if [ -e "$folder/.west" ]; then
  echo "scripts/zephyr-workspace.sh: $folder is a west workspace already" >&2
  exit 1
fi
# A try that fails leaves .west behind, which the next would refuse.
west_init() {
  west init -m https://github.com/zephyrproject-rtos/zephyr --mr v4.3.0 "$folder" ||
    { local code=$?; rm -rf "$folder/.west" "$folder/zephyr"; return "$code"; }
}
retry west_init
cd "$folder"
actual=$(git -C zephyr rev-parse HEAD)
if [ "$actual" != "$zephyr_commit" ]; then
  echo "zephyr v4.3.0 is $actual, expected $zephyr_commit" >&2
  exit 1
fi
# PSA Crypto comes from mbedtls and the core decodes with zcbor. native_sim needs no other
# module; the Cortex-M board scripts/footprint.sh builds for also needs CMSIS (cmsis_6),
# and the board of the hardware tests, which scripts/check-zephyr.sh builds the end-to-end
# device for, also needs ST's HAL (hal_stm32). Zephyr's west.yml pins each module to a
# commit.
# The Zephyr gateway of the BLE transport also builds for the nRF52840 DK, which needs
# Nordic's HAL (hal_nordic).
# scripts/test-ble-radio.sh also runs the BLE devices on Zephyr's BLE simulation, nrf52_bsim,
# which needs BabbleSim (its group, and nrf_hw_models, the nRF hardware models the board builds on).
west config manifest.group-filter -- '+babblesim'
west config manifest.project-filter -- '-.*,+mbedtls,+zcbor,+cmsis_6,+hal_stm32,+hal_nordic,+babblesim_.*,+bsim,+nrf_hw_models'
retry west update --narrow -o=--depth=1
# BabbleSim's physical layer and its devices, built as it documents (32-bit C libraries).
make -C tools/bsim everything -j"$(nproc)" BSIM_OUT_PATH="$PWD/tools/bsim" \
  BSIM_COMPONENTS_PATH="$PWD/tools/bsim/components" >/dev/null
