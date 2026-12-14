#!/usr/bin/env bash
# Builds the ESP-IDF samples (samples/esp-idf; IOF-61, IOF-146, IOF-324) and runs them on
# QEMU for the ESP32, with no board, against iof-server.
#
# The serial sample runs against the serial connector, which reads the link's UART as a
# pseudo terminal. Two builds, each with the public half of IoF's test key:
# - with sdkconfig.console, whose console QEMU writes to a file: an operator turns the flag
#   status-led on and then off, the firmware prints each change, and IoF shows the flag
#   confirmed, then off, with nothing pending;
# - as sdkconfig.defaults has it, with the link on UART0 and no console: IoF shows the flag
#   confirmed.
# Before them, builds that must fail: no operator key, one that is not a key, and a console
# on the link's UART. QEMU does not emulate the LED.
#
# The MQTT sample runs over QEMU's emulated Ethernet against Mosquitto and the MQTT
# connector, on MQTT 3.1.1 and 5: IoF's flag change reaches the device and its report
# returns. Before that, builds that must fail, one per setting of the sample that has no
# default left unset; the build for a board, with Wi-Fi; and a build against the component
# as packed for the ESP Component Registry, with the MQTT transport on.
#
# Needs an ESP-IDF 5.3 or later, which IDF_PATH names, with its tools installed for the
# esp32 (the QEMU is installed here when missing), cargo, python3, and mosquitto on PATH
# or Docker.
# Usage: scripts/test-esp-idf-sample.sh
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
if [ -z "${IDF_PATH:-}" ] || [ ! -f "$IDF_PATH/export.sh" ]; then
  echo "scripts/test-esp-idf-sample.sh: set IDF_PATH to an ESP-IDF checkout with its tools installed" >&2
  exit 2
