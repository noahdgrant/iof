#!/usr/bin/env bash
# Builds the ESP-IDF sample (samples/esp-idf/serial; IOF-61, IOF-146) and runs it on QEMU
# for the ESP32, with no board, against iof-server and the serial example connector, which
# reads the link's UART as a pseudo terminal.
#
# Two builds, each with the public half of IoF's test key:
# - with sdkconfig.console, whose console QEMU writes to a file: an operator turns the flag
#   status-led on and then off, the firmware prints each change, and IoF shows the flag
#   confirmed, then off, with nothing pending;
# - as sdkconfig.defaults has it, with the link on UART0 and no console: IoF shows the flag
#   confirmed.
# Before them, builds that must fail: no operator key, one that is not a key, and a console
# on the link's UART. QEMU does not emulate the LED.
#
# Needs an ESP-IDF 5.3 or later, which IDF_PATH names, with its tools installed for the
# esp32 (the QEMU is installed here when missing), cargo and python3.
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
stop_all() {
  for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
  for pid in "${pids[@]}"; do wait "$pid" 2>/dev/null || true; done
  pids=()
}
trap 'stop_all; rm -rf "$out"' EXIT
fail() {
  echo "test-esp-idf-sample: $1" >&2
  for log in "$out"/*/*.log "$out"/*/device.json; do
    [ -f "$log" ] || continue
    echo "--- ${log#"$out"/}" >&2
    tail -n 20 "$log" | cut -c1-300 >&2
  done
  exit 1
}
# shellcheck source=scripts/end-to-end-lib.sh
. scripts/end-to-end-lib.sh

(cd server && cargo build --locked --quiet --bins)
iof_server=server/target/debug/iof-server
iof=server/target/debug/iof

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
  idf.py -C "$sample" -B "$dir/build" -D "SDKCONFIG=$dir/sdkconfig" \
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
  IOF_CONNECTOR_KEY="$connector_key" python3 connectors/serial-example/serial_connector.py \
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
