#!/usr/bin/env bash
# Builds the Zephyr package into its test applications on Zephyr's native_sim and runs
# the tests there, and the fatal error test on the emulated Cortex-M board mps2/an385 and
# on native_sim, then builds the end-to-end device for the board of the hardware tests on
# LwM2M 1.0 and 1.1, its crash test application in both forms, the FreeRTOS example for
# that chip, the bare metal, ThreadX and FreeRTOS samples for it, and the signature timing
# application for that board with Zephyr's default
# mbedTLS and with p256-m, the Zephyr gateway's radio on native_sim and the nRF52840 DK,
# and the sample application, which takes IoF from its west.yml, on native_sim, and checks
# that each setting IoF has no default for stops the build when it is missing or wrong.
# Needs a
# Zephyr 4.3 workspace, ZEPHYR_BASE's or else the one scripts/zephyr-workspace.sh makes when
# given no folder, with its Python packages, and the Zephyr SDK: ZEPHYR_SDK_INSTALL_DIR's, or
# else one installed where Zephyr looks for it (scripts/checks/lib.sh).
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
# shellcheck source=scripts/checks/lib.sh
. scripts/checks/lib.sh
use_zephyr_workspace || true
: "${ZEPHYR_BASE:?$(zephyr_workspace_hint)}"
# The builds below that are not Zephyr's take the SDK's compiler from ZEPHYR_SDK_INSTALL_DIR.
use_zephyr_sdk
app=agent/ports/zephyr/tests/platform
# Twister renames an outdir that exists, so it gets one inside the temporary folder.
out="$(mktemp -d)"
trap 'rm -rf "$out"' EXIT
python3 "$ZEPHYR_BASE/scripts/twister" --testsuite-root agent/ports/zephyr/tests \
  --platform native_sim --platform mps2/an385 --outdir "$out/twister" --inline-logs

failures=0

# The fatal error test (agent/ports/zephyr/tests/fatal_error) on native_sim, which has no
# watchdog, so this plays it. The device must stop in its fatal error handler: one that
# prints more, or ends, within the watchdog's period fails. It is then stopped and started
# again on the same flash, after a watchdog reset.
fatal="$out/fatal_error"
if ! { cmake -GNinja -S agent/ports/zephyr/tests/fatal_error -B "$fatal" -DBOARD=native_sim &&
  cmake --build "$fatal"; } >"$fatal.log" 2>&1; then
  cat "$fatal.log"
  exit 1
fi
watchdog_s=2
# Bounds that end the run when the device never reaches its handler: --stop_at, in the
# device's own time, ends it when it returns from main and idles; the read timeout ends
# it when it hangs. A device that waits in its handler with interrupts locked never
# advances its own time, so --stop_at does not end it there.
stop_s=10
line_s=30
mkfifo "$out/console"
"$fatal/zephyr/zephyr.exe" --flash="$out/flash.bin" --stop_at="$stop_s" >"$out/console" 2>&1 &
device=$!
stopped=false
why="the device ended before its fatal error handler"
read_on=false
while :; do
  rc=0
  IFS= read -r -t "$line_s" line || rc=$?
  if [ "$rc" -gt 128 ]; then
    why="the device printed nothing for $line_s s before its fatal error handler"
    break
  elif [ "$rc" -ne 0 ]; then
    break
  fi
  echo "$line"
  if [ "$line" = "fatal-error: in the fatal error handler" ]; then
    if ! $read_on; then
      why="flag-a must read on before the fatal error"
      break
    fi
    rc=0
    IFS= read -r -t "$watchdog_s" line || rc=$?
    if [ "$rc" -gt 128 ]; then
      stopped=true
    else
      [ "$rc" -eq 0 ] && echo "$line"
      why="the device did not stop in its fatal error handler"
    fi
    break
  fi
  [ "$line" = "fatal-error: flag-a=on" ] && read_on=true
done <"$out/console"
kill -9 "$device" 2>/dev/null || true
wait "$device" 2>/dev/null || true
if ! $stopped; then
  echo "FAIL fatal_error native_sim: $why"
  failures=$((failures + 1))
else
  after="$("$fatal/zephyr/zephyr.exe" --flash="$out/flash.bin" --stop_at=2 \
    -testargs watchdog 2>&1)" || true
  echo "$after"
  if grep -qx "fatal-error: flag-a=off flag-b=on" <<<"$after"; then
    echo "PASS fatal_error native_sim"
  else
    echo "FAIL fatal_error native_sim: after the watchdog reset, flag-a must read off and flag-b on"
    failures=$((failures + 1))
  fi
