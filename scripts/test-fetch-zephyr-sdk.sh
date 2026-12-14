#!/usr/bin/env bash
# Tests scripts/fetch-zephyr-sdk.sh with small archives in place of the SDK's: it lays the
# compiler and what the host tools' installer unpacks out as the SDK is, unpacks nothing when
# a checksum is wrong, and shows the installer's output when that fails.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
status=0
release="$work/release"
mkdir -p "$release" "$work/arm-zephyr-eabi/bin"
printf '#!/bin/sh\necho fake gcc\n' >"$work/arm-zephyr-eabi/bin/arm-zephyr-eabi-gcc"
chmod +x "$work/arm-zephyr-eabi/bin/arm-zephyr-eabi-gcc"
tar -C "$work" -cJf "$release/toolchain_linux-x86_64_arm-zephyr-eabi.tar.xz" arm-zephyr-eabi
# hosttools <command>: the archive, whose installer runs that command.
hosttools() {
  printf '#!/bin/sh\n[ "$1 $2 $3" = "-y -d ." ] || exit 9\n%s\n' "$1" >"$work/zephyr-sdk-x86_64-hosttools-standalone-0.9.sh"
  chmod +x "$work/zephyr-sdk-x86_64-hosttools-standalone-0.9.sh"
  tar -C "$work" -cJf "$release/hosttools_linux-x86_64.tar.xz" zephyr-sdk-x86_64-hosttools-standalone-0.9.sh
}
sum() { sha256sum "$release/$1" | cut -d' ' -f1; }
# run <destination> [<toolchain's sha256>]: sets code.
run() {
  code=0
  IOF_ZEPHYR_SDK_URL="file://$release" IOF_FETCH_RETRY_WAIT=0 \
    IOF_ZEPHYR_SDK_TOOLCHAIN_SHA256="${2:-$(sum toolchain_linux-x86_64_arm-zephyr-eabi.tar.xz)}" \
    IOF_ZEPHYR_SDK_HOSTTOOLS_SHA256="$(sum hosttools_linux-x86_64.tar.xz)" \
    scripts/fetch-zephyr-sdk.sh "$1" >"$work/out" 2>&1 || code=$?
}
fail() { echo "test-fetch-zephyr-sdk: $1" >&2; cat "$work/out" >&2; status=1; }

hosttools 'mkdir sysroots && echo qemu >sysroots/qemu'
run "$work/sdk"
[ "$code" = 0 ] || fail "good archives: exit $code, want 0"
[ "$("$work/sdk/arm-zephyr-eabi/bin/arm-zephyr-eabi-gcc" 2>&1)" = "fake gcc" ] || fail "good archives: no compiler"
[ -f "$work/sdk/sysroots/qemu" ] || fail "good archives: the host tools are not in the SDK"
[ "$(cat "$work/sdk/sdk_version")" = "$(scripts/fetch-zephyr-sdk.sh --version)" ] || fail "good archives: no version"

run "$work/wrong" "$(printf '0%.0s' {1..64})"
[ "$code" != 0 ] && [ ! -e "$work/wrong" ] || fail "a wrong checksum: exit $code, or unpacked"

hosttools 'echo no room; exit 1'
run "$work/failed"
[ "$code" != 0 ] && grep -q 'no room' "$work/out" || fail "a failed installer: exit $code, or its output hidden"

[ "$status" != 0 ] || echo "fetch-zephyr-sdk: every case passes"
exit "$status"
