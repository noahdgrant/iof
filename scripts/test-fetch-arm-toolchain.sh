#!/usr/bin/env bash
# Tests scripts/fetch-arm-toolchain.sh with a small archive in place of Arm's: it unpacks
# the compiler and prints where it is, uses a cached archive with no download, and unpacks
# nothing from an archive with the wrong checksum.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
status=0

mkdir -p "$work/arm-gnu-toolchain-x/bin"
printf '#!/bin/sh\necho fake gcc\n' >"$work/arm-gnu-toolchain-x/bin/arm-none-eabi-gcc"
chmod +x "$work/arm-gnu-toolchain-x/bin/arm-none-eabi-gcc"
tar -C "$work" -cJf "$work/arm.tar.xz" arm-gnu-toolchain-x
sha="$(sha256sum "$work/arm.tar.xz" | cut -d' ' -f1)"

# run <url> <sha256> <destination>: sets out (stdout) and code.
run() {
  code=0
  out="$(IOF_ARM_TOOLCHAIN_URL="$1" IOF_ARM_TOOLCHAIN_SHA256="$2" IOF_FETCH_RETRY_WAIT=0 \
    scripts/fetch-arm-toolchain.sh "$work/cache" "$3" 2>"$work/err")" || code=$?
}
fail() { echo "test-fetch-arm-toolchain: $1" >&2; cat "$work/err" >&2; status=1; }

run "file://$work/arm.tar.xz" "$sha" "$work/first"
[ "$code" = 0 ] || fail "a good archive: exit $code, want 0"
[ "$out" = "$work/first/bin" ] || fail "a good archive: printed '$out', want $work/first/bin"
[ "$("$work/first/bin/arm-none-eabi-gcc" 2>&1)" = "fake gcc" ] || fail "a good archive: no compiler"

run "file://$work/no-such-file" "$sha" "$work/cached"
[ "$code" = 0 ] && [ -x "$work/cached/bin/arm-none-eabi-gcc" ] ||
  fail "a cached archive: want it unpacked with no download"

rm -rf "$work/cache"
run "file://$work/arm.tar.xz" "$(printf '0%.0s' {1..64})" "$work/wrong"
[ "$code" != 0 ] || fail "a wrong checksum: exit 0"
[ ! -e "$work/wrong" ] && [ -z "$out" ] || fail "a wrong checksum: unpacked or printed"

[ "$status" != 0 ] || echo "fetch-arm-toolchain: every case passes"
exit "$status"