fi

# The end-to-end device (tests/end-to-end/device) for the board of the hardware tests
# (scripts/test-board.sh), on both LwM2M versions, so a change that breaks it fails here.
# shellcheck source=scripts/board-lib.sh
. scripts/board-lib.sh
for version in 1.0 1.1; do
  extra=()
  [ "$version" = 1.0 ] || extra=(-DEXTRA_CONF_FILE=overlay-1.1.conf)
  dir="$out/device-$board-$version"
  if { cmake -GNinja -S tests/end-to-end/device -B "$dir" -DBOARD="$board" "${extra[@]}" &&
    cmake --build "$dir"; } >"$dir.log" 2>&1; then
    echo "PASS build_device_${board}_lwm2m_$version"
  else
    cat "$dir.log"
    echo "FAIL build_device_${board}_lwm2m_$version"
    failures=$((failures + 1))
  fi
done

# The serial example's end-to-end device (tests/end-to-end/serial-device) for the same
# board, with its link on the ST-Link's serial port (docs/custom-protocol.md).
dir="$out/serial-device-$board"
if { cmake -GNinja -S tests/end-to-end/serial-device -B "$dir" -DBOARD="$board" &&
  cmake --build "$dir"; } >"$dir.log" 2>&1; then
  echo "PASS build_serial_device_$board"
else
  cat "$dir.log"
  echo "FAIL build_serial_device_$board"
  failures=$((failures + 1))
fi

# The MQTT end-to-end device (tests/end-to-end/mqtt-device) for the same board
# (scripts/test-board-mqtt.sh), on both MQTT versions.
for version in 3.1.1 5; do
  extra=()
  [ "$version" = 3.1.1 ] || extra=(-DEXTRA_CONF_FILE=overlay-5.conf)
  dir="$out/mqtt-device-$board-$version"
  if { cmake -GNinja -S tests/end-to-end/mqtt-device -B "$dir" -DBOARD="$board" "${extra[@]}" &&
    cmake --build "$dir"; } >"$dir.log" 2>&1; then
    echo "PASS build_mqtt_device_${board}_mqtt_$version"
  else
    cat "$dir.log"
    echo "FAIL build_mqtt_device_${board}_mqtt_$version"
    failures=$((failures + 1))
  fi
done

# The crash test application (tests/board-crash) for the same board, with read marks in
# retained memory and in flash (scripts/test-board-crashes.sh).
for form in retained flash; do
  extra=()
  [ "$form" = retained ] || extra=(-DEXTRA_CONF_FILE=overlay-flash.conf)
  dir="$out/board-crash-$form"
  if { cmake -GNinja -S tests/board-crash -B "$dir" -DBOARD="$board" "${extra[@]}" &&
    cmake --build "$dir"; } >"$dir.log" 2>&1; then
    echo "PASS build_board_crash_${board}_$form"
  else
    cat "$dir.log"
    echo "FAIL build_board_crash_${board}_$form"
    failures=$((failures + 1))
  fi
done

# The FreeRTOS, ThreadX and bare metal examples for the same chip
# (agent/ports/<layer>/examples/stm32l476),
# built with the Zephyr SDK's Arm compiler, and the board's flash left to the agent's
# store: each image must fit the first bank. The kernels, ST's HAL and its device files are
# downloaded.
sdk="${ZEPHYR_SDK_INSTALL_DIR:?found no Zephyr SDK: install one where Zephyr looks for it, or set ZEPHYR_SDK_INSTALL_DIR to it}"
for os in freertos threadx baremetal; do
  dir="$out/$os-stm32l476"
  if { cmake -GNinja -S "agent/ports/$os/examples/stm32l476" -B "$dir" \
    -DCMAKE_TOOLCHAIN_FILE="$PWD/agent/ports/freertos/examples/stm32l476/toolchain.cmake" \
    -DIOF_ARM_PREFIX="$sdk/arm-zephyr-eabi/bin/arm-zephyr-eabi-" &&
    cmake --build "$dir"; } >"$dir.log" 2>&1; then
    echo "PASS build_${os}_stm32l476"
  else
    cat "$dir.log"
    echo "FAIL build_${os}_stm32l476"
    failures=$((failures + 1))
  fi
