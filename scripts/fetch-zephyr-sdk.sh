#!/usr/bin/env bash
# Gets the two parts of the Zephyr SDK that the checks of FreeRTOS, ThreadX and bare metal
# use, its Arm compiler and its QEMU, so that their CI jobs need neither Zephyr's image nor
# its workspace.
#
#   scripts/fetch-zephyr-sdk.sh <destination>
#
# They are the archives of the SDK release that Zephyr names in SDK_VERSION, which Zephyr's
# image has installed and the release workflow measures the published footprint with, so the
# figures are the same wherever they are measured. scripts/check-zephyr.sh fails when Zephyr
# names another release than this script. Each is checked against the checksum the SDK
# publishes (scripts/fetch-pinned.py) and unpacked into the destination, laid out as the SDK
# is, which is then what ZEPHYR_SDK_INSTALL_DIR names. Needs python3 and xz. For x86_64 Linux
# only. Exits 0, or as fetch-pinned.py, tar or the installer did.
#
#   scripts/fetch-zephyr-sdk.sh --version    prints the release
set -euo pipefail
version=0.17.4
[ "${1:-}" != --version ] || { echo "$version"; exit 0; }
[ $# -eq 1 ] || { echo "usage: scripts/fetch-zephyr-sdk.sh <destination>|--version" >&2; exit 2; }
release="${IOF_ZEPHYR_SDK_URL:-https://github.com/zephyrproject-rtos/sdk-ng/releases/download/v$version}"
# The checksums in the release's sha256.sum.
toolchain_sha256="${IOF_ZEPHYR_SDK_TOOLCHAIN_SHA256:-1b61084fe12076a3639aa2d028b5258f41eb3d0f7d46a16264949e1d213f1915}"
hosttools_sha256="${IOF_ZEPHYR_SDK_HOSTTOOLS_SHA256:-6b57d3787c66e57c434f00b25d4599b16264f34ae842e02aefe166e22b650f65}"

fetch="$(cd "$(dirname "$0")" && pwd)/fetch-pinned.py"
archives="$(mktemp -d)"
trap 'rm -rf "$archives"' EXIT
"$fetch" "$release/toolchain_linux-x86_64_arm-zephyr-eabi.tar.xz" "$toolchain_sha256" "$archives/toolchain.tar.xz"
"$fetch" "$release/hosttools_linux-x86_64.tar.xz" "$hosttools_sha256" "$archives/hosttools.tar.xz"
mkdir -p "$1"
cd "$1"
tar -xJf "$archives/toolchain.tar.xz"
# The host tools are an installer, which puts QEMU in sysroots/ as the SDK's setup.sh has it do.
tar -xJf "$archives/hosttools.tar.xz" -C "$archives"
installers=("$archives"/zephyr-sdk-x86_64-hosttools-standalone-*.sh)
"${installers[0]}" -y -d . >"$archives/install.log" 2>&1 || { cat "$archives/install.log" >&2; exit 1; }
echo "$version" >sdk_version
