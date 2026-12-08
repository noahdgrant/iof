# Embassy example: an LED turned on from IoF

A Rust firmware on Embassy for the STM32L476 Discovery kit that checks in with IoF over a serial link and lights the green LED (LD5) while the flag `new-led` is on (IOF-146, IOF-156). Copy it as the start of your own firmware.

The board talks over its ST-Link's USB serial port (USART2) to the [serial example connector](../../../../connectors/serial-example/README.md), which talks to `iof-server`. The firmware uses the [Rust bindings](../../README.md) and the [Rust serial transport](../../serial-link/src/lib.rs).

## What you need

- The STM32L476 Discovery kit (32L476GDISCOVERY), with its ST-Link USB port (mini-B) plugged into a Linux machine. Close any terminal open on its serial port, `/dev/ttyACM0`: two readers split its bytes. Your user needs access to that port, on most systems through the `dialout` group.
- On that machine: `git`, Rust through [`rustup`](https://rustup.rs), `arm-none-eabi-gcc` with newlib, `openocd` (or [`probe-rs`](https://probe.rs)), `openssl` and `python3`.
- The network, the first time: `cargo` downloads the toolchain and the crates.

The steps run everything on one machine, and the server serves plain HTTP on `127.0.0.1`. That is for this trial only: the [install guide](../../../../docs/install.md) sets up a server for real devices.

## 1. Build IoF

```sh
git clone https://github.com/noahdgrant/iof.git
cd iof
(cd server && cargo build --locked --release --bins)
```

Run the rest from the repository's root, in one shell, with these set:

```sh
export PATH="$PWD/server/target/release:$PATH"
export demo="$HOME/iof-embassy-demo"
mkdir -p "$demo"
```

## 2. Make the signing key and start the server

IoF signs each flag set with this key, and the firmware holds its public half:

```sh
(umask 077 && openssl ecparam -name prime256v1 -genkey -noout -out "$demo/signing-key.pem")
openssl ec -in "$demo/signing-key.pem" -pubout -outform DER 2>/dev/null | tail -c 65 >"$demo/operator-key.bin"
cat >"$demo/iof.toml" <<EOF
listen = "127.0.0.1:8080"
database = "$demo/iof.db"
insecure_http = true
max_body_bytes = 65536
request_timeout_seconds = 30
rate_limit_requests = 600
rate_limit_window_seconds = 60

[signer]
kind = "file"
path = "$demo/signing-key.pem"
key_id = 1
EOF
export IOF_SERVER=http://127.0.0.1:8080
export IOF_KEY="$(iof-server init "$demo/iof.toml" me)"
iof-server serve "$demo/iof.toml" 2>"$demo/iof-server.log" &
```

Then make the flag the firmware declares, and a key for the connector:

```sh
iof flag new new-led
iof flag set new-led off
iof key new serial connector
```

The last command prints the connector's key, once. Keep it for step 4.

## 3. Build and flash the firmware

`IOF_OPERATOR_KEY` names the public key the firmware accepts flag sets from. The build stops without it.

```sh
(cd agent/rust/examples/stm32l476-disco &&
  rustup target add thumbv7em-none-eabihf &&
  IOF_OPERATOR_KEY="$demo/operator-key.bin" cargo build --release --locked)
openocd -f board/stm32l4discovery.cfg \
  -c "program agent/rust/examples/stm32l476-disco/target/thumbv7em-none-eabihf/release/iof-agent-example-stm32l476-disco verify reset exit"
```

With `probe-rs`, `cargo run --release` in the example's folder, with `IOF_OPERATOR_KEY` set, builds, flashes and stays attached.

The agent keeps its state in the last 64 KB of the chip's flash, from `0x080F0000`. A board that ran another IoF firmware there starts clean after `openocd -f board/stm32l4discovery.cfg -c 'init; reset halt; stm32l4x mass_erase 0; shutdown'`, which erases all of the flash; flash again afterwards.

## 4. Start the connector

```sh
IOF_CONNECTOR_KEY=iof_connector_... connectors/serial-example/serial_connector.py \
  --port /dev/ttyACM0 --baud 115200 --iof-url "$IOF_SERVER" \
  --retry-ms 1000 --retry-max-ms 60000 --timeout-ms 10000 --max-payload-bytes 512 \
  2>"$demo/connector.log" &
```

Within a few seconds the board has checked in. Its ID is the chip's unique ID:

```sh
iof device list
```

## 5. Turn the flag on

```sh
iof flag set new-led on
```

The board checks in every 5 seconds, so the green LED lights within that. The firmware then confirms the flag, and its report comes back:

```sh
iof device show <the ID iof device list printed>
```

`new-led` shows `"state": "confirmed"` and `"pending": false`. Turn it off again with `iof flag set new-led off`, and the LED goes dark.

Pushing the joystick's centre panics the firmware, which the next start counts as a crash. A crash reverts a flag that was read while on trial; this firmware confirms `new-led` as soon as the LED is lit, so the flag stays on.

Stop the connector and the server with `kill %2 %1`.

## What to change for your product

| Where | What |
|---|---|
| [`.cargo/config.toml`](.cargo/config.toml) | Your flags, the limit on time without server contact and the agent's sizes. IoF has no default for them |
| [`src/main.rs`](src/main.rs) | The behaviour behind each flag, and when it is confirmed; the firmware version, hardware revision, device ID and key ID; the check-in period, ACK timeout, report retry and largest report; the clock, pins and watchdog |
| [`src/platform.rs`](src/platform.rs) | Storage, retained memory, reset cause and the signature check, for your chip |
| [`memory.x`](memory.x) | Your chip's memory, less what the store takes |
| [`serial-link`](../../serial-link/src/lib.rs) | The transport over the serial link. For another link, write one that calls the core as it does ([custom protocol guide](../../../../docs/custom-protocol.md)) |

The checks build this example on every change, and `scripts/test-board-embassy.sh` runs it on the board of the [hardware tests](../../../../docs/hardware-tests.md).
