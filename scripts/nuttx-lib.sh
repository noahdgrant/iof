# shellcheck shell=bash
# How the NuttX builds get NuttX, and what they share of its configuration for the simulator
# and for the STM32L476 Discovery kit. Sourced by scripts/test-nuttx.sh,
# scripts/test-nuttx-serial.sh, scripts/test-board-nuttx.sh and scripts/build-nuttx-sample.sh.
# shellcheck source=scripts/retry.sh
. "$(dirname "${BASH_SOURCE[0]}")/retry.sh"

# The NuttX release they build, for NuttX and its apps both, and the kconfiglib its CMake
# build needs. Raising either is a change here.
nuttx_tag=nuttx-13.1.1
kconfiglib=14.1.0

# nuttx_fetch <work> <app directory>: NuttX in <work>/nuttx and its apps in <work>/apps,
# with that directory of this repository linked into the apps as an external application,
# and kconfiglib where the build finds it. What <work> already holds is kept.
nuttx_fetch() {
  local work=$1 app=$2 part repo pip
  mkdir -p "$work"
  for part in nuttx apps; do
    repo=nuttx
    [ "$part" = nuttx ] || repo=nuttx-apps
    [ -d "$work/$part" ] || retry git clone --quiet --depth 1 --branch "$nuttx_tag" \
      -c advice.detachedHead=false "https://github.com/apache/$repo.git" "$work/$part"
  done
  # kconfiglib is pure Python, so any pip installs it for the python3 CMake runs.
  if python3 -m pip --version >/dev/null 2>&1; then pip=(python3 -m pip); else pip=(pip3); fi
  [ -d "$work/py" ] || "${pip[@]}" install --quiet --target "$work/py" "kconfiglib==$kconfiglib"
  export PYTHONPATH="$work/py" PATH="$work/py/bin:$PATH"
  mkdir -p "$work/apps/external"
  printf 'nuttx_add_subdirectory()\nnuttx_generate_kconfig(MENUDESC "External")\n' \
    >"$work/apps/external/CMakeLists.txt"
  ln -sfn "$app" "$work/apps/external/iof"
}

# nuttx_sim_build <work> <setting>...: the configuration sim:iof, which is the simulator's
# own nsh one without its init script (which needs genromfs), with mbedTLS, tmpfs and the
# settings given, built; the program is <work>/build/nuttx. Prints why and fails when it
# does not build. NuttX's configure downloads mbedTLS, so it is tried again as
# nuttx_disco_build's is.
nuttx_sim_build() {
  local work=$1 config="$1/nuttx/boards/sim/sim/sim/configs/iof"
  shift
  mkdir -p "$config"
  {
    grep -v '^CONFIG_ETC_ROMFS\|^CONFIG_SYSTEM_NXINIT\|^CONFIG_INIT_ENTRYPOINT' \
      "$work/nuttx/boards/sim/sim/sim/configs/nsh/defconfig"
    printf '%s\n' CONFIG_CRYPTO_MBEDTLS=y CONFIG_FS_TMPFS=y "$@"
  } >"$config/defconfig"
  retry cmake -S "$work/nuttx" -B "$work/build" -GNinja -DBOARD_CONFIG=sim:iof \
    -DNUTTX_APPS_DIR="$work/apps" >"$work/configure.log" 2>&1 ||
    { cat "$work/configure.log" >&2; echo "NuttX did not configure" >&2; return 1; }
  ninja -C "$work/build" >"$work/build.log" 2>&1 ||
    { tail -50 "$work/build.log" >&2; echo "NuttX did not build" >&2; return 1; }
}

# nuttx_disco_config <work> <setting>...: the configuration stm32l476vg-disco:iof, which is
# the board's nsh one without its QSPI flash and ROM file system, with what the agent and
# the board glue (agent/ports/nuttx/stm32l476vg-disco) need, and the settings given. A
# setting replaces the board's own. It also adds the CMake glue the board lacks in 13.1.1.
nuttx_disco_config() {
  local board="$1/nuttx/boards/arm/stm32l4/stm32l476vg-disco" setting drop
  shift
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
  drop='^CONFIG_ETC_ROMFS\|^CONFIG_FS_ROMFS\|^CONFIG_MTD_N25QXXX\|^CONFIG_STM32_QSPI\|^CONFIG_N25QXXX\|^CONFIG_EXAMPLES\|^CONFIG_ARCH_BUTTONS\|^CONFIG_ARCH_IRQBUTTONS\|^CONFIG_INIT_ENTRYPOINT\|^CONFIG_BOARDCTL_UNIQUEID\|^CONFIG_DEV_LOOP'
  for setting in "$@"; do drop="$drop\\|^${setting%%=*}="; done
  mkdir -p "$board/configs/iof"
  {
    grep -v "$drop" "$board/configs/nsh/defconfig"
    printf '%s\n' CONFIG_CRYPTO_MBEDTLS=y CONFIG_MTD_PROGMEM=y CONFIG_FS_LITTLEFS=y \
      CONFIG_FS_LITTLEFS_PROGRAM_SIZE_FACTOR=1 CONFIG_WATCHDOG=y CONFIG_STM32_IWDG=y \
      CONFIG_BOARDCTL_RESET=y CONFIG_BOARD_CRASHDUMP_CUSTOM=y CONFIG_BOARD_RESET_ON_ASSERT=2 "$@"
  } >"$board/configs/iof/defconfig"
}

# nuttx_disco_build <work>: builds that configuration; the image is <work>/build/nuttx.
# Prints why and fails when it does not. NuttX's configure downloads mbedTLS and littlefs,
# so it is tried again when a download fails in a way that passes (scripts/retry.sh).
nuttx_disco_build() {
  retry cmake -S "$1/nuttx" -B "$1/build" -GNinja -DBOARD_CONFIG=stm32l476vg-disco:iof \
    -DNUTTX_APPS_DIR="$1/apps" >"$1/configure.log" 2>&1 ||
    { cat "$1/configure.log" >&2; echo "NuttX did not configure" >&2; return 1; }
  ninja -C "$1/build" >"$1/build.log" 2>&1 ||
    { tail -50 "$1/build.log" >&2; echo "NuttX did not build" >&2; return 1; }
}
