#!/usr/bin/env bash
# The agent's crash and power-cut tests on a real board running NuttX (IOF-25, IOF-26,
# IOF-152, IOF-153, IOF-154; design posix v1.2): the STM32L476 Discovery kit, through the
# Raspberry Pi it is plugged into. docs/hardware-tests.md says how to set up the rig.
#
# This machine builds NuttX for the board with the agent, the POSIX platform layer, the
# firmware's board glue and the test program from agent/ports/nuttx/stm32l476vg-disco
# (the NuttX release scripts/test-nuttx.sh pins). The agent keeps its state in a littlefs
# on the flash's last 64 KB, its boot marker in tmpfs and its read marks in SRAM2. For each
# case the script erases all of the board's flash, flashes the firmware, waits until the
# agent has taken a flag set that puts new-filter on trial and read it as on, and ends the
# run through the console, one way:
#
# - die: the agent's task is deleted with no shutdown and a new one starts;
# - panic: an assertion, which resets the board (CONFIG_BOARD_RESET_ON_ASSERT);
# - watchdog: the firmware stops feeding the independent watchdog;
# - clean: the agent shuts down and the firmware restarts the board;
# - power: the Pi cuts the board's power, turns it on again and asks for the start line
#   until the board answers.
#
# A case passes when the next start names the cause it expects and after die, panic and
# watchdog new-filter reverted (IOF-25, IOF-153) and after clean and power it is still on
# (IOF-26, IOF-154). It prints PASS or FAIL for each case, shows the board's console for a
# failed one, and leaves the board powered and nothing running on the Pi.
#
# Needs git, cmake, ninja, make, python3 with pip, the network (for NuttX, its apps,
# mbedTLS, littlefs and zcbor) and arm-none-eabi-gcc on this machine, and ssh to the Pi
# without a password, with OpenOCD and uhubctl and sudo without a password there.
# Usage: scripts/test-board-nuttx.sh <pi>, <pi> an ssh destination such as pi@raspberrypi.
# Exits 0 when every case passes.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
repo="$PWD"
[ $# -eq 1 ] || { echo "usage: scripts/test-board-nuttx.sh <pi>" >&2; exit 2; }
pi=$1
# shellcheck source=scripts/board-lib.sh
. scripts/board-lib.sh
# shellcheck source=scripts/end-to-end-lib.sh
. scripts/end-to-end-lib.sh
# The NuttX release and the kconfiglib are the simulator test's, so they change together.
nuttx_tag="$(sed -n 's/^nuttx_tag=//p' scripts/test-nuttx.sh)"
kconfiglib="$(sed -n 's/^kconfiglib=//p' scripts/test-nuttx.sh)"
endings=(die panic watchdog clean power)
# How long the application may take to be ready, a reset to end in the next start, and
# the console to come back after the power is turned on, in seconds.
step_limit=60
# OpenOCD connects under reset to erase, as the Zephyr crash test does.
under_reset="-c 'reset_config srst_only srst_nogate connect_assert_srst'"
# The Pi 4 switches the power of all its USB ports together, which cuts the board and its
# ST-Link. A port that holds a device with a bound driver is turned on again at once
# unless it is first disabled.
ports="/sys/bus/usb/devices/1-1:1.0/1-1-port{1..4}"
power_off="for p in $ports; do echo 1 | sudo tee \$p/disable >/dev/null; done; sudo uhubctl -l 1-1 -a off >/dev/null; sudo uhubctl -l 2 -a off >/dev/null"
power_on="for p in $ports; do echo 0 | sudo tee \$p/disable >/dev/null; done; sudo uhubctl -l 2 -a on >/dev/null; sudo uhubctl -l 1-1 -a on >/dev/null"

out="$(mktemp -d)"
remote=""
reader=""
powered=true
stop_reader() {
  if [ -n "$reader" ]; then
    # shellcheck disable=SC2016
    ssh "$pi" 'pkill -f "^cat /dev/ttyACM0"' || true
    kill "$reader" 2>/dev/null || true
    wait "$reader" 2>/dev/null || true
    reader=""
  fi
}
cleanup() {
  stop_reader
  $powered || ssh "$pi" "$power_on" || true
  [ -z "$remote" ] || ssh "$pi" "rm -rf '$remote'" || true
  rm -rf "$out"
}
trap cleanup EXIT
fail() { echo "test-board-nuttx: $1" >&2; exit 1; }

for tool in git cmake ninja python3 arm-none-eabi-gcc; do
  command -v "$tool" >/dev/null || fail "$tool is missing"
done

# Builds the firmware: NuttX and its apps, the agent's directory as an external
# application, the CMake glue the board lacks in 13.1.1, and a configuration that is the
# board's nsh one without its QSPI flash and ROM file system and with the agent's test.
build_firmware() {
  local work="$out/nuttx-work" board
  mkdir "$work"
  git clone --quiet --depth 1 --branch "$nuttx_tag" -c advice.detachedHead=false \
    https://github.com/apache/nuttx.git "$work/nuttx"
  git clone --quiet --depth 1 --branch "$nuttx_tag" -c advice.detachedHead=false \
    https://github.com/apache/nuttx-apps.git "$work/apps"
  # kconfiglib is pure Python, so any pip installs it for the python3 CMake runs.
  if python3 -m pip --version >/dev/null 2>&1; then pip=(python3 -m pip); else pip=(pip3); fi
  "${pip[@]}" install --quiet --target "$work/py" "kconfiglib==$kconfiglib"
  export PYTHONPATH="$work/py" PATH="$work/py/bin:$PATH"
  mkdir "$work/apps/external"
  printf 'nuttx_add_subdirectory()\nnuttx_generate_kconfig(MENUDESC "External")\n' \
    >"$work/apps/external/CMakeLists.txt"
  ln -s "$repo/agent/ports/nuttx" "$work/apps/external/iof"
  board="$work/nuttx/boards/arm/stm32l4/stm32l476vg-disco"
  echo 'add_subdirectory(src)' >"$board/CMakeLists.txt"
  cat >"$board/src/CMakeLists.txt" <<'CMAKE'
set(SRCS stm32_boot.c stm32_bringup.c stm32_spi.c)
if(CONFIG_ARCH_LEDS)
  list(APPEND SRCS stm32_autoleds.c)
else()
  list(APPEND SRCS stm32_userleds.c)
endif()
if(CONFIG_BOARDCTL_IOCTL)
  list(APPEND SRCS stm32_ioctl.c)
endif()
target_sources(board PRIVATE ${SRCS})
set_property(GLOBAL PROPERTY LD_SCRIPT "${NUTTX_BOARD_DIR}/scripts/stm32l476vg-disco.ld")
CMAKE
  mkdir "$board/configs/iof"
  {
    grep -v '^CONFIG_ETC_ROMFS\|^CONFIG_FS_ROMFS\|^CONFIG_MTD_N25QXXX\|^CONFIG_STM32_QSPI\|^CONFIG_N25QXXX\|^CONFIG_EXAMPLES\|^CONFIG_ARCH_BUTTONS\|^CONFIG_ARCH_IRQBUTTONS\|^CONFIG_INIT_ENTRYPOINT\|^CONFIG_BOARDCTL_UNIQUEID\|^CONFIG_DEV_LOOP' \
      "$board/configs/nsh/defconfig"
    printf '%s\n' 'CONFIG_INIT_ENTRYPOINT="iof_board_test_main"' CONFIG_IOF_BOARD_TEST=y \
      CONFIG_CRYPTO_MBEDTLS=y CONFIG_MTD_PROGMEM=y CONFIG_FS_LITTLEFS=y CONFIG_FS_LITTLEFS_PROGRAM_SIZE_FACTOR=1 CONFIG_WATCHDOG=y \
      CONFIG_STM32_IWDG=y CONFIG_BOARDCTL_RESET=y CONFIG_BOARD_CRASHDUMP_CUSTOM=y \
      CONFIG_BOARD_RESET_ON_ASSERT=2
  } >"$board/configs/iof/defconfig"
  cmake -S "$work/nuttx" -B "$work/build" -GNinja -DBOARD_CONFIG=stm32l476vg-disco:iof \
    -DNUTTX_APPS_DIR="$work/apps" >"$work/configure.log" 2>&1 ||
    { cat "$work/configure.log" >&2; fail "NuttX did not configure"; }
  ninja -C "$work/build" >"$work/build.log" 2>&1 ||
    { tail -50 "$work/build.log" >&2; fail "NuttX did not build"; }
  cp "$work/build/nuttx" "$out/nuttx.elf"
}
build_firmware
remote="$(ssh "$pi" mktemp -d)" || fail "cannot reach the Pi at $pi"
scp -q "$out/nuttx.elf" "$pi:$remote/" || fail "cannot copy the firmware to $pi"

# start_reader <log>: reads the board's console into the log, adding to it. It keeps only
# printable characters and line ends: a restart can put a stray byte on the console.
start_reader() {
  ssh "$pi" "stty -F $console 115200 raw -echo && exec stdbuf -oL cat $console" 2>&1 |
    LC_ALL=C stdbuf -oL tr -cd '[:print:]\t\n' >>"$1" &
  reader=$!
}

# send <command>: writes a line to the board's console.
send() { ssh "$pi" "printf '%s\n' '$1' >$console"; }

# logged_like_after <file> <line> <pattern>: whether a line of the file after that one
# matches the extended regular expression.
logged_like_after() { tail -n "+$(($2 + 1))" "$1" | grep -qE "$3"; }

# started_after <file> <line>: whether a line of the file after that one is a start line;
# when none is, asks for one. The board drops what reaches it just after the power comes
# back, so the script asks until it answers.
started_after() { logged_like_after "$1" "$2" '^nuttx: start ' || { send start; return 1; }; }

# console_is <present|absent>: whether the board's console is on the Pi, ready to open.
console_is() {
  if [ "$1" = present ]; then
    ssh "$pi" "stty -F $console 115200 raw -echo" 2>/dev/null
  else
    ssh "$pi" "! test -e $console"
  fi
}

# run_case <ending>: one case on the board. Returns 1 when it fails.
run_case() {
  local ending=$1 dir="$out/$1" log="$out/$1/device.log"
  local mark line cause flag
  mkdir "$dir"
  : >"$log"
  # Erasing all of the board's flash erases the agent's store, so the firmware starts fresh.
  ssh "$pi" "$openocd $under_reset -c 'init; reset halt; stm32l4x mass_erase 0; shutdown'" \
    >"$dir/erase.log" 2>&1 || { cat "$dir/erase.log" >&2; echo "FAIL $ending: the board was not erased"; return 1; }
  start_reader "$log"
  ssh "$pi" "$openocd -c 'program $remote/nuttx.elf verify reset exit'" \
    >"$dir/flash.log" 2>&1 || { cat "$dir/flash.log" >&2; echo "FAIL $ending: the board was not flashed"; return 1; }

  until_by "$((SECONDS + step_limit))" logged_like_after "$log" 0 '^nuttx: start .* new-filter=on$' || {
    echo "FAIL $ending: new-filter was not on trial and read as on within ${step_limit}s"
    cat "$log" >&2
    return 1
  }

  mark="$(wc -l <"$log")"
  send "$ending"
  if [ "$ending" = power ]; then
    until_by "$((SECONDS + step_limit))" logged_after "$log" "$mark" 'nuttx: waiting for the power cut' || {
      echo "FAIL $ending: the firmware did not wait for the power cut within ${step_limit}s"
      cat "$log" >&2
      return 1
    }
    # The console goes with the ST-Link, so it is read again once the power is back.
    stop_reader
    powered=false
    ssh "$pi" "$power_off"
    until_by "$((SECONDS + step_limit))" console_is absent || {
      echo "FAIL $ending: the board's console was still there ${step_limit}s after the power cut"
      return 1
    }
    ssh "$pi" "$power_on"
    powered=true
    until_by "$((SECONDS + step_limit))" console_is present || {
      echo "FAIL $ending: the board's console did not come back within ${step_limit}s"
      return 1
    }
    mark="$(wc -l <"$log")"
    start_reader "$log"
    until_by "$((SECONDS + step_limit))" started_after "$log" "$mark" || true
  fi

  until_by "$((SECONDS + step_limit))" logged_like_after "$log" "$mark" '^nuttx: start ' || {
    echo "FAIL $ending: the agent did not start again within ${step_limit}s"
    cat "$log" >&2
    return 1
  }
  case $ending in
    die) cause=none flag=off ;;
    panic) cause=panic flag=off ;;
    watchdog) cause=watchdog flag=off ;;
    clean) cause=restart flag=on ;;
    power) cause=power-on flag=on ;;
  esac
  line="$(tail -n "+$((mark + 1))" "$log" | grep -m 1 '^nuttx: start ')"
  if [ "$line" = "nuttx: start reset=$cause new-filter=$flag" ]; then
    echo "PASS $ending: $line"
  else
    echo "FAIL $ending: expected reset=$cause new-filter=$flag, got: $line"
    cat "$log" >&2
    return 1
  fi
}

failures=0
for ending in "${endings[@]}"; do
  run_case "$ending" || failures=$((failures + 1))
  stop_reader
done
[ "$failures" -eq 0 ]