done

# The bare metal sample (samples/baremetal/serial), which checks in with IoF over the
# serial link and lights an LED from a flag, with the same compiler.
dir="$out/sample-baremetal-serial"
if { cmake -GNinja -S samples/baremetal/serial -B "$dir" \
  -DCMAKE_TOOLCHAIN_FILE="$PWD/agent/ports/freertos/examples/stm32l476/toolchain.cmake" \
  -DIOF_ARM_PREFIX="$sdk/arm-zephyr-eabi/bin/arm-zephyr-eabi-" &&
  cmake --build "$dir"; } >"$dir.log" 2>&1; then
  echo "PASS build_sample_baremetal_serial"
else
  cat "$dir.log"
  echo "FAIL build_sample_baremetal_serial"
  failures=$((failures + 1))
fi

# The ThreadX sample (samples/threadx/serial), which takes flag sets from IoF over the
# serial link (scripts/test-board-threadx.sh), for the same chip with the same compiler.
dir="$out/threadx-sample"
if { cmake -GNinja -S samples/threadx/serial -B "$dir" \
  -DCMAKE_TOOLCHAIN_FILE="$PWD/agent/ports/freertos/examples/stm32l476/toolchain.cmake" \
  -DIOF_ARM_PREFIX="$sdk/arm-zephyr-eabi/bin/arm-zephyr-eabi-" &&
  cmake --build "$dir"; } >"$dir.log" 2>&1; then
  echo "PASS build_threadx_sample_stm32l476"
else
  cat "$dir.log"
  echo "FAIL build_threadx_sample_stm32l476"
  failures=$((failures + 1))
fi

# The FreeRTOS sample (samples/freertos/serial) for the same chip, with the public half of
# IoF's test key. It has no default key: a build without one, or with a file that is not an
# uncompressed point, fails.
toolchain="$PWD/agent/ports/freertos/examples/stm32l476/toolchain.cmake"
python3 -I -c 'import sys
lines = [line for line in open(sys.argv[1]) if not line.startswith("#")]
open(sys.argv[2], "wb").write(bytes.fromhex("".join("".join(lines).split())))' \
  protocol/vectors/keys/key-1-public.hex "$out/operator-key.bin"
head -c 64 "$out/operator-key.bin" >"$out/short-key.bin"
sample_cmake=(cmake -GNinja -S samples/freertos/serial -DCMAKE_TOOLCHAIN_FILE="$toolchain"
  -DIOF_ARM_PREFIX="$sdk/arm-zephyr-eabi/bin/arm-zephyr-eabi-")
dir="$out/sample-freertos-serial"
if { "${sample_cmake[@]}" -B "$dir" -DIOF_OPERATOR_KEY="$out/operator-key.bin" &&
  cmake --build "$dir"; } >"$dir.log" 2>&1; then
  echo "PASS build_sample_freertos_serial"
else
  cat "$dir.log"
  echo "FAIL build_sample_freertos_serial"
  failures=$((failures + 1))
fi
for wrong in "no_key||Set IOF_OPERATOR_KEY" "short_key|$out/short-key.bin|is not an uncompressed P-256 point"; do
  IFS='|' read -r name file message <<<"$wrong"
  dir="$out/sample-freertos-$name"
  if "${sample_cmake[@]}" -B "$dir" -DIOF_OPERATOR_KEY="$file" >"$dir.log" 2>&1; then
    echo "FAIL build_sample_freertos_$name: built, but should fail"
    failures=$((failures + 1))
  elif ! tr -s ' \n' ' ' <"$dir.log" | grep -qF "$message"; then
    cat "$dir.log"
    echo "FAIL build_sample_freertos_$name: failed without the message"
    failures=$((failures + 1))
  else
    echo "PASS build_sample_freertos_$name"
  fi
done

# The signature timing application (tests/signing-time) for the same board, with each
# mbedTLS configuration scripts/measure-board-signing.sh measures, so a change that
# breaks it fails here.
for config in default p256m; do
  extra=()
  [ "$config" = default ] || extra=(-DEXTRA_CONF_FILE=p256m.conf)
  dir="$out/signing-time-$board-$config"
  if { cmake -GNinja -S tests/signing-time -B "$dir" -DBOARD="$board" "${extra[@]}" &&
    cmake --build "$dir"; } >"$dir.log" 2>&1; then
    echo "PASS build_signing_time_${board}_$config"
  else
    cat "$dir.log"
    echo "FAIL build_signing_time_${board}_$config"
    failures=$((failures + 1))
  fi
