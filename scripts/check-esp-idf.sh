#!/usr/bin/env bash
# Builds the agent as an ESP-IDF component and runs its tests on QEMU for the ESP32, which
# needs no board (IOF-61; design/esp-idf.md):
# - agent/ports/esp-idf/test_app, the agent on the ESP-IDF layer: boots ended by a panic,
#   the task watchdog, esp_restart and a power cut, which here is stopping QEMU and
#   starting it again on the same flash;
# - agent/ports/esp-idf/core_test_app, the core's own tests, one build each.
# Each prints TEST PASSED or TEST FAILED.
# It builds the BLE sample (samples/esp-idf/ble; IOF-329), which QEMU cannot run, as it
# emulates no radio, and with encryption required.
# It also packs the component for the ESP Component Registry and builds test_app, and the
# BLE sample with its transport on, against that package alone, so a file the package
# lacks fails here and not after a release.
# Before them, builds that must fail, one per setting the component refuses (IOF-31,
# IOF-106, IOF-130), a build that never reverts for lost contact, and builds for chips
# unlike the ESP32: RISC-V, with RTC memory (ESP32-C3) and without (ESP32-C2).
# It needs an ESP-IDF 5.3 or later, which IDF_PATH names, with its tools installed
# (`install.sh esp32,esp32c2,esp32c3`); the QEMU for the ESP32 is installed here when missing.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
if [ -z "${IDF_PATH:-}" ] || [ ! -f "$IDF_PATH/export.sh" ]; then
  echo "scripts/check-esp-idf.sh: set IDF_PATH to an ESP-IDF checkout with its tools installed" >&2
  exit 2
fi
timeout_s="${IOF_ESP_IDF_TIMEOUT_S:-300}"
apps="$PWD/agent/ports/esp-idf"
work="$(mktemp -d)"
qemu_pid=""
stop_qemu() {
  [ -z "$qemu_pid" ] || kill "$qemu_pid" 2>/dev/null || true
  [ -z "$qemu_pid" ] || wait "$qemu_pid" 2>/dev/null || true
  qemu_pid=""
}
cleanup() {
  stop_qemu
  rm -rf "$work"
}
trap cleanup EXIT

# shellcheck disable=SC1091 # ESP-IDF's own script
. "$IDF_PATH/export.sh" >/dev/null
if ! command -v qemu-system-xtensa >/dev/null; then
  python3 "$IDF_PATH/tools/idf_tools.py" install qemu-xtensa
  # shellcheck disable=SC1091
  . "$IDF_PATH/export.sh" >/dev/null
fi

# build <app> [idf.py settings...]: builds it outside the repository, with its own
# settings file, and makes one flash image: the bootloader, the partition table and the
# app, filled to 4 MB.
build() {
  local app="$1" dir="$work/$1"
  shift
  local defaults="$apps/$app/sdkconfig.defaults"
  [ ! -f "$apps/$app/sdkconfig.qemu" ] || defaults="$defaults;$apps/$app/sdkconfig.qemu"
  local idf=(idf.py -C "$apps/$app" -B "$dir" -D "SDKCONFIG=$dir.sdkconfig"
    -D "SDKCONFIG_DEFAULTS=$defaults" -D IDF_TARGET=esp32 "$@")
  "${idf[@]}" build >"$work/build.log" 2>&1 || {
    # The link command is one very long line.
    cut -c1-300 "$work/build.log" >&2
    echo "scripts/check-esp-idf.sh: $app did not build" >&2
    exit 1
  }
  (cd "$dir" && esptool.py --chip esp32 merge_bin --fill-flash-size 4MB \
    -o "$work/flash.bin" "@flash_args" >/dev/null)
}

