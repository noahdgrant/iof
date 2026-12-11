#!/usr/bin/env bash
# Measures what the agent costs on a platform and prints rows for the table the release
# notes carry (IOF-288, IOF-289, IOF-290), which scripts/footprint-table.py makes of every
# platform's rows. A row is tab-separated:
#
#   build   <platform>  <what was built, and with what>
#   size    <platform>  <slot bytes>  <flash bytes>  <RAM bytes>
#   verify  <platform>  <microseconds>  <board or emulator>
#   writes  <platform>  <writes a day with no change>  <with a change>  <schedule>
#
# For size, it builds an application without the agent, then with it at two example slot
# sizes, and prints each difference. For verify, it runs one signature check on an emulator
# or on this computer. For writes, it runs the agent core for a day on this computer. The
# applications are in tests/footprint.
#
# Usage: scripts/footprint.sh <platform>
#        scripts/footprint.sh zephyr [<board> [<configuration file>]]
# <platform> is one of, with what it needs besides cmake and ninja:
#   zephyr     a Zephyr 4.3 workspace, ZEPHYR_BASE's or else the one
#              scripts/zephyr-workspace.sh makes, with its SDK; QEMU for Arm
#   nuttx      arm-none-eabi-gcc, gcc, g++, zlib's headers, make, patch, git, python3
#              with pip, and the network
#   freertos, threadx, baremetal
#              an Arm compiler (IOF_ARM_PREFIX, default the Zephyr SDK's, or else
#              arm-none-eabi-), QEMU for Arm
#   esp-idf    IDF_PATH, an ESP-IDF with its tools installed
#   linux      gcc and OpenSSL 3's development files
#   writes     the same as linux; its rows are for every platform
# IOF_QEMU_ARM names qemu-system-arm; the default is the Zephyr SDK's, or the one on PATH.
# The Zephyr SDK is ZEPHYR_SDK_INSTALL_DIR's, or else the one use_zephyr_sdk in
# scripts/checks/lib.sh finds.
# <board> is the emulated mps2/an385 unless given, and needs an overlay in
# tests/footprint/boards that gives the agent its partition. Another board gets no verify
# row. A configuration file, such as tests/signing-time/p256m.conf, is added to every
# build. Exits 0, 1 when a build or a measurement fails, or 2 for a wrong use.
set -euo pipefail
# shellcheck source=scripts/checks/lib.sh
. "$(dirname "$0")/checks/lib.sh"
# shellcheck source=scripts/retry.sh
. "$(dirname "$0")/retry.sh"
usage="usage: scripts/footprint.sh zephyr [<board> [<configuration file>]]
       scripts/footprint.sh nuttx|freertos|threadx|baremetal|esp-idf|linux|writes"
fail_usage() { echo "${1:+footprint: $1
}$usage" >&2; exit 2; }
[ $# -ge 1 ] || fail_usage
platform=$1
shift
case $platform in
zephyr)
  [ $# -le 2 ] || fail_usage
  use_zephyr_workspace || true
  [ -n "${ZEPHYR_BASE:-}" ] || fail_usage "$(zephyr_workspace_hint)"
  board=${1:-mps2/an385}
  extra_conf=""
  if [ $# -eq 2 ]; then
    [ -f "$2" ] || fail_usage "no configuration file $2"
    extra_conf="$(realpath "$2")"
  fi
  ;;
nuttx | freertos | threadx | baremetal | linux | writes) [ $# -eq 0 ] || fail_usage ;;
esp-idf)
  [ $# -eq 0 ] || fail_usage
  [ -f "${IDF_PATH:-}/export.sh" ] || fail_usage "IDF_PATH does not name an ESP-IDF"
  ;;
*) fail_usage "no platform $platform" ;;
esac
case $platform in
zephyr | freertos | threadx | baremetal)
  # For its SDK_VERSION, which names the SDK to take.
  use_zephyr_workspace || true
  use_zephyr_sdk
  if [ -z "${IOF_ARM_PREFIX:-}" ]; then
    IOF_ARM_PREFIX="${ZEPHYR_SDK_INSTALL_DIR:-}/arm-zephyr-eabi/bin/arm-zephyr-eabi-"
    [ -x "${IOF_ARM_PREFIX}gcc" ] || IOF_ARM_PREFIX=arm-none-eabi-
  fi
  ;;
