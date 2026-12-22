# ESP-IDF sample: an LED turned on from IoF

An ESP-IDF firmware for the ESP32 that checks in with IoF over a serial link, and lights an LED while the flag `status-led` is on (IOF-61, IOF-146). Copy it as the start of your own firmware.

The board talks over its USB serial port (UART0) to the [serial connector](../../../connectors/serial/README.md), which talks to `iof-server`. It needs no Wi-Fi.

The checks build this sample and run it on QEMU for the ESP32, which does not emulate the LED. **These steps have not been run on a real board yet.**

## What you need

- An ESP32 board with its USB serial port plugged into a Linux machine. The sample lights the LED on GPIO 2, where many development boards have one. For another pin, change `CONFIG_SAMPLE_LED_GPIO` in [`sdkconfig.defaults`](sdkconfig.defaults); for a board with no LED, see [below](#a-board-with-no-led). Your user needs access to the port, here `/dev/ttyUSB0`, on most systems through the `dialout` group.
- [ESP-IDF](https://docs.espressif.com/projects/esp-idf/en/v5.4.2/esp32/get-started/linux-macos-setup.html) 5.3 or later, installed for the `esp32` and exported in your shell (`. $HOME/esp/esp-idf/export.sh`).
- On that machine: `git`, `openssl`, `python3`, and `cargo` to build IoF from source.
- The network, the first time: the build downloads zcbor, pinned by hash.

The steps run everything on one machine, and the server serves plain HTTP on `127.0.0.1`. That is for this trial only: the [install guide](../../../docs/install.md) sets up a server for real devices.

## 1. Build IoF

```sh
git clone https://github.com/noahdgrant/iof.git
cd iof
(cd server && cargo build --locked --release --bins)
```

Run the rest from the repository's root, in one shell, with these set:

```sh
export PATH="$PWD/server/target/release:$PATH"
export demo="$HOME/iof-esp-idf-demo"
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
```

Then make the flag the firmware declares, and a key for the connector:

```sh
iof flag create status-led
iof flag set status-led off
iof key create serial connector
```

The last command prints the connector's key, once. Keep it for step 4.

## 3. Build and flash the firmware

```sh
idf.py -C samples/esp-idf/serial -B "$demo/firmware" \
  -D SDKCONFIG="$demo/firmware/sdkconfig" -D IDF_TARGET=esp32 \
  -D IOF_OPERATOR_KEY="$demo/operator-key.bin" \
  -p /dev/ttyUSB0 build flash
```

The agent keeps its state in the `iof` namespace of the default NVS partition. A board that ran another IoF firmware starts clean after `esptool.py -p /dev/ttyUSB0 erase_flash`; flash again afterwards.

## 4. Start the connector

Close any terminal or `idf.py monitor` open on the port first: two readers split its bytes.

```sh
IOF_CONNECTOR_KEY=iof_connector_... connectors/serial/serial_connector.py \
  --port /dev/ttyUSB0 --baud 115200 --iof-url "$IOF_SERVER" \
  --retry-ms 1000 --retry-max-ms 60000 --timeout-ms 10000 --max-payload-bytes 512 \
  2>"$demo/connector.log" &
```

Within a few seconds the board has checked in. Its ID is the chip's factory MAC address:

```sh
iof device list
```

## 5. Turn the flag on

```sh
iof flag set status-led on
```

The board checks in every 5 seconds, so the LED lights within that. The firmware then confirms the flag, and its report comes back:

```sh
iof device show <the ID iof device list printed>
```

`status-led` shows `"state": "confirmed"` and `"pending": false`. Turn it off again with `iof flag set status-led off`, and the LED goes dark.

Stop the connector and the server with `kill %2 %1`.

## A board with no LED

The firmware also prints `status-led: on` and `status-led: off`. To read that, the console stays on the USB serial port and the link moves to UART2, with [`sdkconfig.console`](sdkconfig.console). Wire a second, 3.3 V USB serial adapter: its RX to GPIO 17, its TX to GPIO 16, and ground to ground. On a module that uses those pins for PSRAM, such as the ESP32-WROVER, change them in that file.

In step 3, run this instead, which builds in a folder of its own:

```sh
idf.py -C samples/esp-idf/serial -B "$demo/console" \
  -D SDKCONFIG="$demo/console/sdkconfig" -D IDF_TARGET=esp32 \
  -D SDKCONFIG_DEFAULTS="sdkconfig.defaults;sdkconfig.console" \
  -D IOF_OPERATOR_KEY="$demo/operator-key.bin" \
  -p /dev/ttyUSB0 build flash
```

In step 4, in the same shell, give the connector the adapter's port, such as `--port /dev/ttyUSB1`.

Then watch the console from a second shell, which has none of the first one's settings. Run this there from the repository's root, and leave it open through step 5:

```sh
. $HOME/esp/esp-idf/export.sh
idf.py -C samples/esp-idf/serial -B "$HOME/iof-esp-idf-demo/console" -p /dev/ttyUSB0 monitor
```

Where step 5 speaks of the LED, the console prints `status-led: on` and `status-led: off`. Ctrl+] closes the monitor.

## What to change for your product

| Where | What |
|---|---|
| [`flags/`](flags) | Your flags, one file each |
| [`main/main.c`](main/main.c) | The behaviour behind each flag, and when it is confirmed; the device ID, firmware version, hardware revision and key ID; the check-in period, ACK timeout, report retry and link rate |
| [`sdkconfig.defaults`](sdkconfig.defaults) | The agent's sizes, the limit on time without server contact (IoF has no default for them), the LED, the link's UART and the watchdog |
| `EXTRA_COMPONENT_DIRS` in [`CMakeLists.txt`](CMakeLists.txt) | The path to your checkout of IoF, once the sample is outside it |
| [`iof/esp_idf.h`](../../../agent/ports/esp-idf/iof/include/iof/esp_idf.h) | The storage, reset reason and signature check come from ESP-IDF; replace any of them there |
| [`iof/freertos_serial.h`](../../../agent/ports/freertos-common/include/iof/freertos_serial.h) | The transport over the serial link. For another link, such as one over Wi-Fi, write one on [`iof/freertos_task.h`](../../../agent/ports/freertos-common/include/iof/freertos_task.h) ([custom protocol guide](../../../docs/custom-protocol.md)) |

`scripts/test-esp-idf-sample.sh` runs the sample on QEMU against the server and the connector.
