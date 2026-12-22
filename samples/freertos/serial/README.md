# FreeRTOS sample: an LED turned on from IoF

A FreeRTOS firmware for the STM32L476 Discovery kit that checks in with IoF over a serial link and lights the green LED (LD5) while the flag `status-led` is on (IOF-60, IOF-146, IOF-150). Copy it as the start of your own firmware.

The board talks over its ST-Link's USB serial port (USART2) to the [serial connector](../../../connectors/serial/README.md), which talks to `iof-server`.

## What you need

- The STM32L476 Discovery kit (32L476GDISCOVERY), with its ST-Link USB port (mini-B) plugged into a Linux machine. Close any terminal open on its serial port, `/dev/ttyACM0`: two readers split its bytes. Your user needs access to that port, on most systems through the `dialout` group.
- On that machine: `git`, `cmake` 3.16 or later, `ninja`, `arm-none-eabi-gcc` with newlib, `openocd`, `openssl`, `python3`, and `cargo` to build IoF from source.
- The network, the first time: the build downloads the FreeRTOS kernel, ST's HAL, Arm's CMSIS core, zcbor and Mbed TLS, each pinned by hash.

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
export demo="$HOME/iof-freertos-demo"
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
cmake -GNinja -S samples/freertos/serial -B "$demo/firmware" \
  -DCMAKE_TOOLCHAIN_FILE="$PWD/agent/ports/chip/examples/stm32l476/toolchain.cmake" \
  -DIOF_OPERATOR_KEY="$demo/operator-key.bin"
cmake --build "$demo/firmware"
openocd -f board/stm32l4discovery.cfg -c "program $demo/firmware/sample.elf verify reset exit"
```

The agent keeps its state in the last 64 KB of the chip's flash, from `0x080F0000`. A board that ran another IoF firmware there starts clean after `openocd -f board/stm32l4discovery.cfg -c 'init; reset halt; stm32l4x mass_erase 0; shutdown'`, which erases all of the flash; flash again afterwards.

## 4. Start the connector

```sh
IOF_CONNECTOR_KEY=iof_connector_... connectors/serial/serial_connector.py \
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
iof flag set status-led on
```

The board checks in every 5 seconds, so the green LED lights within that. The firmware then confirms the flag, and its report comes back:

```sh
iof device show <the ID iof device list printed>
```

`status-led` shows `"state": "confirmed"` and `"pending": false`. Turn it off again with `iof flag set status-led off`, and the LED goes dark.

Stop the connector and the server with `kill %2 %1`.

## What to change for your product

| Where | What |
|---|---|
| [`flags/`](flags) | Your flags, one file each |
| [`src/main.c`](src/main.c) | The behaviour behind each flag, and when it is confirmed; the device ID, firmware version, hardware revision and key ID; the check-in period, ACK timeout, watchdog period and report retry |
| `iof_settings` in [`CMakeLists.txt`](CMakeLists.txt) | The agent's sizes, the stacks and the limit on time without server contact. IoF has no default for them |
| [`p256m_verify.c`](../../../agent/ports/chip/examples/p256m/src/p256m_verify.c) | The signature check, in software here. A chip with an accelerator uses it |
| [`chip_stm32l476.c`](../../../agent/ports/chip/examples/stm32l476/src/chip_stm32l476.c) | The [chip struct](../../../agent/ports/chip/include/iof/chip.h): storage, retained memory, reset cause and watchdog, for your chip |
| [`iof/freertos_serial.h`](../../../agent/ports/freertos-common/include/iof/freertos_serial.h) | The transport over the serial link. For another link, write one on [`iof/freertos_task.h`](../../../agent/ports/freertos-common/include/iof/freertos_task.h) ([custom protocol guide](../../../docs/custom-protocol.md)) |

The checks build this sample on every change, and `scripts/test-board-freertos.sh` runs it on the board of the [hardware tests](../../../docs/hardware-tests.md).
