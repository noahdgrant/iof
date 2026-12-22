# Embassy BLE sample: an LED turned on from IoF

A Rust firmware on Embassy for the Qorvo DWM3001CDK (an nRF52833) that checks in with IoF over BLE, through a gateway, and lights the green LED (D9) while the flag `new-led` is on (IOF-330). Copy it as the start of your own firmware.

The checks build this sample and do not run it: no radio runs in CI.

The board advertises the [BLE design's](../../../design/ble.md) service, and a [gateway](../../../connectors/ble-gateway/README.md) in radio range connects and talks to `iof-server`. The firmware uses the [Rust bindings](../../../agent/rust/README.md) and the [Rust BLE transport](../../../agent/rust/ble-link/src/lib.rs), on [TrouBLE](https://github.com/embassy-rs/trouble) and Nordic's SoftDevice Controller.

## What you need

- The Qorvo DWM3001CDK, with its J-Link USB port plugged into the machine that flashes it. The pins are those of Zephyr's `decawave_dwm3001cdk` board definition: the green LED D9 on P0.04, which lights with the pin low, and the button SW2 on P0.02, which pulls the pin low.
- A gateway in radio range: a Linux computer with a Bluetooth adapter and BlueZ, for the [BLE gateway](../../../connectors/ble-gateway/README.md), or one of the [BLE design](../../../design/ble.md)'s others.
- On the machine that builds: `git`, Rust through [`rustup`](https://rustup.rs), `arm-none-eabi-gcc` with newlib, libclang (the Nordic libraries' bindings need it), [`probe-rs`](https://probe.rs), `openssl` and `python3`. On the gateway's computer: `cargo` and the libdbus development package, to build IoF from source.
- The network, the first time: `cargo` downloads the toolchain and the crates.

The steps run the server and the gateway on one computer, and the server serves plain HTTP on `127.0.0.1`. That is for this trial only: the [install guide](../../../docs/install.md) sets up a server for real devices.

## Licences

The radio's controller, `nrf-sdc`, and the layer under it, `nrf-mpsl`, link Nordic's binary libraries, under [Nordic's licence](https://github.com/nrfconnect/sdk-nrfxlib/blob/main/LICENSE). It lets you ship them in a product with source or binary, unmodified, and **only with a Nordic Semiconductor integrated circuit**; this sample builds for one, and a firmware that builds the transport for another chip does not link them. `cargo deny` reports them as having no licence expression, and does not refuse them. The rest of the sample, and the transport crate, are Apache-2.0 and MIT.

## 1. Build IoF

```sh
git clone https://github.com/noahdgrant/iof.git
cd iof
(cd server && cargo build --locked --release --bins)
(cd connectors/ble-gateway && cargo build --locked --release --features bluez)
```

Run the rest from the repository's root, in one shell, with these set:

```sh
export PATH="$PWD/server/target/release:$PATH"
export demo="$HOME/iof-embassy-ble-demo"
mkdir -p "$demo"
```

## 2. Make the signing key and start the server

IoF signs each flag set with this key, and the firmware holds its public half:

```sh
(umask 077 && openssl ecparam -name prime256v1 -genkey -noout -out "$demo/signing-key.pem")
openssl ec -in "$demo/signing-key.pem" -pubout -outform DER 2>/dev/null | tail -c 65 >"$demo/operator-key.bin"
cat >"$demo/iof.toml" <<END
listen = "127.0.0.1:8080"
database = "$demo/iof.db"
insecure_http = true
max_body_bytes = 65536
request_timeout_seconds = 30
database_wait_ms = 10000
rate_limit_requests = 600
rate_limit_window_seconds = 60

[signer]
kind = "file"
path = "$demo/signing-key.pem"
key_id = 1
END
export IOF_SERVER=http://127.0.0.1:8080
export IOF_KEY="$(iof-server init "$demo/iof.toml" me)"
iof-server serve "$demo/iof.toml" 2>"$demo/iof-server.log" &
```

Then make the flag the firmware declares, and a key for the gateway:

```sh
iof flag create new-led
iof flag set new-led off
iof key create ble connector
```

The last command prints the gateway's key, once. Keep it for step 4.

## 3. Build and flash the firmware

`IOF_OPERATOR_KEY` names the public key the firmware accepts flag sets from. The build stops without it.

```sh
(cd samples/embassy/ble &&
  rustup target add thumbv7em-none-eabihf &&
  IOF_OPERATOR_KEY="$demo/operator-key.bin" cargo run --release --locked)
```

`cargo run` builds, flashes through the board's J-Link and stays attached. The firmware logs nothing, so all it prints is probe-rs's warning that the firmware has no RTT; press Ctrl-C to go on in the same shell, and the board keeps running. The agent keeps its state in the last 32 KB of the chip's flash, from `0x78000`. A board that ran another IoF firmware there starts clean after `probe-rs erase --chip nRF52833_xxAA`; flash again afterwards.

## 4. Start the gateway

```sh
IOF_CONNECTOR_KEY=iof_connector_... connectors/ble-gateway/target/release/iof-ble-gateway \
  --bluez --iof-url "$IOF_SERVER" --attempts 5 --retry-ms 1000 --timeout-ms 10000 \
  --linger-ms 5000 --max-report-bytes 512 2>"$demo/gateway.log" &
```

The board advertises every second while no gateway is connected, so it has soon checked in. Its ID is the chip's unique ID, in hex:

```sh
iof device list
```

## 5. Turn the flag on

```sh
iof flag set new-led on
```

The green LED lights at the next contact. The firmware then confirms the flag, and its report comes back:

```sh
iof device show <the ID iof device list printed>
```

`new-led` shows `"state": "confirmed"` and `"pending": false`. Turn it off again with `iof flag set new-led off`, and the LED goes dark.

Pushing SW2 panics the firmware, which the next start counts as a crash. A crash reverts a flag that was read while on trial; this firmware confirms `new-led` as soon as the LED is lit, so the flag stays on. A flag a device reverted stays off on it until you retry it: `iof flag retry new-led --device <the ID>`.

Stop the gateway and the server with `kill %2 %1`.

## What to change for your product

| Where | What |
|---|---|
| [`.cargo/config.toml`](.cargo/config.toml) | Your flags, the limit on time without server contact and the agent's sizes. IoF has no default for them |
| [`src/main.rs`](src/main.rs) | The behaviour behind each flag, and when it is confirmed; how often the device advertises, and the sizes of the largest flag set and report; the controller's memory, which the build of the controller reports as too small by leaving the link out |
| [`src/platform.rs`](src/platform.rs) | The store's flash, the crash test and the retained memory |
| [`memory.x`](memory.x) | The flash and RAM of your chip, and the flash the store takes |

The radio's low-frequency clock is the chip's RC oscillator, which every board has; a board with a 32.768 kHz crystal sets `MPSL_CLOCK_LF_SRC_XTAL` and its accuracy in `main.rs` for a lower idle current. Flash writes go through the radio's scheduler, so they wait for a gap between radio events, and the platform waits for each with the radio's low-priority work done by hand, because the executor does not run meanwhile.
