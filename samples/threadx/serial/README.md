# ThreadX sample: an LED on a flag

Firmware for the STM32L476 Discovery kit on Eclipse ThreadX that checks in with IoF over its serial port and lights the green LED (LD5) while the flag `green-led` is on (IOF-146, IOF-147, IOF-150). Copy it to start a firmware of your own.

The board reaches IoF through the [serial connector](../../../connectors/serial/README.md), on the ST-Link's serial port, so one USB cable is all it needs.

| File | What it is |
|---|---|
| `src/main.c` | The application: starts the agent and the link, runs the LED, confirms the flag, feeds the watchdog |
| `flags/` | Its one flag, a file |
| `src/operator_key.inc` | The public key flag sets must be signed with |

The rest is used from where it is: the [ThreadX port](../../../agent/ports/threadx) with its [serial transport](../../../agent/ports/threadx/include/iof/threadx_serial.h), the STM32L476's [chip struct](../../../agent/ports/chip/examples/stm32l476) with its flag store and linker script, a signature check in software, [`p256m_verify.c`](../../../agent/ports/chip/examples/p256m/src/p256m_verify.c), and the agent core.

## What you need

- The STM32L476 Discovery kit (32L476GDISCOVERY), and a USB-A to mini-B cable in its ST-Link port.
- A Linux machine with the board plugged into it, with `git`, `cmake`, `ninja`, `arm-none-eabi-gcc` with newlib, `openocd`, `openssl`, `python3`, and a Rust toolchain from [rustup](https://rustup.rs).
- Access to the serial port, usually by being in the `dialout` group.

Run every command from the root of a checkout of this repository.

## 1. Start iof-server

This runs a server for a try on this machine only, in plain HTTP, on port 8080; if something else listens there, use another port everywhere below. For a real server, follow the [install guide](../../../docs/install.md).

```sh
(cd server && cargo build --release --locked --bins)
export PATH="$PWD/server/target/release:$PATH"
mkdir -m 700 iof-sample
(umask 077 && openssl ecparam -name prime256v1 -genkey -noout -out iof-sample/signing-key.pem)
cat >iof-sample/iof.toml <<END
listen = "127.0.0.1:8080"
database = "$PWD/iof-sample/iof.db"
insecure_http = true
max_body_bytes = 65536
request_timeout_seconds = 30
database_wait_ms = 10000
rate_limit_requests = 600
rate_limit_window_seconds = 60

[signer]
kind = "file"
path = "$PWD/iof-sample/signing-key.pem"
key_id = 1
END
export IOF_SERVER=http://127.0.0.1:8080
export IOF_KEY="$(iof-server init iof-sample/iof.toml alice)"
iof-server serve iof-sample/iof.toml 2>iof-sample/server.log &
```

Make the flag, which is off until you set it, and a key for the connector:

```sh
sleep 1
iof flag create green-led
iof key create serial connector
```

Keep the `key` the last command prints.

## 2. Build and flash the firmware

The firmware accepts only flag sets signed with the key in `src/operator_key.inc`. The one in the repository is IoF's test key, whose private half is published, so put your server's public key there:

```sh
openssl ec -in iof-sample/signing-key.pem -pubout -outform DER 2>/dev/null | tail -c 65 |
  od -An -v -tx1 | sed 's/\([0-9a-f][0-9a-f]\)/0x\1,/g' >samples/threadx/serial/src/operator_key.inc
```

Build it. ThreadX, ST's HAL, CMSIS, Mbed TLS and zcbor are downloaded, each pinned by its hash:

```sh
cmake -GNinja -S samples/threadx/serial -B build-threadx \
  -DCMAKE_TOOLCHAIN_FILE="$PWD/agent/ports/chip/examples/stm32l476/toolchain.cmake"
cmake --build build-threadx
```

Erase the board, so no flags an earlier firmware stored remain, then flash it:

```sh
openocd -f board/stm32l4discovery.cfg -c 'init; reset halt; stm32l4x mass_erase 0; shutdown'
openocd -f board/stm32l4discovery.cfg -c 'program build-threadx/app.elf verify reset exit'
```

## 3. Run the connector

In a second terminal, with the key from step 1. The ST-Link's serial port is usually `/dev/ttyACM0`; nothing else may have it open.

```sh
IOF_CONNECTOR_KEY=iof_connector_... connectors/serial/serial_connector.py \
  --port /dev/ttyACM0 --baud 115200 --iof-url http://127.0.0.1:8080 \
  --retry-ms 1000 --retry-max-ms 60000 --timeout-ms 10000 --max-payload-bytes 512
```

## 4. Turn the flag on

Back in the first terminal, the device has appeared under its chip's unique ID:

```sh
iof device list
iof flag set green-led on
```

Within a few seconds the green LED (LD5) lights. Then look at the device, with the `id` from the list:

```sh
iof device show <id>
```

`green-led` has `"state": "confirmed"` and `"pending": false`: the device applied the set, ran the new behaviour, confirmed it and reported back. Turn it off, and the LED goes dark:

```sh
iof flag set green-led off
```

When you are done, stop the connector and the server (`kill %1`), and put the repository's key back with `git checkout samples/threadx/serial/src/operator_key.inc`.

## If the LED stays dark

The serial port carries frames only, so the firmware prints nothing; IoF and the connector's output are where to look.

| What you see | Likely cause |
|---|---|
| `iof device list` is empty | The connector is on the wrong port, something else has the port open, or the board is not running the firmware |
| The device has a `refusal` | The firmware does not hold the server's public key: repeat step 2 |
| `green-led` has `"state": "reverted"` | The device reset by its watchdog while the flag was on trial. `iof flag retry green-led --device <id>` tries it again |

## With the board on a Raspberry Pi

On the rig of the [hardware tests](../../../docs/hardware-tests.md), `scripts/test-board-threadx.sh <pi>` does all of this and checks the LED's pin.

## Make it your own

- **Flags:** declare yours as files in `flags/`, and confirm each only once its behaviour has proved itself.
- **Settings:** `CMakeLists.txt` sets the flag set and report sizes, the threads' stacks, the received bytes that can wait and the limit on time without server contact, which is 3600 s here (IOF-32). `src/main.c` sets the check-in period, the watchdog's period and the thread priorities.
- **Another chip:** fill in a [chip struct](../../../agent/ports/chip/include/iof/chip.h) for it, with its own UART, clock and LED in `src/main.c`. The serial transport stays as it is.
- **A real fleet:** the serial link has no device authentication and no encryption.
