#!/usr/bin/env bash
# The Embassy example (agent/rust/examples/stm32l476-disco) on the board of the hardware
# tests (IOF-146, IOF-156), the STM32L476 Discovery kit, through the Raspberry Pi it is
# plugged into. docs/hardware-tests.md says how to set up the rig.
#
# This machine builds the example with the public half of IoF's test key and runs
# iof-server with that key; the Pi reaches it through `ssh -R`, flashes the board, with its
# flag store erased, and runs the serial example connector on the ST-Link's serial port,
# which is the board's USART2. The LED is read from the chip: OpenOCD reads the output
# register of its port while the firmware runs.
#
# It passes a step when IoF holds the device's report of new-led off with nothing pending
# and the LED is dark; the next when, after the operator turns the flag on, IoF says the
# flag is confirmed with nothing pending and the LED is lit; and the last when, after the
# operator turns it off, IoF says off and the LED is dark again. It prints PASS or FAIL for
# each step, and a failed step shows the logs and ends the test.
#
# Needs cargo with the thumbv7em-none-eabihf target, arm-none-eabi-gcc with newlib,
# python3, and ssh to the Pi without a password.
# Usage: scripts/test-board-embassy.sh <pi>, <pi> an ssh destination such as
# pi@raspberrypi. Exits 0 when every step passes.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
[ $# -eq 1 ] || { echo "usage: scripts/test-board-embassy.sh <pi>" >&2; exit 2; }
pi=$1
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
# How long each step may take to pass, in seconds.
step_limit=60
# The output data register of GPIOE and the bit of LD5, the green LED (PE8).
led_register=0x48001014
led_bit=8
# shellcheck source=scripts/board-lib.sh
. scripts/board-lib.sh

out="$(mktemp -d)"
remote=""
pids=()
# Stops the connector by a pattern that matches only it: one that matched the remote
# shell's own command line would kill that shell first.
cleanup() {
  [ -z "$remote" ] || ssh "$pi" "pkill -f '^python3 $remote/serial-example/'" || true
  for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
  for pid in "${pids[@]}"; do wait "$pid" 2>/dev/null || true; done
  board_remote_remove
  rm -rf "$out"
}
trap cleanup EXIT
fail() { echo "test-board-embassy: $1" >&2; exit 1; }
# shellcheck source=scripts/end-to-end-lib.sh
. scripts/end-to-end-lib.sh

(cd server && cargo build --locked --quiet --bins)
iof_server=server/target/debug/iof-server
iof=server/target/debug/iof
# The bytes of the test key's hex file, less its comment lines.
python3 -I -c 'import sys
lines = [line for line in open(sys.argv[1]) if not line.startswith("#")]
open(sys.argv[2], "wb").write(bytes.fromhex("".join("".join(lines).split())))' \
  protocol/vectors/keys/key-1-public.hex "$out/operator-key.bin"
example=agent/rust/examples/stm32l476-disco
# From its own folder, whose .cargo/config.toml and toolchain file cargo reads.
(cd "$example" && IOF_OPERATOR_KEY="$out/operator-key.bin" CARGO_TARGET_DIR="$out/build" \
  cargo build --release --locked) >"$out/build.log" 2>&1 ||
  { cat "$out/build.log"; fail "the example did not build"; }
cp "$out/build/thumbv7em-none-eabihf/release/iof-agent-example-stm32l476-disco" "$out/example.elf"

board_remote_make || fail "cannot reach the Pi at $pi"
scp -q -r "$out/example.elf" connectors/serial-example connectors/python-example \
  "$pi:$remote/" || fail "cannot copy the image and the connector to $pi"
board_erase "$out/erase.log" || { cat "$out/erase.log" >&2; fail "the board was not erased"; }

start_server "$out"
"$iof" flag new new-led >/dev/null
"$iof" flag set new-led off >/dev/null
ssh -o ExitOnForwardFailure=yes -R "127.0.0.1:$http_port:127.0.0.1:$http_port" "$pi" \
  "IOF_CONNECTOR_KEY=$connector_key exec python3 $remote/serial-example/serial_connector.py \
  --port $console --baud 115200 --iof-url http://127.0.0.1:$http_port --retry-ms 1000 \
  --retry-max-ms 10000 --timeout-ms 10000 --max-payload-bytes 512" >"$out/connector.log" 2>&1 &
pids+=($!)
wait_for "$out/connector.log" serving "$!"
board_flash "$remote/example.elf" "$out/flash.log" || { cat "$out/flash.log" >&2; fail "the board was not flashed"; }

# led_is <0|1>: whether the LED's pin is driven low or high.
led_is() {
  local value
  value="$(ssh "$pi" "$openocd -c 'init; echo \"led [read_memory $led_register 32 1]\"; shutdown'" 2>&1 |
    sed -n 's/^led \(0x[0-9a-f]*\)$/\1/p')"
  [ -n "$value" ] && [ $(((value >> led_bit) & 1)) -eq "$1" ]
}

# reported <off|confirmed>: whether IoF holds the device's report of new-led in that
# state, with a set held, none refused and nothing pending. Writes what IoF shows to
# device.json.
reported() {
  local device
  device="$("$iof" device list 2>/dev/null |
    python3 -c 'import json, sys; print(json.load(sys.stdin)["devices"][0]["id"])' 2>/dev/null)" &&
    "$iof" device show "$device" >"$out/device.json" 2>/dev/null &&
    python3 -I - "$out/device.json" "$1" <<'PY'
import json, sys
device = json.load(open(sys.argv[1]))
flag = next(f for f in device["flags"] if f["name"] == "new-led")
ok = (device["held_set"] is not None and device["refusal"] is None
      and flag["state"] == sys.argv[2] and not flag["pending"])
sys.exit(0 if ok else 1)
PY
}

# step <state> <0|1> <what>: waits until IoF reports the state and the LED's pin is so.
step() {
  local deadline=$((SECONDS + step_limit))
  until_by "$deadline" reported "$1" && until_by "$deadline" led_is "$2" || {
    echo "FAIL $3"
    for log in connector.log iof-server.log device.json; do
      echo "--- $log"
      cat "$out/$log" 2>/dev/null || true
    done >&2
    exit 1
  }
  echo "PASS $3"
}

step off 0 "the device checked in: IoF shows new-led off and the LED is dark"
"$iof" flag set new-led on >/dev/null
step confirmed 1 "the flag turned on: the LED is lit and IoF shows it confirmed"
"$iof" flag set new-led off >/dev/null
step off 0 "the flag turned off: the LED is dark and IoF shows it off"