# boot <line> <what> [qemu settings...]: starts QEMU on the flash image, which keeps what the app writes, and
# stops it once the app prints <line>. Fails, showing the log, if it prints TEST FAILED or
# halts first, or never prints it.
boot() {
  local want="$1" what="$2"
  shift 2
  : >"$work/log"
  qemu-system-xtensa -nographic -machine esp32 \
    -drive "file=$work/flash.bin,if=mtd,format=raw" "$@" </dev/null >"$work/log" 2>&1 &
  qemu_pid=$!
  # The app never ends, so stop at the verdict it prints.
  local waited
  for ((waited = 0; waited < timeout_s; waited++)); do
    if grep -aq "^$want\|^TEST FAILED\|CPU halted" "$work/log"; then break; fi
    kill -0 "$qemu_pid" 2>/dev/null || break
    sleep 1
  done
  stop_qemu
  cat "$work/log"
  if ! grep -aq "^$want" "$work/log"; then
    echo "scripts/check-esp-idf.sh: $what did not print $want (see the log above)" >&2
    exit 1
  fi
}

# configure_with <setting to drop or set>...: test_app's settings less each CONFIG_X named
# and plus each CONFIG_X=v given, then idf.py build in one folder, so each build after the
# first compiles only what changed.
configure_with() {
  local conf="$work/settings.defaults"
  cp "$apps/test_app/sdkconfig.defaults" "$conf"
  while [ $# -gt 0 ]; do
    sed -i "/^${1%%=*}=/d" "$conf"
    case $1 in *=*) echo "$1" >>"$conf" ;; esac
    shift
  done
  rm -f "$work/settings.sdkconfig"
  idf.py -C "$apps/test_app" -B "$work/settings" -D "SDKCONFIG=$work/settings.sdkconfig" \
    -D "SDKCONFIG_DEFAULTS=$conf" -D IDF_TARGET=esp32 build >"$work/build.log" 2>&1
}

# must_fail <message> <setting>...: passes when the build fails with <message>.
must_fail() {
  local message="$1"
  shift
  if configure_with "$@"; then
    echo "scripts/check-esp-idf.sh: built with $*, but should fail with: $message" >&2
    exit 1
  fi
  # CMake wraps a long message over several lines.
  if ! tr -s ' \n' '  ' <"$work/build.log" | grep -qF -- "$message"; then
    cut -c1-300 "$work/build.log" >&2
    echo "scripts/check-esp-idf.sh: the build with $* failed without: $message" >&2
    exit 1
  fi
  echo "PASS the build with $* is refused"
}

configure_with CONFIG_IOF_CONTACT_LIMIT_NEVER=y CONFIG_IOF_CONTACT_LIMIT_S \
  CONFIG_IOF_CONTACT_SAVE_S || {
  cut -c1-300 "$work/build.log" >&2
  echo "scripts/check-esp-idf.sh: did not build with CONFIG_IOF_CONTACT_LIMIT_NEVER" >&2
  exit 1
}
echo "PASS the build that never reverts for lost contact"
for setting in IOF_RETAINED_SIZE IOF_STORE_RECORD_MAX IOF_RECEIVE_BUFFER_SIZE \
  IOF_SET_SLOT_SIZE IOF_SET_PIECE_SIZE IOF_TRANSPORT_TASK_STACK IOF_TRANSPORT_TICK_S \
  IOF_REPORT_SIZE IOF_CONTACT_LIMIT_S IOF_CONTACT_SAVE_S; do
  must_fail "Set CONFIG_$setting to a whole number above 0" "CONFIG_$setting"
done
must_fail "Set CONFIG_IOF_CONTACT_LIMIT_S to a whole number above 0" CONFIG_IOF_CONTACT_LIMIT_S=0
must_fail "Set CONFIG_IOF_FLAGS_DIR to the folder of the firmware's flag files" CONFIG_IOF_FLAGS_HEADER
must_fail "Set only one of CONFIG_IOF_FLAGS_DIR and CONFIG_IOF_FLAGS_HEADER" \
  'CONFIG_IOF_FLAGS_DIR="flags"'
must_fail "Set CONFIG_IOF_RETAINED_SIZE to a multiple of 4" CONFIG_IOF_RETAINED_SIZE=66
must_fail "IOF_CONTACT_SAVE_S must be shorter than IOF_CONTACT_LIMIT_S" \
  CONFIG_IOF_CONTACT_SAVE_S=3600