esac
cd "$(git rev-parse --show-toplevel)"
repo=$PWD
app=$repo/tests/footprint
# Examples to show how the figures move, not defaults (IOF-51, IOF-52).
slots=(1024 4096)
# Emulated time counts instructions, 2^4 ns each, and not a chip's cycles.
icount=(-icount shift=4)
emulated="at 16 ns an instruction"
timeout_s="${IOF_FOOTPRINT_TIMEOUT_S:-300}"
out="$(mktemp -d)"
qemu_pid=""
cleanup() {
  [ -z "$qemu_pid" ] || kill "$qemu_pid" 2>/dev/null || true
  rm -rf "$out"
}
trap cleanup EXIT

fail() { echo "footprint: $1" >&2; exit 1; }
row() { local IFS=$'\t'; printf '%s\n' "$*"; }

# logged <name> <command>...: runs the command, logging to $out/<name>.log, and fails with
# the log when it does.
logged() {
  local name=$1
  shift
  "$@" >>"$out/$name.log" 2>&1 || { tail -100 "$out/$name.log" >&2; fail "the $name build failed"; }
}

# measured <name> <flash> <ram>: sets flash and ram, which must be numbers.
measured() {
  flash=$2 ram=$3
  [[ "$flash" =~ ^[0-9]+$ && "$ram" =~ ^[0-9]+$ ]] || fail "the $1 build reported no flash and RAM use"
}

# elf_size <name> <size program> <elf>: flash is text and data, RAM data and bss.
elf_size() {
  local figures
  figures="$("$2" "$3" | awk 'NR == 2 { print $1 + $2, $2 + $3 }')"
  # shellcheck disable=SC2086 # the two figures
  measured "$1" $figures
}

# sizes <build function>: the size rows. The function builds the application, with no
# argument without the agent and with a slot size with it, and sets flash and ram.
sizes() {
  local slot flash_without ram_without
  "$1"
  flash_without=$flash ram_without=$ram
  for slot in "${slots[@]}"; do
    "$1" "$slot"
    row size "$platform" "$slot" $((flash - flash_without)) $((ram - ram_without))
  done
}

# verify_line: the signature check's line in the run's output, once it has ended: the
# program may still be writing the last line, and half a time reads as a smaller one.
verify_line() {
  local line
  while IFS= read -r line; do
    line=${line%$'\r'}
    case $line in "footprint verify"*) printf '%s\n' "$line" && return ;; esac
  done <"$out/run.log"
  return 1
}

# verify_row <board or emulator> <command>...: runs the command, which never ends or ends
# by itself, until it prints the time of a signature check.
verify_row() {
  local where=$1 waited us
  shift
  : >"$out/run.log"
  "$@" </dev/null >"$out/run.log" 2>&1 &
  qemu_pid=$!
  for ((waited = 0; waited < timeout_s * 5; waited++)); do
    ! verify_line >/dev/null || break
    kill -0 "$qemu_pid" 2>/dev/null || break
    sleep 0.2
  done
  kill "$qemu_pid" 2>/dev/null || true
  wait "$qemu_pid" 2>/dev/null || true
  qemu_pid=""
  us="$(verify_line | sed -n 's/^footprint verify_us=\([0-9][0-9]*\)$/\1/p')" || us=""
  [ -n "$us" ] || { cat "$out/run.log" >&2; fail "no signature check was timed on $where"; }
  row verify "$platform" "$us" "$where"
}

qemu_arm() {
  local sdk="${ZEPHYR_SDK_INSTALL_DIR:-}/sysroots/x86_64-pokysdk-linux/usr/bin/qemu-system-arm"
  if [ -n "${IOF_QEMU_ARM:-}" ]; then
    echo "$IOF_QEMU_ARM"
  elif [ -x "$sdk" ]; then
    echo "$sdk"
  else
    command -v qemu-system-arm || fail "qemu-system-arm is not installed"
  fi
}

