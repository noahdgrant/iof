#!/usr/bin/env bash
# Tests scripts/footprint.sh on the platforms named (IOF-288, IOF-289, IOF-290): each gives
# the agent's flash and RAM at both example slot sizes, where the RAM of the larger one is
# larger by its larger receive buffer, names its build and times a signature check; writes
# gives every platform's figures. On zephyr it also checks wrong uses, a failing build and
# the board of the hardware tests with p256-m, which builds that board's overlay. Each
# platform needs what scripts/footprint.sh says it does.
#
# Usage: scripts/test-footprint.sh <platform>...
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
fail() { echo "test-footprint: $1" >&2; exit 1; }
[ $# -ge 1 ] || { echo "usage: scripts/test-footprint.sh <platform>..." >&2; exit 2; }
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# exits <status> <case> <command>...
exits() {
  local want=$1 what=$2 status=0
  shift 2
  "$@" >"$work/out" 2>"$work/err" || status=$?
  [ "$status" = "$want" ] || fail "$what exited $status, not $want: $(cat "$work/err")"
  [ ! -s "$work/out" ] || fail "$what printed: $(cat "$work/out")"
}

# size_of <rows> <platform> <slot> <column>
size_of() { awk -F'\t' -v p="$2" -v s="$3" -v c="$4" '$1 == "size" && $2 == p && $3 == s { print $c }' <<<"$1"; }

check_sizes() { # check_sizes <rows> <platform>
  local small large grew
  small="$(size_of "$1" "$2" 1024 4)"
  large="$(size_of "$1" "$2" 4096 4)"
  [[ $small =~ ^[0-9]+$ && $large =~ ^[0-9]+$ ]] && [ "$small" -gt 0 ] || fail "$2: no flash figures:
$1"
  grew=$(($(size_of "$1" "$2" 4096 5) - $(size_of "$1" "$2" 1024 5)))
  # One receive buffer, or two where the layer holds a set of its own until the main loop
  # takes it (bare metal). A linker may round a section up.
  local buffers=1
  [ "$2" != baremetal ] || buffers=2
  [ "$grew" -ge $((3072 * buffers - 32)) ] && [ "$grew" -le $((3072 * buffers + 32)) ] ||
    fail "$2: RAM grew by $grew bytes for a 3072-byte larger receive buffer"
  grep -q "^build	$2	." <<<"$1" || fail "$2: the build is not named"
}

check_verify() { # check_verify <rows> <platform> <part of the emulator's name>
  grep -qE "^verify	$2	[1-9][0-9]*	.*$3" <<<"$1" || fail "$2: no signature check timed on $3:
$1"
}

test_zephyr() {
  local rows board_rows
  # Without ZEPHYR_BASE it looks for the workspace scripts/zephyr-workspace.sh makes, here in
  # a folder that has none.
  exits 2 "with no ZEPHYR_BASE and no workspace" \
    env -u ZEPHYR_BASE XDG_DATA_HOME="$work" scripts/footprint.sh zephyr
  exits 2 "with three arguments" scripts/footprint.sh zephyr mps2/an385 tests/signing-time/p256m.conf extra
  exits 2 "with no platform" scripts/footprint.sh
  exits 2 "with an unknown platform" scripts/footprint.sh windows
  exits 2 "with a configuration file that is not there" scripts/footprint.sh zephyr mps2/an385 no-such.conf
  grep -qF "footprint: no configuration file no-such.conf" "$work/err" || fail "a missing configuration file was not named"
  # A workspace that is not one fails the build, and the script with it.
  exits 1 "with a failing build" env ZEPHYR_BASE="$work" scripts/footprint.sh zephyr
  grep -qF "footprint: the slot_none build failed" "$work/err" || fail "a failing build did not say so"

  rows="$(scripts/footprint.sh zephyr)"
  check_sizes "$rows" zephyr
  check_verify "$rows" zephyr "mps2/an385"
  grep -qF "mps2/an385 (Cortex-M3, emulated), Zephyr 4.3.0, arm-zephyr-eabi-gcc" <<<"$rows" ||
    fail "the build is not named: $rows"

  # The board of the hardware tests, with p256-m in place of mbedTLS's own P-256 code: its
  # overlay gives the agent its partition there, and the agent takes less flash.
  board_rows="$(scripts/footprint.sh zephyr stm32l476g_disco tests/signing-time/p256m.conf)"
  check_sizes "$board_rows" zephyr
  grep -qF "stm32l476g_disco (Cortex-M4)" <<<"$board_rows" &&
    grep -qF "tests/signing-time/p256m.conf" <<<"$board_rows" || fail "the board's build is not named: $board_rows"
  ! grep -q '^verify' <<<"$board_rows" || fail "a board's time was given with no board: $board_rows"
  [ "$(size_of "$board_rows" zephyr 1024 4)" -lt "$(size_of "$rows" zephyr 1024 4)" ] ||
    fail "with p256-m on the board the agent takes no less flash: $board_rows"
}

# A signature time is taken from a whole line only, and QEMU and the compiler are the
# Zephyr SDK's where Zephyr looks for it, with no variable set. A stand-in for QEMU
# prints the line in two halves, far enough apart that the script reads the first alone.
check_found_sdk() {
  local sdk="$work/sdk" bin real rows
  bin="$sdk/sysroots/x86_64-pokysdk-linux/usr/bin"
  mkdir -p "$bin"
  # shellcheck source=scripts/checks/lib.sh
  real="$(. scripts/checks/lib.sh && use_zephyr_workspace; use_zephyr_sdk && echo "${ZEPHYR_SDK_INSTALL_DIR:-}")"
  echo 0.0.0 >"$sdk/sdk_version"
  [ ! -d "$real/arm-zephyr-eabi" ] || ln -s "$real/arm-zephyr-eabi" "$sdk/arm-zephyr-eabi"
  printf '%s\n' '#!/usr/bin/env bash' "printf 'footprint verify_us=70'" 'sleep 2' \
    "printf '9240\r\n'" 'exec sleep 600' >"$bin/qemu-system-arm"
  chmod +x "$bin/qemu-system-arm"
  rows="$(env -u ZEPHYR_SDK_INSTALL_DIR -u IOF_QEMU_ARM IOF_ZEPHYR_SDK_SEARCH="$sdk" \
    scripts/footprint.sh baremetal)"
  grep -q "^verify	baremetal	709240	" <<<"$rows" || fail "not the whole time, from the SDK's QEMU: $rows"
  [ ! -e "$sdk/arm-zephyr-eabi" ] || [ -n "${IOF_ARM_PREFIX:-}" ] ||
    grep -q "^build	baremetal	.*arm-zephyr-eabi-gcc" <<<"$rows" || fail "not the SDK's compiler: $rows"

  # A run that ends with no time, as a crash does, says so and shows what it printed.
  printf '%s\n' '#!/usr/bin/env bash' 'echo "stand-in: crashed"' 'exit 1' >"$bin/qemu-system-arm"
  local status=0
  IOF_QEMU_ARM="$bin/qemu-system-arm" scripts/footprint.sh baremetal >"$work/out" 2>"$work/err" || status=$?
  [ "$status" = 1 ] || fail "with no time printed it exited $status, not 1"
  grep -qF "no signature check was timed on QEMU mps2-an386" "$work/err" &&
    grep -qF "stand-in: crashed" "$work/err" || fail "a run with no time did not say so: $(cat "$work/err")"
  ! grep -q '^verify' "$work/out" || fail "a time was given with none printed: $(cat "$work/out")"
}

for platform in "$@"; do
  case $platform in
  zephyr) test_zephyr ;;
  writes)
    rows="$(scripts/footprint.sh writes)"
    for name in zephyr nuttx freertos threadx baremetal linux; do
      # With RAM kept: each hour six saves of the count and one that clears it, and the
      # day with a change adds the set and the flag it turns on.
      grep -q "^writes	$name	168	174	check-in each hour" <<<"$rows" || fail "writes for $name: $rows"
    done
    # A restart writes nothing until something changes. The report of a change adds one save,
    # which the first report of a boot makes.
    grep -q "^writes	esp-idf	0	7	.*deep sleep" <<<"$rows" || fail "writes for esp-idf: $rows"
    ;;
  *)
    rows="$(scripts/footprint.sh "$platform")"
    check_sizes "$rows" "$platform"
    case $platform in
    freertos | threadx | baremetal) check_verify "$rows" "$platform" "QEMU mps2-an386" ;;
    esp-idf) check_verify "$rows" "$platform" "QEMU esp32" ;;
    nuttx) check_verify "$rows" "$platform" "NuttX's simulator" ;;
    linux) check_verify "$rows" "$platform" "not a board" ;;
    esac
    [ "$platform" != baremetal ] || check_found_sdk
    ;;
  esac
  echo "footprint: $platform measured"
done