# A condition to confirm on (IOF-292) reaches the core, which asks for a save interval.
for setting in IOF_CONFIRM_AFTER_S IOF_CONFIRM_AFTER_BOOTS; do
  must_fail "Define IOF_CONFIRM_SAVE_S" "CONFIG_$setting=60"
done
configure_with CONFIG_IOF_CONFIRM_AFTER_S=60 CONFIG_IOF_CONFIRM_AFTER_BOOTS=3 \
  CONFIG_IOF_CONFIRM_SAVE_S=10 || {
  cut -c1-300 "$work/build.log" >&2
  echo "scripts/check-esp-idf.sh: did not build with a condition to confirm on" >&2
  exit 1
}
echo "PASS the build with a condition to confirm on"
must_fail "undefined reference to \`iof_app_restart_pending'" \
  'CONFIG_IOF_FLAGS_HEADER="restart_flags.h"'

# The BLE transport's settings. A build that compiles nothing of NimBLE stops as early.
ble=(CONFIG_BT_ENABLED=y CONFIG_BT_NIMBLE_ENABLED=y CONFIG_IOF_BLE=y
  CONFIG_IOF_BLE_TASK_STACK=8192 CONFIG_IOF_BLE_REPORT_SIZE=256)
for setting in IOF_BLE_TASK_STACK IOF_BLE_REPORT_SIZE; do
  must_fail "Set CONFIG_$setting to a whole number above 0" "${ble[@]}" "CONFIG_$setting"
done
must_fail "Bluedroid is not supported" "${ble[@]}" CONFIG_BT_NIMBLE_ENABLED=n \
  CONFIG_BT_BLUEDROID_ENABLED=y

# build_ble <sample folder> <name> [idf.py settings...]: builds the BLE sample with a
# stand-in for the operator's public key, which nothing here checks a signature with.
printf '\004%064d' 0 >"$work/operator-key.bin"
build_ble() {
  local sample=$1 dir="$work/$2"
  shift 2
  idf.py -C "$sample" -B "$dir" -D "SDKCONFIG=$dir.sdkconfig" -D IDF_TARGET=esp32 \
    -D "IOF_OPERATOR_KEY=$work/operator-key.bin" "$@" build >"$work/build.log" 2>&1 || {
    cut -c1-300 "$work/build.log" >&2
    echo "scripts/check-esp-idf.sh: the BLE sample did not build in $dir" >&2
    exit 1
  }
}
build_ble "$PWD/samples/esp-idf/ble" ble
printf 'CONFIG_IOF_BLE_REQUIRE_ENCRYPTION=y\n' >"$work/encrypted.defaults"
build_ble "$PWD/samples/esp-idf/ble" ble_encrypted \
  -D "SDKCONFIG_DEFAULTS=$PWD/samples/esp-idf/ble/sdkconfig.defaults;$work/encrypted.defaults"
# Only the compile command shows that the setting reaches the transport: both build without.
encryption_required() {
  python3 -I -c 'import json, sys
[command] = [e["command"] for e in json.load(open(sys.argv[1]))
             if e["file"].endswith("/esp_idf_ble.c")]
print("yes" if "-DIOF_BLE_REQUIRE_ENCRYPTION" in command.split() else "no")' \
    "$work/$1/compile_commands.json"
}
for build_required in ble:no ble_encrypted:yes; do
  [ "$(encryption_required "${build_required%:*}")" = "${build_required#*:}" ] || {
    echo "scripts/check-esp-idf.sh: in ${build_required%:*}, encryption required is not ${build_required#*:}" >&2
    exit 1
  }
done
echo "PASS the BLE sample builds, with and without encryption required"