build_zephyr() {
  local name="slot_${1:-none}" args=() conf="$extra_conf"
  if [ $# -gt 0 ]; then
    conf="iof.conf${extra_conf:+;$extra_conf}"
    # The receive buffer is the slot size, as the larger of the two would go unused.
    args=(-DCONFIG_IOF_SET_SLOT_SIZE="$1" -DCONFIG_IOF_RECEIVE_BUFFER_SIZE="$1")
  fi
  [ -z "$conf" ] || args+=(-DEXTRA_CONF_FILE="$conf")
  logged "$name" cmake -GNinja -S "$app" -B "$out/$name" -DBOARD="$board" "${args[@]}"
  logged "$name" cmake --build "$out/$name"
  measured "$name" "$(sed -n 's/^ *FLASH: *\([0-9]*\) B .*/\1/p' "$out/$name.log")" \
    "$(sed -n 's/^ *RAM: *\([0-9]*\) B .*/\1/p' "$out/$name.log")"
}

zephyr() {
  local config target zephyr cc what qemu
  sizes build_zephyr
  # The target: the board's CPU, and whether it is emulated.
  config="$out/slot_none/zephyr/.config"
  target="$(sed -n 's/^CONFIG_CPU_CORTEX_\(M[0-9][0-9A-Z]*\)=y$/Cortex-\1/p' "$config" | head -n 1)"
  ! grep -qx 'CONFIG_QEMU_TARGET=y' "$config" || target+=", emulated"
  zephyr="$(sed -n 's/^-- Zephyr version: \([^ ]*\) .*/\1/p' "$out/slot_none.log" | head -n 1)"
  cc="$(sed -n 's/^CMAKE_C_COMPILER:[A-Z]*=//p' "$out/slot_none/CMakeCache.txt")"
  what="$board ($target), Zephyr $zephyr, $("$cc" --version | head -n 1), tests/footprint/iof.conf"
  [ -z "$extra_conf" ] || what+=" and $(realpath --relative-to="$repo" "$extra_conf")"
  row build "$platform" "$what"
  [ "$board" = mps2/an385 ] || return 0
  # The check runs on the main thread, whose default stack is too small for it.
  logged time cmake -GNinja -S "$app" -B "$out/time" -DBOARD="$board" \
    -DEXTRA_CONF_FILE="iof.conf${extra_conf:+;$extra_conf}" -DIOF_TIME=ON \
    -DCONFIG_IOF_SET_SLOT_SIZE=1024 -DCONFIG_IOF_RECEIVE_BUFFER_SIZE=1024 \
    -DCONFIG_MAIN_STACK_SIZE=8192
  logged time cmake --build "$out/time"
  qemu="$(qemu_arm)"
  verify_row "QEMU mps2/an385, an emulated Cortex-M3, $emulated; mbedTLS through PSA" \
    "$qemu" -M mps2-an385 -nographic "${icount[@]}" -kernel "$out/time/zephyr/zephyr.elf"
}

chip_cmake() {
  local name=$1
  shift
  logged "$name" cmake -GNinja -S "$app/chip" -B "$out/$name" \
    -DCMAKE_TOOLCHAIN_FILE="$repo/agent/ports/freertos/examples/stm32l476/toolchain.cmake" \
    -DIOF_ARM_PREFIX="$IOF_ARM_PREFIX" "$@"
  logged "$name" cmake --build "$out/$name"
}

build_chip() {
  local name="slot_${1:-none}" args=(-DIOF_AGENT=OFF)
  [ $# -eq 0 ] || args=(-DIOF_AGENT=ON -DIOF_SLOT="$1")
  chip_cmake "$name" -DIOF_OS="$platform" "${args[@]}"
  elf_size "$name" "${IOF_ARM_PREFIX}size" "$out/$name/app.elf"
}

chip() {
  local qemu
  sizes build_chip
  row build "$platform" "STM32L476 (Cortex-M4F), $("${IOF_ARM_PREFIX}gcc" --version |
    head -n 1), -Os, the example chip struct and its store, p256-m"
  chip_cmake time -DIOF_TIME=ON
  qemu="$(qemu_arm)"
  verify_row "QEMU mps2-an386, an emulated Cortex-M4, $emulated; p256-m, run with no kernel, as no kernel changes the check" \
    "$qemu" -M mps2-an386 -nographic -semihosting "${icount[@]}" -kernel "$out/time/app.elf"
}

build_linux() {
  local name="slot_${1:-none}" args=(-DIOF_AGENT=OFF)
  [ $# -eq 0 ] || args=(-DIOF_AGENT=ON -DIOF_SLOT="$1")
  logged "$name" cmake -GNinja -S "$app/linux" -B "$out/$name" "${args[@]}"
  logged "$name" cmake --build "$out/$name"
  elf_size "$name" size "$out/$name/app"
}

linux() {
  sizes build_linux
  row build "$platform" "$(uname -m), $(cc --version | head -n 1), -Os, without OpenSSL's libcrypto, which the program links"
  logged time cmake -GNinja -S "$app/linux" -B "$out/time" -DIOF_AGENT=ON -DIOF_SLOT=1024 -DIOF_TIME=ON
  logged time cmake --build "$out/time"
  mkdir "$out/state"
  verify_row "the computer that measured ($(uname -m)), not a board; OpenSSL" \
    env -C "$out/state" "$out/time/app"
}

build_nuttx() {
  local name="slot_${1:-none}" settings=(CONFIG_CRYPTO_MBEDTLS=n)
  [ $# -eq 0 ] || settings=(CONFIG_IOF_FOOTPRINT_AGENT=y CONFIG_IOF_FOOTPRINT_SLOT="$1")
  nuttx_disco_config "$out/ws" 'CONFIG_INIT_ENTRYPOINT="iof_footprint_main"' \
    CONFIG_INIT_STACKSIZE=16384 CONFIG_IOF_FOOTPRINT=y "${settings[@]}"
  rm -rf "$out/ws/build"
  logged "$name" nuttx_disco_build "$out/ws"
  elf_size "$name" arm-none-eabi-size "$out/ws/build/nuttx"
}

nuttx() {
  local sim
  # shellcheck source=scripts/nuttx-lib.sh
  . "$repo/scripts/nuttx-lib.sh"
  nuttx_fetch "$out/ws" "$app/nuttx"
  sizes build_nuttx
  # shellcheck disable=SC2154 # nuttx-lib.sh sets it
  row build "$platform" "STM32L476 Discovery kit, NuttX ${nuttx_tag#nuttx-}, $(arm-none-eabi-gcc --version | head -n 1), mbedTLS"
  # The simulator's own nsh configuration, as scripts/test-nuttx.sh takes it.
  sim="$out/ws/nuttx/boards/sim/sim/sim/configs/iof"
  mkdir "$sim"
  {
    grep -v '^CONFIG_ETC_ROMFS\|^CONFIG_SYSTEM_NXINIT\|^CONFIG_INIT_ENTRYPOINT' \
      "$out/ws/nuttx/boards/sim/sim/sim/configs/nsh/defconfig"
    printf '%s\n' 'CONFIG_INIT_ENTRYPOINT="iof_footprint_main"' CONFIG_IOF_FOOTPRINT=y \
      CONFIG_IOF_FOOTPRINT_AGENT=y CONFIG_IOF_FOOTPRINT_TIME=y CONFIG_IOF_FOOTPRINT_SLOT=1024 \
      CONFIG_CRYPTO_MBEDTLS=y CONFIG_FS_TMPFS=y
  } >"$sim/defconfig"
  logged sim retry cmake -S "$out/ws/nuttx" -B "$out/sim" -GNinja -DBOARD_CONFIG=sim:iof \
    -DNUTTX_APPS_DIR="$out/ws/apps"
  logged sim ninja -C "$out/sim"
  verify_row "NuttX's simulator on the computer that measured ($(uname -m)), not a board; mbedTLS" \
    "$out/sim/nuttx"
}

build_esp() {
  local name="slot_${1:-none}" agent="" slot=${1:-1024} time=${2:-}
  [ $# -eq 0 ] || agent=1
  [ -z "$time" ] || name=time
  printf 'CONFIG_IOF_SET_SLOT_SIZE=%s\nCONFIG_IOF_RECEIVE_BUFFER_SIZE=%s\n' "$slot" "$slot" \
    >"$out/$name.defaults"
  # idf.py writes its lock file into the project, so each build has a copy.
  logged "$name" env IOF_FOOTPRINT_AGENT="$agent" IOF_FOOTPRINT_TIME="$time" \
    idf.py -C "$out/tree/tests/footprint/esp-idf" -B "$out/$name" -D "SDKCONFIG=$out/$name.sdkconfig" \
    -D "SDKCONFIG_DEFAULTS=$app/esp-idf/sdkconfig.defaults;$out/$name.defaults" \
    -D IDF_TARGET=esp32 build
  [ -z "$time" ] || return 0
  # Flash is what the image holds, RAM what internal memory holds, code there included.
  local figures
  figures="$(xtensa-esp32-elf-size -A "$out/$name/iof_footprint.elf" | awk '
    /^\.(flash\.(text|rodata|appdesc)|iram0\.(vectors|text|data)|dram0\.data|rtc\.(text|data)|rtc\.force_fast) / { flash += $2 }
    /^\.(iram0\.(vectors|text|data|bss)|dram0\.(data|bss)|noinit|rtc[._][a-z_.]*) / { ram += $2 }
    END { print flash, ram }')"
  # shellcheck disable=SC2086 # the two figures
  measured "$name" $figures
}

esp_idf() {
  # shellcheck disable=SC1091 # ESP-IDF's own script
  . "$IDF_PATH/export.sh" >/dev/null
  if ! command -v qemu-system-xtensa >/dev/null; then
    retry python3 "$IDF_PATH/tools/idf_tools.py" install qemu-xtensa >&2
    # shellcheck disable=SC1091
    . "$IDF_PATH/export.sh" >/dev/null
  fi
  # The project and what it takes from the repository, laid out as they are here.
  mkdir -p "$out/tree/tests" "$out/tree/agent"
  cp -r "$repo/tests/footprint" "$out/tree/tests/"
  cp -r "$repo"/agent/{core,ports,download.cmake,zcbor.cmake} "$out/tree/agent/"
  sizes build_esp
  row build "$platform" "ESP32, $(idf.py --version | head -n 1), ESP-IDF's default optimisation, mbedTLS"
  build_esp 1024 1
  (cd "$out/time" && esptool.py --chip esp32 merge_bin --fill-flash-size 4MB \
    -o "$out/flash.bin" "@flash_args" >/dev/null)
  verify_row "QEMU esp32, an emulated ESP32, $emulated; mbedTLS" \
    qemu-system-xtensa -nographic -machine esp32 "${icount[@]}" \
    -drive "file=$out/flash.bin,if=mtd,format=raw"
}

writes() {
  local light restart name figures
  logged writes cmake -GNinja -S "$app/writes" -B "$out/writes"
  logged writes cmake --build "$out/writes"
  light="$("$out/writes/writes" light)"
  restart="$("$out/writes/writes" restart)"
  local day="check-in each hour of a day, tick every 300 s, save every 600 s, contact limit 86400 s; sleeps with RAM kept; the change turns one flag on"
  local deep="check-in each hour of a day, each wake a restart as from deep sleep, save every 600 s, contact limit 86400 s; the change turns one flag on"
  for name in zephyr nuttx freertos threadx baremetal linux; do
    # shellcheck disable=SC2086 # the two figures
    row writes "$name" $light "$day"
  done
  # shellcheck disable=SC2086
  row writes esp-idf $restart "$deep"
}

case $platform in
zephyr) zephyr ;;
freertos | threadx | baremetal) chip ;;
esp-idf) esp_idf ;;
*) "$platform" ;;
esac
