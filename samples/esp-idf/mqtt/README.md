# ESP-IDF sample over MQTT: an LED turned on from IoF

An ESP-IDF firmware for the ESP32 that checks in with IoF over MQTT, and lights an LED while the flag `status-led` is on (IOF-324). Copy it as the start of your own firmware.

The board joins your Wi-Fi network and talks to an MQTT broker. The [MQTT connector](../../../connectors/mqtt/README.md) takes its check-ins from the broker to `iof-server`.

The checks build this sample and run it on QEMU for the ESP32, over QEMU's emulated Ethernet, against Mosquitto, the connector and the server. QEMU emulates neither the LED nor Wi-Fi. These steps have been run on an ESP32-WROOM-32 board with ESP-IDF 5.4.2: the flag went from off to confirmed and back, and the console printed each change.

## What you need

- An ESP32 board on a USB port of a Linux machine. The sample lights the LED on GPIO 2, where many development boards have one. For another pin, change `CONFIG_SAMPLE_LED_GPIO` in [`sdkconfig.defaults`](sdkconfig.defaults), or set it to -1 and read the console. Your user needs access to the port, here `/dev/ttyUSB0`, on most systems through the `dialout` group.
- A Wi-Fi network the board and that machine are both on. The sample talks to the broker without TLS or a password, so use a network you trust, for this trial only.
- [ESP-IDF](https://docs.espressif.com/projects/esp-idf/en/v5.4.2/esp32/get-started/linux-macos-setup.html) 5.3 or later, installed for the `esp32` and exported in your shell (`. $HOME/esp/esp-idf/export.sh`). The sample has not been built on ESP-IDF 6.
- On that machine: `git`, `openssl`, `python3`, `cargo` to build IoF from source, and `mosquitto`.
- The network, the first time: the build downloads zcbor, pinned by hash.

## 1. Build IoF

```sh
git clone https://github.com/noahdgrant/iof.git
cd iof
(cd server && cargo build --locked --release --bins)
(cd connectors/mqtt && cargo build --locked --release --bin iof-mqtt-connector)
```

Run the rest from the repository's root, in one shell, with these set. `HOST` is this machine's address on your network:

```sh
export PATH="$PWD/server/target/release:$PATH"
export demo="$HOME/iof-esp-idf-mqtt-demo"
export HOST=192.168.1.10
mkdir -p "$demo"
```

## 2. Make the signing key, and start the server and the broker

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
database_wait_ms = 10000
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
printf 'listener 1883 %s\nallow_anonymous true\n' "$HOST" >"$demo/mosquitto.conf"
mosquitto -c "$demo/mosquitto.conf" 2>"$demo/mosquitto.log" &
```

That broker lets anyone on your network publish to any topic. The device still takes only flag sets your key signed.

Then make the flag the firmware declares, and a key for the connector:

```sh
iof flag create status-led
iof flag set status-led off
iof key create mqtt connector
```

The last command prints the connector's key, once. Keep it for the next step.

## 3. Start the connector

```sh
IOF_CONNECTOR_KEY=iof_connector_... connectors/mqtt/target/release/iof-mqtt-connector \
  --broker "$HOST:1883" --client-id iof-connector --keep-alive-s 30 \
  --max-packet-bytes 65536 --topic-root iof --iof-url "$IOF_SERVER" \
  --retry-ms 1000 --retry-max-ms 60000 --timeout-ms 10000 \
  2>"$demo/connector.log" &
```

## 4. Build and flash the firmware

Give the broker and your Wi-Fi network in a settings file of your own, outside the repository:

```sh
cat >"$demo/sdkconfig.network" <<EOF
CONFIG_SAMPLE_BROKER_URI="mqtt://$HOST:1883"
CONFIG_SAMPLE_WIFI_SSID="your network"
CONFIG_SAMPLE_WIFI_PASSWORD="its password"
EOF
idf.py -C samples/esp-idf/mqtt -B "$demo/firmware" \
  -D SDKCONFIG="$demo/firmware/sdkconfig" -D IDF_TARGET=esp32 \
  -D SDKCONFIG_DEFAULTS="sdkconfig.defaults;$demo/sdkconfig.network" \
  -D IOF_OPERATOR_KEY="$demo/operator-key.bin" \
  -p /dev/ttyUSB0 build flash monitor
```

The build stops while the broker, or the Wi-Fi network's name or password, is unset. Ctrl+] closes the monitor.

The client starts before the board has joined the network, so the console shows `Host is unreachable` and `mqtt_client: Error transport connect` once at boot. That is expected: the client connects at its next try, once the board has an address.

Within a few seconds of joining the network the board has checked in. From a second shell with step 1's `PATH` and the same `IOF_SERVER` and `IOF_KEY`, list it. Its ID is the chip's factory MAC address:

```sh
iof device list
```

## 5. Turn the flag on

```sh
iof flag set status-led on
```

The board checks in every 5 seconds, so the LED lights within that, and the console prints `status-led: on`. The firmware then confirms the flag, and its report comes back:

```sh
iof device show <the ID iof device list printed>
```

`status-led` shows `"state": "confirmed"` and `"pending": false`. Turn it off again with `iof flag set status-led off`.

Stop the connector, the broker and the server with `kill %3 %2 %1` in the first shell.

## What to change for your product

| Where | What |
|---|---|
| [`flags/`](flags) | Your flags, one file each |
| [`main/main.c`](main/main.c) | The behaviour behind each flag, and when it is confirmed; the device ID, firmware version, hardware revision and key ID; the check-in period; the MQTT client, its TLS and credentials, and how it joins the network |
| [`sdkconfig.defaults`](sdkconfig.defaults) | The agent's sizes, the limit on time without server contact (IoF has no default for them), the topic root, the LED and the watchdog |
| `EXTRA_COMPONENT_DIRS` in [`CMakeLists.txt`](CMakeLists.txt) | The path to your checkout of IoF, once the sample is outside it |
| [`iof/esp_idf.h`](../../../agent/ports/esp-idf/iof/include/iof/esp_idf.h) | The storage, reset reason and signature check come from ESP-IDF; replace any of them there |
| [`iof/esp_idf_mqtt.h`](../../../agent/ports/esp-idf/iof/include/iof/esp_idf_mqtt.h) | The transport on your client: the calls your firmware makes |

`scripts/test-esp-idf-sample.sh` runs the sample on QEMU against Mosquitto, the server and the connector.
