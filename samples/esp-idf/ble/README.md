# ESP-IDF BLE sample: an LED turned on from IoF

An ESP-IDF firmware for the ESP32 that checks in with IoF over BLE, through a gateway, and lights an LED while the flag `status-led` is on (IOF-329). Copy it as the start of your own firmware. It needs no Wi-Fi.

The checks build this sample and do not run it: QEMU emulates no radio. These steps have been run on an ESP32-WROOM-32 board with ESP-IDF 5.4.2 and a laptop's Bluetooth adapter as the gateway: the flag went from off to confirmed and back, and the console printed each change.

## What you need

- An ESP32 board with its USB serial port plugged into a machine that can flash it. The sample lights the LED on GPIO 2, where many development boards have one. For another pin, change `CONFIG_SAMPLE_LED_GPIO` in [`sdkconfig.defaults`](sdkconfig.defaults), or set it to -1 for a board with none. The firmware also prints `status-led: on` and `status-led: off` on the console.
- [ESP-IDF](https://docs.espressif.com/projects/esp-idf/en/v5.4.2/esp32/get-started/linux-macos-setup.html) 5.3 or later, installed for the `esp32` and exported in your shell (`. $HOME/esp/esp-idf/export.sh`).
- A gateway in radio range: a Linux computer with a Bluetooth adapter and BlueZ, for the [BLE gateway](../../../connectors/ble-gateway/README.md), or one of the [BLE design](../../../design/ble.md)'s others.
- On that computer: `git`, `openssl`, `cargo` and the libdbus development package, to build IoF from source.
- The network, the first time: the build downloads zcbor, pinned by hash.

The steps run the server and the gateway on one computer, and the server serves plain HTTP on `127.0.0.1`. That is for this trial only: the [install guide](../../../docs/install.md) sets up a server for real devices.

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
export demo="$HOME/iof-esp-idf-ble-demo"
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
iof flag create status-led
iof flag set status-led off
iof key create ble connector
```

The last command prints the gateway's key, once. Keep it for step 4.

## 3. Build and flash the firmware

```sh
idf.py -C samples/esp-idf/ble -B "$demo/firmware" \
  -D SDKCONFIG="$demo/firmware/sdkconfig" -D IDF_TARGET=esp32 \
  -D IOF_OPERATOR_KEY="$demo/operator-key.bin" \
  -p /dev/ttyUSB0 build flash
```

The agent keeps its state in the `iof` namespace of the default NVS partition. A board that ran another IoF firmware starts clean after `esptool.py -p /dev/ttyUSB0 erase_flash`; flash again afterwards.

## 4. Start the gateway

```sh
IOF_CONNECTOR_KEY=iof_connector_... connectors/ble-gateway/target/release/iof-ble-gateway \
  --bluez --iof-url "$IOF_SERVER" --attempts 5 --retry-ms 1000 --timeout-ms 10000 \
  --linger-ms 5000 --max-report-bytes 512 2>"$demo/gateway.log" &
```

The board advertises every 5 seconds while no gateway is connected, so it has soon checked in. Its ID is the chip's factory MAC address:

```sh
iof device list
```

## 5. Turn the flag on

```sh
iof flag set status-led on
```

The LED lights at the next contact. The firmware then confirms the flag, and its report comes back:

```sh
iof device show <the ID iof device list printed>
```

`status-led` shows `"state": "confirmed"` and `"pending": false`. Turn it off again with `iof flag set status-led off`, and the LED goes dark.

Stop the gateway and the server with `kill %2 %1`.

## What to change for your product

| Where | What |
|---|---|
| [`flags/`](flags) | Your flags, one file each |
| [`main/main.c`](main/main.c) | The behaviour behind each flag, and when it is confirmed; the device ID, firmware version, hardware revision and key ID; how often the device advertises and retries a report |
| [`sdkconfig.defaults`](sdkconfig.defaults) | The agent's sizes, the limit on time without server contact (IoF has no default for them), the LED and the watchdog. Add `CONFIG_IOF_BLE_REQUIRE_ENCRYPTION=y` to require an encrypted link, and set NimBLE's security in `main.c` to suit |
| `EXTRA_COMPONENT_DIRS` in [`CMakeLists.txt`](CMakeLists.txt) | The path to your checkout of IoF, once the sample is outside it |
| [`iof/esp_idf_ble.h`](../../../agent/ports/esp-idf/iof/include/iof/esp_idf_ble.h) | What the transport asks of the application |
