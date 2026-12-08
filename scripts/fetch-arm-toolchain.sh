#!/usr/bin/env bash
# Gets the Arm GNU Toolchain (arm-none-eabi-gcc with newlib) from Arm's own downloads, so
# the CI jobs that build firmware need no package mirror for it.
#
#   scripts/fetch-arm-toolchain.sh <cache directory> <destination>
#
# The archive is downloaded into the cache directory, or taken from it, and checked either
# way against the checksum Arm publishes beside it (scripts/fetch-pinned.py). It is
# unpacked into the destination, and the directory holding the compiler is printed, to put
# on PATH. For x86_64 Linux only. Exits 0, or as fetch-pinned.py or tar did.
set -euo pipefail
[ $# -eq 2 ] || { echo "usage: scripts/fetch-arm-toolchain.sh <cache directory> <destination>" >&2; exit 2; }
# The release Ubuntu 24.04 packages as gcc-arm-none-eabi. The checksum is the one in the
# .sha256asc file at the same address.
version=13.2.rel1
archive="arm-gnu-toolchain-$version-x86_64-arm-none-eabi.tar.xz"
url="${IOF_ARM_TOOLCHAIN_URL:-https://developer.arm.com/-/media/Files/downloads/gnu/$version/binrel/$archive}"
sha256="${IOF_ARM_TOOLCHAIN_SHA256:-6cd1bbc1d9ae57312bcd169ae283153a9572bd6a8e4eeae2fedfbc33b115fdbb}"

"$(dirname "$0")/fetch-pinned.py" "$url" "$sha256" "$1/$archive"
mkdir -p "$2"
tar -xJf "$1/$archive" -C "$2" --strip-components=1
cd "$2/bin"
pwd
