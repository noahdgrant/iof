#!/usr/bin/env bash
# Creates the Zephyr workspace that scripts/check-zephyr.sh builds in, at the release
# zephyr_version in scripts/checks/lib.sh names, with only the modules the Zephyr package
# needs, and a Python environment in it, .venv, with west and Zephyr's Python packages.
#
# Usage: scripts/zephyr-workspace.sh [--no-venv] [<folder>]
#
# With no folder it makes the workspace where the checks look for one when ZEPHYR_BASE is not
# set, ${XDG_DATA_HOME:-$HOME/.local/share}/iof/zephyr-<release> (zephyr_workspace_dir in
# scripts/checks/lib.sh), so that they need no variable. With a folder, set ZEPHYR_BASE to
# <folder>/zephyr and put <folder>/.venv/bin on PATH. --no-venv makes no Python environment
# and takes west and Zephyr's Python packages from PATH, as in Zephyr's CI image.
#
# Needs git, make, python3 with its venv module (python3-venv on Debian and Ubuntu), and the
# network. The Zephyr SDK is installed apart; Zephyr's CMake package finds it.
set -euo pipefail
usage="usage: scripts/zephyr-workspace.sh [--no-venv] [<folder>]"
venv=true
if [ "${1:-}" = --no-venv ]; then
  venv=false
  shift
fi
[ $# -le 1 ] || { echo "$usage" >&2; exit 2; }
case ${1:-} in -*) echo "$usage" >&2; exit 2 ;; esac
here="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=scripts/checks/lib.sh
. "$here/checks/lib.sh"
# west clones with git, and pip downloads, neither of which tries again here, so each goes
# through scripts/retry.sh.
# shellcheck source=scripts/retry.sh
. "$here/retry.sh"
version="$(zephyr_version)"
# The commit of Zephyr's tag v$version. A tag can move, so the clone is checked against it.
zephyr_commit=3568e1b6d5cdd51a6b964a2a1d6d29200fea2056
folder=${1:-$(zephyr_workspace_dir)}
if [ -e "$folder/.west" ]; then
  echo "scripts/zephyr-workspace.sh: $folder is a west workspace already; remove it to make it again" >&2
  exit 1
fi
mkdir -p "$folder"
folder="$(cd "$folder" && pwd)"
# The workspace's own Python environment, with west, so that nothing needs installing first.
if $venv; then
  python3 -m venv "$folder/.venv"
  export VIRTUAL_ENV="$folder/.venv"
  export PATH="$folder/.venv/bin:$PATH"
  retry python -m pip install --quiet west
fi
# A try that fails leaves .west behind, which the next would refuse.
west_init() {
  west init -m https://github.com/zephyrproject-rtos/zephyr --mr "v$version" "$folder" ||
    { local code=$?; rm -rf "$folder/.west" "$folder/zephyr"; return "$code"; }
}
retry west_init
cd "$folder"
actual=$(git -C zephyr rev-parse HEAD)
if [ "$actual" != "$zephyr_commit" ]; then
  echo "zephyr v$version is $actual, expected $zephyr_commit" >&2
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
# Zephyr's Python packages, which twister and the builds need, as this release of Zephyr
# names them.
if $venv; then
  retry python -m pip install --quiet -r zephyr/scripts/requirements.txt
fi
# BabbleSim's physical layer and its devices, built as it documents (32-bit C libraries).
make -C tools/bsim everything -j"$(nproc)" BSIM_OUT_PATH="$PWD/tools/bsim" \
  BSIM_COMPONENTS_PATH="$PWD/tools/bsim/components" >/dev/null
echo "Zephyr $version workspace made in $folder"
