# Embassy sample over MQTT: an LED turned on from IoF

A Rust firmware on Embassy for the STM32L476 Discovery kit that checks in with IoF over MQTT and lights the green LED (LD5) while the flag `new-led` is on (IOF-328). Copy it as the start of your own firmware.

The board's user USB port is an Ethernet adapter (CDC-NCM) on your computer, and the firmware reaches an MQTT broker there with [`embassy-net`](https://crates.io/crates/embassy-net) and [rust-mqtt](https://github.com/obabec/rust-mqtt), on MQTT 5. The [MQTT connector](../../../connectors/mqtt/README.md) takes its check-ins from the broker to `iof-server`. The firmware uses the [Rust bindings](../../../agent/rust/README.md), the [Rust MQTT transport](../../../agent/rust/mqtt-link/src/lib.rs) and the platform of the [serial sample](../serial/README.md).

The checks build this sample, and run its [MQTT session](src/session.rs) on a computer against Mosquitto, the connector and the server.

## What you need

- The STM32L476 Discovery kit (32L476GDISCOVERY), with both of its USB ports plugged into a Linux machine: the ST-Link port powers and flashes it, and the user port (USB OTG) carries the network.
- On that machine: `git`, Rust through [`rustup`](https://rustup.rs), `arm-none-eabi-gcc` with newlib, `openocd` (or [`probe-rs`](https://probe.rs)), `openssl`, `python3`, `mosquitto`, and NetworkManager (`nmcli`).
- The network, the first time: `cargo` downloads the toolchain and the crates.

The steps run everything on one machine, over plain HTTP and a broker with no TLS or password. That is for this trial only: the [install guide](../../../docs/install.md) sets up a server for real devices.

## 1. Build IoF

```sh
git clone https://github.com/noahdgrant/iof.git
cd iof
(cd server && cargo build --locked --release --bins)
(cd connectors/mqtt && cargo build --locked --release --bin iof-mqtt-connector)
```

Run the rest from the repository's root, in one shell, with these set:

```sh
export PATH="$PWD/server/target/release:$PATH"
export demo="$HOME/iof-embassy-mqtt-demo"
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

Then make the flag the firmware declares, and a key for the connector:

```sh
iof flag create new-led
iof flag set new-led off
iof key create mqtt connector
```

The last command prints the connector's key, once. Keep it for step 5.

## 3. Build and flash the firmware

Three variables have no default, and the build stops without each:

| Variable | What it is |
|---|---|
| `IOF_OPERATOR_KEY` | The file with the public key the firmware accepts flag sets from |
| `IOF_BROKER` | The broker's IPv4 address and port. In these steps, `10.42.0.1:1883`, the address NetworkManager gives your computer on the board's network |
| `IOF_TOPIC_ROOT` | The topic levels every device's topics are under, the connector's `--topic-root` |

```sh
(cd samples/embassy/mqtt &&
  rustup target add thumbv7em-none-eabihf &&
  IOF_OPERATOR_KEY="$demo/operator-key.bin" IOF_BROKER=10.42.0.1:1883 IOF_TOPIC_ROOT=iof \
    cargo build --release --locked)
openocd -f board/stm32l4discovery.cfg \
  -c "program samples/embassy/mqtt/target/thumbv7em-none-eabihf/release/iof-sample-embassy-mqtt verify reset exit"
```

With `probe-rs`, `cargo run --release` in the sample's folder, with the three set, builds, flashes and stays attached.

The agent keeps its state in the last 64 KB of the chip's flash, from `0x080F0000`. A board that ran another IoF firmware there starts clean after `openocd -f board/stm32l4discovery.cfg -c 'init; reset halt; stm32l4x mass_erase 0; shutdown'`, which erases all of the flash; flash again afterwards.

## 4. Give the board a network, and start the broker

The board takes its address by DHCP. `ip link` shows the interface its user port made, named like `enx0a1b2c3d4e5f`. Share your computer's network on it, which serves DHCP there, then start a broker on that address:

```sh
nmcli connection add type ethernet ifname enx... con-name iof-board ipv4.method shared ipv6.method disabled
nmcli connection up iof-board
printf 'listener 1883 10.42.0.1\nallow_anonymous true\n' >"$demo/mosquitto.conf"
mosquitto -c "$demo/mosquitto.conf" 2>"$demo/mosquitto.log" &
```

`ip addr show enx...` shows your computer's address there. When it is not `10.42.0.1`, use it in the broker's configuration and the next step, and build and flash again with it in `IOF_BROKER`.

A computer without NetworkManager, such as a Raspberry Pi on Raspberry Pi OS 11, which runs `dhcpcd`, names the interface `usb0` and gives it no address the board can use. There, give it the address yourself and serve DHCP on it with `dnsmasq` (`sudo apt install dnsmasq-base`), in place of the two `nmcli` commands:

```sh
sudo dhcpcd -x usb0 && sleep 3
sudo ip addr add 10.42.0.1/24 dev usb0
sudo dnsmasq --conf-file=/dev/null --keep-in-foreground --port=0 --interface=usb0 --bind-dynamic \
  --dhcp-range=10.42.0.10,10.42.0.20,255.255.255.0,1h --dhcp-option=3 --dhcp-option=6 &
```

`dhcpcd -x` stops `dhcpcd` taking the interface, and the wait lets it finish before the address is added. The board's USB link starts again with each reset or flash, and the interface with it, so add the address again after each. Debian puts `mosquitto` in `/usr/sbin`, which may not be on your `PATH`. Instead of `nmcli connection delete`, end `dnsmasq` and give the interface back with `sudo dhcpcd -n usb0`.

A firewall on your computer must let DHCP and port 1883 in on that interface. The broker takes anyone on it, which is only the board.

## 5. Start the connector

```sh
IOF_CONNECTOR_KEY=iof_connector_... connectors/mqtt/target/release/iof-mqtt-connector \
  --broker 10.42.0.1:1883 --client-id iof-connector --keep-alive-s 30 \
  --max-packet-bytes 65536 --topic-root iof --iof-url "$IOF_SERVER" \
  --retry-ms 1000 --retry-max-ms 60000 --timeout-ms 10000 \
  2>"$demo/connector.log" &
```

Within a few seconds the board has checked in. Its ID is the chip's unique ID:

```sh
iof device list
```

## 6. Turn the flag on

```sh
iof flag set new-led on
```

The board checks in every 5 seconds, so the green LED lights within that. The firmware then confirms the flag, and its report comes back:

```sh
iof device show <the ID iof device list printed>
```

`new-led` shows `"state": "confirmed"` and `"pending": false`. Turn it off again with `iof flag set new-led off`, and the LED goes dark.

Pushing the joystick's centre panics the firmware, which the next start counts as a crash.

Stop the connector, the broker and the server with `kill %3 %2 %1`, and drop the network with `nmcli connection delete iof-board`.

## What to change for your product

| Where | What |
|---|---|
| [`.cargo/config.toml`](.cargo/config.toml) | Your flags, the limit on time without server contact and the agent's sizes. IoF has no default for them |
| [`src/main.rs`](src/main.rs) | The behaviour behind each flag, and when it is confirmed; the firmware version, hardware revision, device ID and key ID; the check-in period, the report retry, the broker's time to answer and the largest report; the network, its USB IDs, and TLS and credentials for your broker; the clock, pins and watchdog |
| [`src/session.rs`](src/session.rs) | The MQTT client's calls into the transport: what another client replaces |
| [`platform.rs`](../serial/src/platform.rs) | Storage, retained memory, reset cause and the signature check, for your chip |
| [`memory.x`](../serial/memory.x) | Your chip's memory, less what the store takes |