# The read marks and the crash must be where a reset keeps them, which each chip's memory
# decides.
for chip_section in esp32c2:.noinit esp32c3:.rtc_noinit; do
  chip="${chip_section%:*}" section="${chip_section#*:}" dir="$work/${chip_section%:*}"
  idf.py -C "$apps/test_app" -B "$dir" -D "SDKCONFIG=$dir.sdkconfig" \
    -D "SDKCONFIG_DEFAULTS=$apps/test_app/sdkconfig.defaults" -D "IDF_TARGET=$chip" build \
    >"$work/build.log" 2>&1 || {
    cut -c1-300 "$work/build.log" >&2
    echo "scripts/check-esp-idf.sh: test_app did not build for $chip" >&2
    exit 1
  }
  symbols="$(riscv32-esp-elf-objdump -t "$dir/iof_esp_idf_test.elf")"
  for symbol in iof_retained crash_pending; do
    grep -Eq "[[:space:]]${section//./\\.}[[:space:]].*[[:space:]]$symbol(\.[0-9]+)?$" <<<"$symbols" || {
      grep -w "$symbol" <<<"$symbols" >&2 || true
      echo "scripts/check-esp-idf.sh: on $chip, $symbol is not in $section" >&2
      exit 1
    }
  done
  echo "PASS the build for $chip"
done

# test_app as a firmware that took noahdgrant/iof from the registry: a copy outside the
# repository, with the unpacked package as its dependency. The component manager names a
# registry component's folder noahdgrant__iof, and a folder's name is the component's.
scripts/pack-esp-idf-component.sh "$work/dist" >"$work/build.log" 2>&1 || {
  cat "$work/build.log" >&2
  echo "scripts/check-esp-idf.sh: the component did not pack" >&2
  exit 1
}
package="$work/noahdgrant__iof"
mkdir "$package"
tar -xzf "$work"/dist/iof_*.tgz -C "$package"
mkdir "$work/package_app"
cp -r "$apps/test_app/main" "$apps/test_app/CMakeLists.txt" "$apps/test_app/sdkconfig.defaults" \
  "$work/package_app"
sed -i '/EXTRA_COMPONENT_DIRS/d' "$work/package_app/CMakeLists.txt"
# REQUIRES takes the short name; reading a property of the component needs the full one.
sed -i 's/idf_component_get_property(iof_lib iof /idf_component_get_property(iof_lib noahdgrant__iof /' \
  "$work/package_app/main/CMakeLists.txt"
printf 'dependencies:\n  noahdgrant/iof:\n    version: "*"\n    override_path: "%s"\n' "$package" \
  >"$work/package_app/main/idf_component.yml"
idf.py -C "$work/package_app" -B "$work/package_build" -D "SDKCONFIG=$work/package.sdkconfig" \
  -D IDF_TARGET=esp32 build >"$work/build.log" 2>&1 || {
  cut -c1-300 "$work/build.log" >&2
  echo "scripts/check-esp-idf.sh: test_app did not build against the packed component" >&2
  exit 1
}
if grep -qF "$PWD/agent/" "$work/package_build/compile_commands.json"; then
  echo "scripts/check-esp-idf.sh: the build against the packed component used the checkout" >&2
  exit 1
fi
echo "PASS the build against the packed component"
# The BLE sample as a firmware that took the component from the registry, as above, which
# compiles the transport and links it.
cp -r samples/esp-idf/ble "$work/package_ble"
sed -i '/EXTRA_COMPONENT_DIRS/d' "$work/package_ble/CMakeLists.txt"
cp "$work/package_app/main/idf_component.yml" "$work/package_ble/main"
build_ble "$work/package_ble" package_ble_build
if grep -qF "$PWD/agent/" "$work/package_ble_build/compile_commands.json"; then
  echo "scripts/check-esp-idf.sh: the BLE build against the packed component used the checkout" >&2
  exit 1
fi
echo "PASS the BLE sample against the packed component"

build test_app
boot "CUT THE POWER" test_app
boot "TEST PASSED" "test_app after the power cut"

for test in platform read_before_init firmware_interface state report flag_set store \
  flag_set_vector; do
  build core_test_app -D "IOF_CORE_TEST=$test"
  # With 4 MB of external RAM, for the tests' large buffers.
  boot "TEST PASSED" "the core's ${test}_test" -m 4M
done
echo "ESP-IDF: the agent's tests passed on QEMU"
