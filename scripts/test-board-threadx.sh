#!/usr/bin/env bash
# The ThreadX sample (samples/threadx/serial) on the board of the hardware tests (IOF-146,
# IOF-147, IOF-150), the STM32L476 Discovery kit, through the Raspberry Pi it is plugged
# into. docs/hardware-tests.md says how to set up the rig.
#
# This machine builds the sample and iof-server, and runs iof-server with the flag
# green-led; the Pi reaches it through `ssh -R`, so this machine may be behind NAT. The Pi
# flashes the board, whose flash is erased first, and runs the serial example connector on
# the ST-Link's serial port. The green LED is read from the chip's GPIO with OpenOCD.
#
# It passes three steps: the device checks in with the flag off and the LED dark; the
# operator turns the flag on, and the LED lights and IoF says the flag is confirmed with
# nothing pending; the operator turns it off, and the LED goes dark and IoF says so. It
# prints PASS or FAIL for each, and a failed step shows the logs and ends the test.
#
# Needs cargo, python3, cmake, ninja, arm-none-eabi-gcc (or the compiler IOF_ARM_PREFIX
# names), and ssh to the Pi without a password.
# Usage: scripts/test-board-threadx.sh <pi>, <pi> an ssh destination such as
# pi@raspberrypi. Exits 0 when every step passes.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
[ $# -eq 1 ] || { echo "usage: scripts/test-board-threadx.sh <pi>" >&2; exit 2; }
pi=$1
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
# How long each step may take to pass, in seconds.
step_limit=60
# shellcheck source=scripts/board-lib.sh
. scripts/board-lib.sh

out="$(mktemp -d)"
remote=""
pids=()
# The connector is stopped on the Pi by a pattern that matches only it: one that matched
# the remote shell's own command line would kill that shell first.
cleanup() {
  [ -z "$remote" ] || ssh "$pi" "pkill -f '^python3 $remote/'" || true
  for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
  for pid in "${pids[@]}"; do wait "$pid" 2>/dev/null || true; done
  board_remote_remove
  rm -rf "$out"
}
trap cleanup EXIT
fail() { echo "test-board-threadx: $1" >&2; exit 1; }
# shellcheck source=scripts/end-to-end-lib.sh
. scripts/end-to-end-lib.sh

(cd server && cargo build --locked --quiet --bins)
iof_server=server/target/debug/iof-server
iof=server/target/debug/iof
cmake -GNinja -S samples/threadx/serial -B "$out/build" \
  -DCMAKE_TOOLCHAIN_FILE="$PWD/agent/ports/freertos/examples/stm32l476/toolchain.cmake" \
  ${IOF_ARM_PREFIX:+-DIOF_ARM_PREFIX="$IOF_ARM_PREFIX"} >"$out/build.log" 2>&1 &&
  cmake --build "$out/build" >>"$out/build.log" 2>&1 ||
  { cat "$out/build.log"; fail "the sample did not build"; }

# The image and the connector, which imports the Python example connector beside it.
board_remote_make || fail "cannot reach the Pi at $pi"
scp -q -r "$out/build/app.elf" connectors/serial-example connectors/python-example "$pi:$remote/" ||
  fail "cannot copy the image and the connector to $pi"

# failed <why>: prints FAIL and the logs, and ends the test.
failed() {
  echo "FAIL $1"
  for log in erase.log flash.log led.log connector.log iof-server.log device.json; do
    echo "--- $log"
    cat "$out/$log" 2>/dev/null || true
  done >&2
  exit 1
}

board_erase "$out/erase.log" || failed "the board was not erased"
start_server "$out"
"$iof" flag new green-led >/dev/null
ssh -o ExitOnForwardFailure=yes -R "127.0.0.1:$http_port:127.0.0.1:$http_port" "$pi" \
  "IOF_CONNECTOR_KEY=$connector_key exec python3 $remote/serial-example/serial_connector.py \
    --port $console --baud 115200 --iof-url http://127.0.0.1:$http_port \
    --retry-ms 1000 --retry-max-ms 10000 --timeout-ms 10000 --max-payload-bytes 512" \
  >"$out/connector.log" 2>&1 &
pids+=($!)
board_flash "$remote/app.elf" "$out/flash.log" || failed "the board was not flashed"

# led_is <0|1>: whether the green LED's pin, PE8 in GPIOE's input register, reads that.
led_is() {
  local word
  # The brackets are quoted so that they reach OpenOCD, which reads and prints the word.
  ssh "$pi" "$openocd -c 'init; echo \"idr [read_memory 0x48001010 32 1]\"; shutdown'" \
    >"$out/led.log" 2>&1 || return 1
  word="$(sed -n 's/^idr \(0x[0-9a-f]*\)$/\1/p' "$out/led.log")"
  [ -n "$word" ] && [ $(((word >> 8) & 1)) -eq "$1" ]
}

# shows <state>: whether IoF's one device holds a set, refused none, and runs green-led in
# that state with nothing pending.
shows() {
  local id
  id="$("$iof" device list | python3 -c 'import json, sys
devices = json.load(sys.stdin)["devices"]
print(devices[0]["id"] if len(devices) == 1 else "")')"
  [ -n "$id" ] && "$iof" device show "$id" >"$out/device.json" 2>/dev/null &&
    python3 - "$out/device.json" "$1" <<'PY'
import json, sys
device = json.load(open(sys.argv[1]))
flag = next((f for f in device["flags"] if f["name"] == "green-led"), {})
ok = (device["held_set"] is not None and device["refusal"] is None
      and flag.get("state") == sys.argv[2] and not flag["pending"])
sys.exit(0 if ok else 1)
PY
}

# step <state> <led> <what>: waits until IoF shows the state and the LED reads as given.
step() {
  local deadline=$((SECONDS + step_limit))
  until_by "$deadline" shows "$1" || failed "$3: IoF did not show green-led $1 within ${step_limit}s"
  until_by "$deadline" led_is "$2" || failed "$3: the LED's pin did not read $2 within ${step_limit}s"
  echo "PASS $3"
}

step off 0 "the device checked in with the flag off and the LED dark"
"$iof" flag set green-led on >/dev/null
step confirmed 1 "the flag turned on lit the LED, and IoF shows it confirmed"
cp "$out/device.json" "$out/device-on.json"
cat "$out/device-on.json"
"$iof" flag set green-led off >/dev/null
step off 0 "the flag turned off darkened the LED, and IoF shows it off"