fi
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
# How long one step may take to pass, in seconds.
step_limit=120
sample="$PWD/samples/esp-idf/serial"
out="$(mktemp -d)"
pids=()
containers=()
stop_all() {
  for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
  for pid in "${pids[@]}"; do wait "$pid" 2>/dev/null || true; done
  for container in "${containers[@]}"; do docker rm -f "$container" >/dev/null 2>&1 || true; done
  pids=()
  containers=()
}
trap 'stop_all; rm -rf "$out"' EXIT
fail() {
  echo "test-esp-idf-sample: $1" >&2
  for log in "$out"/*.log "$out"/*/*.log "$out"/*/device.json; do
    [ -f "$log" ] || continue
    echo "--- ${log#"$out"/}" >&2
    tail -n 20 "$log" | cut -c1-300 >&2
  done
  exit 1
}
# shellcheck source=scripts/end-to-end-lib.sh
. scripts/end-to-end-lib.sh

# The broker, by the digest the MQTT connector's tests use.
mosquitto_image="eclipse-mosquitto@sha256:81a6193ae693942a3231cd3ac52875b02b7e3a19da671b2fb4b55cc874c5b279"
if command -v mosquitto >/dev/null; then
  broker=local
elif docker info >/dev/null 2>&1; then
  broker=docker
  scripts/retry.sh docker pull -q "$mosquitto_image" >/dev/null
else
  fail "needs mosquitto on PATH, or Docker running"
fi

(cd server && cargo build --locked --quiet --bins)
iof_server=server/target/debug/iof-server
iof=server/target/debug/iof
(cd connectors/mqtt && cargo build --locked --quiet --bin iof-mqtt-connector)
connector=connectors/mqtt/target/debug/iof-mqtt-connector

# shellcheck disable=SC1091 # ESP-IDF's own script
. "$IDF_PATH/export.sh" >/dev/null
if ! command -v qemu-system-xtensa >/dev/null; then
  python3 "$IDF_PATH/tools/idf_tools.py" install qemu-xtensa
  # shellcheck disable=SC1091
  . "$IDF_PATH/export.sh" >/dev/null
fi

# The bytes of the test key's hex file, less its comment lines.
python3 -I -c 'import sys
lines = [line for line in open(sys.argv[1]) if not line.startswith("#")]
open(sys.argv[2], "wb").write(bytes.fromhex("".join("".join(lines).split())))' \
  protocol/vectors/keys/key-1-public.hex "$out/operator-key.bin"

# build <name> <settings files, ; separated> [idf.py settings...]: builds the sample
# outside the repository, in $out/<name>, with its output in $out/<name>/build.log.
build() {
  local dir="$out/$1" settings=$2
  shift 2
  mkdir -p "$dir"
  idf.py -C "${app:-$sample}" -B "$dir/build" -D "SDKCONFIG=$dir/sdkconfig" \
    -D "SDKCONFIG_DEFAULTS=$settings" -D IDF_TARGET=esp32 "$@" build >"$dir/build.log" 2>&1
}

# refuses <name> <message> <settings files> [idf.py settings...]: the build fails with it.
refuses() {
  local name=$1 message=$2
  shift 2
  ! build "$name" "$@" || fail "$name: built, but should fail with: $message"
  # CMake wraps a long message over several lines.
  tr -s ' \n' '  ' <"$out/$name/build.log" | grep -qF -- "$message" ||
    fail "$name: the build failed without: $message"
  echo "PASS the build is refused: $name"
}

defaults="$sample/sdkconfig.defaults"
qemu="$sample/sdkconfig.qemu"
key=(-D "IOF_OPERATOR_KEY=$out/operator-key.bin")
refuses no-key "Set IOF_OPERATOR_KEY" "$defaults"
head -c 64 "$out/operator-key.bin" >"$out/short-key.bin"
refuses short-key "is not an uncompressed P-256 point" "$defaults" \
  -D "IOF_OPERATOR_KEY=$out/short-key.bin"
printf 'CONFIG_ESP_CONSOLE_UART_DEFAULT=y\n' >"$out/console-on-link.settings"
refuses console-on-link "would be mixed into the link" "$defaults;$out/console-on-link.settings" "${key[@]}"

# step <what> <command...>
step() {
  local what=$1
  shift
  until_by "$((SECONDS + step_limit))" "$@" || fail "$what, not within ${step_limit}s"
}
# printed <log> <line>: whether the firmware's last line about the flag is that one.
printed() { [ "$(grep -a '^status-led: ' "$1" | tail -n 1 | tr -d '\r')" = "$2" ]; }
# iof_shows <off|confirmed>: whether IoF holds a report of the one device that runs the
# flag in that state, with no set refused and nothing pending.
iof_shows() {
  local device
  device="$("$iof" device list 2>/dev/null |
    python3 -c 'import json, sys; print(json.load(sys.stdin)["devices"][0]["id"])' 2>/dev/null)" &&
    "$iof" device show "$device" >"$run/device.json" 2>/dev/null &&
    python3 -I - "$run/device.json" "$1" <<'PY'
import json, sys
device = json.load(open(sys.argv[1]))
flag = next((f for f in device["flags"] if f["name"] == "status-led"), {})
ok = (device["held_set"] is not None and device["refusal"] is None
      and flag.get("state") == sys.argv[2] and not flag.get("pending"))
sys.exit(0 if ok else 1)
PY
}

# start <name> <the link's UART> <QEMU -serial settings...>: a server with the flag off,
# the built sample on QEMU, and the connector on the link's pseudo terminal.
start() {
  run="$out/$1"
  local uart=$2
  shift 2
  start_server "$run"
  "$iof" flag new status-led >/dev/null
  "$iof" flag set status-led off >/dev/null
  (cd "$run/build" && esptool.py --chip esp32 merge_bin --fill-flash-size 4MB \
    -o "$run/flash.bin" "@flash_args" >/dev/null)
  qemu-system-xtensa -machine esp32 -display none -monitor none \
    -drive "file=$run/flash.bin,if=mtd,format=raw" "$@" </dev/null >"$run/qemu.log" 2>&1 &
  pids+=($!)
  wait_for "$run/qemu.log" "(label serial$uart)" "$!"
  local tty
  tty="$(sed -n "s|^char device redirected to \(/dev/pts/[0-9]*\) (label serial$uart)\$|\1|p" \
    "$run/qemu.log")"
  IOF_CONNECTOR_KEY="$connector_key" python3 connectors/serial/serial_connector.py \
    --port "$tty" --baud 115200 --iof-url "$IOF_SERVER" --retry-ms 100 \
    --retry-max-ms 1000 --timeout-ms 5000 --max-payload-bytes 512 >"$run/connector.log" 2>&1 &
  pids+=($!)
}

build console "$defaults;$sample/sdkconfig.console;$qemu" "${key[@]}" ||
  fail "the sample did not build with sdkconfig.console"
start console 2 -serial "file:$out/console/console.log" -serial null -serial pty
step "IoF did not show the device's first report" iof_shows off
printed "$run/console.log" "status-led: off" || fail "the firmware did not start with the flag off"
"$iof" flag set status-led on >/dev/null
step "the firmware did not print the flag on" printed "$run/console.log" "status-led: on"
step "IoF did not show the flag confirmed" iof_shows confirmed
"$iof" flag set status-led off >/dev/null
step "the firmware did not print the flag off" printed "$run/console.log" "status-led: off"
step "IoF did not show the flag off" iof_shows off
stop_all
echo "PASS the flag turns the behaviour on and off, and IoF shows its report"

build usb "$defaults;$qemu" "${key[@]}" || fail "the sample did not build"
start usb 0 -serial pty
step "IoF did not show the device's first report" iof_shows off
"$iof" flag set status-led on >/dev/null
step "IoF did not show the flag confirmed" iof_shows confirmed
stop_all
echo "PASS the link on UART0: IoF shows the flag confirmed"

# The MQTT sample.
app="$PWD/samples/esp-idf/mqtt"
mqtt_defaults="$app/sdkconfig.defaults"
# settings <name> <line>...: a settings file with those lines.
settings() {
  local file="$out/$1.settings"
  shift
  printf '%s\n' "$@" >"$file"
  echo "$file"
}
wifi=('CONFIG_SAMPLE_WIFI_SSID="iof-test"' 'CONFIG_SAMPLE_WIFI_PASSWORD="not a password"')
uri='CONFIG_SAMPLE_BROKER_URI="mqtt://192.0.2.1:1883"'
board="$(settings board "$uri" "${wifi[@]}")"

refuses mqtt-no-key "Set IOF_OPERATOR_KEY" "$mqtt_defaults;$board"
refuses no-broker "Set CONFIG_SAMPLE_BROKER_URI" \
  "$mqtt_defaults;$(settings no-broker "${wifi[@]}")" "${key[@]}"
refuses no-root "Set CONFIG_SAMPLE_TOPIC_ROOT" \
  "$mqtt_defaults;$board;$(settings no-root 'CONFIG_SAMPLE_TOPIC_ROOT=""')" "${key[@]}"
refuses no-ssid "Set CONFIG_SAMPLE_WIFI_SSID" \
  "$mqtt_defaults;$(settings no-ssid "$uri" "${wifi[1]}")" "${key[@]}"
refuses no-password "Set CONFIG_SAMPLE_WIFI_PASSWORD" \
  "$mqtt_defaults;$(settings no-password "$uri" "${wifi[0]}")" "${key[@]}"
refuses mqtt-off "Set CONFIG_IOF_MQTT=y" \
  "$mqtt_defaults;$board;$(settings off 'CONFIG_IOF_MQTT=n')" "${key[@]}"
refuses no-report-size "Set CONFIG_IOF_REPORT_SIZE to a whole number above 0" \
  "$mqtt_defaults;$board;$(settings no-report-size 'CONFIG_IOF_REPORT_SIZE=0')" "${key[@]}"

build wifi "$mqtt_defaults;$board" "${key[@]}" || fail "the MQTT sample did not build for Wi-Fi"
echo "PASS the MQTT sample builds for a board, with Wi-Fi"

# The sample as a firmware that took noahdgrant/iof from the registry: a copy outside the
# repository with the unpacked package as its dependency, as scripts/check-esp-idf.sh does
# for the test app.
scripts/pack-esp-idf-component.sh "$out/dist" >"$out/pack.log" 2>&1 ||
  { cat "$out/pack.log" >&2; fail "the component did not pack"; }
package="$out/noahdgrant__iof"
mkdir "$package"
tar -xzf "$out"/dist/iof_*.tgz -C "$package"
mkdir "$out/package_app"
cp -r "$app/main" "$app/flags" "$app/CMakeLists.txt" "$app/sdkconfig.defaults" "$out/package_app"
sed -i '/EXTRA_COMPONENT_DIRS/d' "$out/package_app/CMakeLists.txt"
printf 'dependencies:\n  noahdgrant/iof:\n    version: "*"\n    override_path: "%s"\n' "$package" \
  >"$out/package_app/main/idf_component.yml"
app="$out/package_app" build packed "$out/package_app/sdkconfig.defaults;$board" "${key[@]}" ||
  fail "the MQTT sample did not build against the packed component"
grep -q 'agent/core/src/mqtt_link.c' "$out/packed/build/compile_commands.json" ||
  fail "the build against the packed component left the MQTT transport out"
if grep -qF "$PWD/agent/" "$out/packed/build/compile_commands.json"; then
  fail "the build against the packed component used the checkout"
fi
echo "PASS the packed component builds with the MQTT transport"

# start_broker <dir> <port>: Mosquitto on 127.0.0.1:<port>, logging every packet.
start_broker() {
  local dir=$1 port=$2
  if [ "$broker" = local ]; then
    printf 'listener %s 127.0.0.1\nallow_anonymous true\n' "$port" >"$dir/mosquitto.conf"
    mosquitto -v -c "$dir/mosquitto.conf" >"$dir/mosquitto.log" 2>&1 &
  else
    local name="iof-esp-idf-mqtt-$$-$port"
    containers+=("$name")
    docker run --rm --name "$name" --publish "127.0.0.1:$port:1883" "$mosquitto_image" \
      mosquitto -v -c /mosquitto-no-auth.conf >"$dir/mosquitto.log" 2>&1 &
  fi
  pids+=($!)
  wait_for "$dir/mosquitto.log" "running" "$!"
}

# mqtt_case <name> <the level Mosquitto logs> [settings...]: the sample, built to reach a
# broker on this computer, which QEMU's network has at 10.0.2.2.
mqtt_case() {
  local name=$1 level=$2 port
  shift 2
  port="$(free_port SOCK_STREAM)"
  build "$name" "$mqtt_defaults;$app/sdkconfig.qemu;$(settings "$name" \
    "CONFIG_SAMPLE_BROKER_URI=\"mqtt://10.0.2.2:$port\"" "$@")" "${key[@]}" ||
    fail "the MQTT sample did not build for QEMU: $name"
  run="$out/$name"
  start_server "$run"
  "$iof" flag new status-led >/dev/null
  "$iof" flag set status-led off >/dev/null
  start_broker "$run" "$port"
  IOF_CONNECTOR_KEY="$connector_key" "$connector" --broker "127.0.0.1:$port" \
    --client-id iof-connector --keep-alive-s 30 --max-packet-bytes 65536 --topic-root iof \
    --iof-url "$IOF_SERVER" --retry-ms 100 --retry-max-ms 1000 --timeout-ms 10000 \
    >"$run/connector.log" 2>&1 &
  pids+=($!)
  # The broker drops a check-in no one subscribes to.
  wait_for "$run/mosquitto.log" "Sending SUBACK to iof-connector" "$!"
  (cd "$run/build" && esptool.py --chip esp32 merge_bin --fill-flash-size 4MB \
    -o "$run/flash.bin" "@flash_args" >/dev/null)
  qemu-system-xtensa -machine esp32 -display none -monitor none \
    -drive "file=$run/flash.bin,if=mtd,format=raw" -nic user,model=open_eth \
    -serial "file:$run/console.log" </dev/null >"$run/qemu.log" 2>&1 &
  pids+=($!)
  step "$name: IoF did not show the device's first report" iof_shows off
  "$iof" flag set status-led on >/dev/null
  step "$name: the firmware did not print the flag on" printed "$run/console.log" "status-led: on"
  step "$name: IoF did not show the flag confirmed" iof_shows confirmed
  "$iof" flag set status-led off >/dev/null
  step "$name: the firmware did not print the flag off" printed "$run/console.log" "status-led: off"
  step "$name: IoF did not show the flag off" iof_shows off
  # Mosquitto names the protocol level a client connected with: p2 is 3.1.1, p5 is 5.
  grep -Eq "as [0-9a-f]{12} \($level," "$run/mosquitto.log" ||
    fail "$name: the device did not connect at that MQTT version"
  stop_all
  echo "PASS $name: the flag turns the behaviour on and off, and IoF shows its report"
}

mqtt_case mqtt-3.1.1 p2
mqtt_case mqtt-5 p5 CONFIG_MQTT_PROTOCOL_5=y