done

# The sample (samples/zephyr/lwm2m), which takes IoF from its west.yml as a firmware
# developer's application does, built on native_sim in a west workspace of its own, so
# that Zephyr finds IoF only as a project of that manifest, through zephyr/module.yml.
# West reads the module list from the workspace that holds ZEPHYR_BASE, so the workspace
# has its own Zephyr: a clone of $ZEPHYR_BASE that shares its objects, with the
# manifest-rev `west update` would leave, which west reads Zephyr's west.yml from. Each
# other project links to a checkout instead of being fetched: IoF to this one, so the
# build takes the change under test and not the tag west.yml pins, and Zephyr's modules
# to those of $ZEPHYR_BASE's workspace.
ws="$out/west"
mkdir -p "$ws/.west"
cp -R samples/zephyr/lwm2m "$ws/app"
printf '[manifest]\npath = app\nfile = west.yml\n\n[zephyr]\nbase = zephyr\n' >"$ws/.west/config"
git clone -q --shared --no-checkout "$ZEPHYR_BASE" "$ws/zephyr"
git -C "$ws/zephyr" checkout -q --detach "$(git -C "$ZEPHYR_BASE" rev-parse HEAD)"
git -C "$ws/zephyr" update-ref refs/heads/manifest-rev HEAD
projects="$(cd "$ws" && west list -f '{name} {path}')"
while read -r name path; do
  case $name in
  manifest | zephyr) continue ;;
  iof) target=$PWD ;;
  *) target="$(dirname "$ZEPHYR_BASE")/$path" ;;
  esac
  if [ ! -d "$target" ]; then
    echo "FAIL build_sample_lwm2m: west.yml needs $name, which the Zephyr workspace lacks at $target"
    exit 1
  fi
  mkdir -p "$ws/$(dirname "$path")"
  ln -s "$target" "$ws/$path"
done <<<"$projects"
if { ZEPHYR_BASE="$ws/zephyr" cmake -GNinja -S "$ws/app" -B "$out/sample" -DBOARD=native_sim &&
  cmake --build "$out/sample"; } >"$out/sample.log" 2>&1; then
  echo "PASS build_sample_lwm2m"
else
  cat "$out/sample.log"
  echo "FAIL build_sample_lwm2m"
  failures=$((failures + 1))
fi

# The Zephyr gateway's radio (connectors/ble-gateway/zephyr-radio), a GATT client,
# builds on native_sim and on the nRF52840 DK, whose UART it relays frames over.
for board in native_sim nrf52840dk/nrf52840; do
  gateway="$out/gateway-${board%%/*}"
  if { cmake -GNinja -S connectors/ble-gateway/zephyr-radio -B "$gateway" -DBOARD="$board" &&
    cmake --build "$gateway"; } >"$gateway.log" 2>&1; then
    echo "PASS build_gateway_${board%%/*}"
  else
    cat "$gateway.log"
    echo "FAIL build_gateway_${board%%/*}"
    failures=$((failures + 1))
  fi
done

# The gateway has no default for its timeout and sizes: a build without one fails.
for setting in IOF_GATEWAY_STEP_TIMEOUT_MS IOF_GATEWAY_MAX_FRAME IOF_GATEWAY_RX_BUFFER_SIZE; do
  name="gateway_no_$setting"
  conf="$out/$name.conf"
  sed "/^CONFIG_$setting=/d" connectors/ble-gateway/zephyr-radio/prj.conf >"$conf"
  if cmake -GNinja -S connectors/ble-gateway/zephyr-radio -B "$out/$name" -DBOARD=native_sim -DCONF_FILE="$conf" \
    >"$out/$name.log" 2>&1; then
    echo "FAIL build_$name: built, but should fail"
    failures=$((failures + 1))
  elif ! grep -qF "Set CONFIG_$setting to a whole number above 0" "$out/$name.log"; then
    cat "$out/$name.log"
    echo "FAIL build_$name: failed without the message"
    failures=$((failures + 1))
  else
    echo "PASS build_$name"
  fi
done

# must_fail <name> <message> <setting to drop or set>... [-- <cmake args>...]
# Builds the agent library of the test application $app with its prj.conf less each CONFIG_X
# named and plus each CONFIG_X=v given, and passes when the build fails with <message>.
must_fail() {
  local name=$1 message=$2 dir="$out/$1" conf="$out/$1.conf"
  shift 2
  cp "$app/prj.conf" "$conf"
  while [ $# -gt 0 ] && [ "$1" != -- ]; do
    sed -i "/^${1%%=*}=/d" "$conf"
    case $1 in *=*) echo "$1" >>"$conf" ;; esac
    shift
  done
  [ $# -gt 0 ] && shift
  if { cmake -GNinja -S "$app" -B "$dir" -DBOARD=native_sim -DCONF_FILE="$conf" "$@" &&
    cmake --build "$dir" --target iof; } >"$dir.log" 2>&1; then
    echo "FAIL build_$name: built, but should fail with: $message"
    failures=$((failures + 1))
  elif ! grep -qF -- "$message" "$dir.log"; then
    echo "FAIL build_$name: failed without: $message"
    cat "$dir.log"
    failures=$((failures + 1))
  else
    echo "PASS build_$name"
  fi
}

for setting in IOF_RETAINED_SIZE IOF_RECEIVE_BUFFER_SIZE IOF_SET_SLOT_SIZE IOF_SET_PIECE_SIZE \
  IOF_CONTACT_LIMIT_S IOF_CONTACT_SAVE_S; do
  message="Set CONFIG_$setting to a whole number above 0"
  must_fail "no_$setting" "$message" "CONFIG_$setting"
  must_fail "zero_$setting" "$message" "CONFIG_$setting=0"
done
must_fail negative_contact_limit "Set CONFIG_IOF_CONTACT_LIMIT_S to a whole number above 0" \
  CONFIG_IOF_CONTACT_LIMIT_S=-5 CONFIG_IOF_CONTACT_SAVE_S=-10
must_fail contact_save_at_limit '#error "IOF_CONTACT_SAVE_S must be shorter than IOF_CONTACT_LIMIT_S"' \
  CONFIG_IOF_CONTACT_SAVE_S=3600
# The test application declares two flags, so its read marks need 20 bytes.
must_fail retained_too_small "CONFIG_IOF_RETAINED_SIZE is too small for the declared flags" \
  CONFIG_IOF_RETAINED_SIZE=19
: >"$out/no_chosen.overlay"
must_fail no_chosen_partition '#error "Set the devicetree chosen node iof,partition' \
  -- -DDTC_OVERLAY_FILE="$out/no_chosen.overlay"

# The LwM2M transport's settings, in the application that uses it (IOF-102).
app=agent/ports/zephyr/tests/lwm2m
for setting in IOF_LWM2M_OBJECT_ID IOF_LWM2M_REPORT_SIZE; do
  message="Set CONFIG_$setting to a whole number above 0"
  must_fail "no_$setting" "$message" "CONFIG_$setting"
  must_fail "zero_$setting" "$message" "CONFIG_$setting=0"
done
must_fail object_id_past_16_bits "Set CONFIG_IOF_LWM2M_OBJECT_ID to an LwM2M object ID from 1 to 65534" \
  CONFIG_IOF_LWM2M_OBJECT_ID=65535

# The MQTT transport's setting, in the application that uses it.
app=agent/ports/zephyr/tests/mqtt
must_fail no_IOF_MQTT_REPORT_SIZE "Set CONFIG_IOF_MQTT_REPORT_SIZE to a whole number above 0" \
  CONFIG_IOF_MQTT_REPORT_SIZE
must_fail zero_IOF_MQTT_REPORT_SIZE "Set CONFIG_IOF_MQTT_REPORT_SIZE to a whole number above 0" \
  CONFIG_IOF_MQTT_REPORT_SIZE=0
# An application with Zephyr's MQTT library that does not turn the transport on needs none
# of its settings.
sed '/^CONFIG_IOF_MQTT/d' "$app/prj.conf" >"$out/mqtt_off.conf"
if { cmake -GNinja -S "$app" -B "$out/mqtt_off" -DBOARD=native_sim -DCONF_FILE="$out/mqtt_off.conf" &&
  cmake --build "$out/mqtt_off" --target iof; } >"$out/mqtt_off.log" 2>&1; then
  echo "PASS build_mqtt_library_without_transport"
else
  echo "FAIL build_mqtt_library_without_transport"
  cat "$out/mqtt_off.log"
  failures=$((failures + 1))
fi
[ "$failures" -eq 0 ]
