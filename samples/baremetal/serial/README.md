# A bare metal firmware that turns an LED on from a flag

Firmware with no operating system for the STM32L476 Discovery kit that you can copy: it starts the IoF agent, checks in over the board's serial port through the [serial connector](../../../connectors/serial/README.md), and lights the green LED (LD5) while the flag `green-led` is on (IOF-146, IOF-148, IOF-150). Follow the steps and you turn the LED on with `iof`.

```mermaid
flowchart LR
    O[iof] --> S[iof-server]
    S <--> C[serial_connector.py]
    C <-->|USART2, the ST-Link's serial port| D[This firmware]
```

| File | What it is |
|---|---|
| [`src/main.c`](src/main.c) | The one main loop, the pins, the clock and the watchdog |
| [`flags/`](flags) | The firmware's flags, one file each |
| `src/operator_key.inc` | The public key the firmware accepts flag sets from |
| [`p256m_verify.c`](../../../agent/ports/chip/examples/p256m/src/p256m_verify.c) | The signature check, with SHA-256 and p256-m from Mbed TLS |
| [`agent/ports/baremetal`](../../../agent/ports/baremetal/README.md), `src/baremetal_serial.c` | The transport the main loop polls |
| [`agent/ports/chip/examples/stm32l476`](../../../agent/ports/chip/examples/stm32l476) | The chip struct, its flash store and the linker script, which this firmware uses unchanged |

[Run the agent with no operating system](../../../docs/bare-metal.md) says what the main loop must do and why.

## What you need

- The STM32L476 Discovery kit (32L476GDISCOVERY) and a USB-A to mini-B cable, plugged into its ST-Link port.
- A Linux computer with this repository, `cmake`, `ninja`, `arm-none-eabi-gcc` with its newlib, `openocd`, `openssl`, `python3`, and Rust through `rustup`. The first build downloads the libraries it needs.

The steps use one computer with the board plugged into it, and run from the repository's root. They have been run on the kit with the board and the connector on the Raspberry Pi of the [hardware tests](../../../docs/hardware-tests.md), which reached `iof-server` through `ssh -R`.

## 1. Start IoF

Build the server and the `iof` tool:

```sh
(cd server && cargo build --release --locked --bins)
export PATH="$PWD/server/target/release:$PATH"
```

Make a signing key and a configuration in a new folder. This server is for trying the example on one computer, over plain HTTP; the [install guide](../../../docs/install.md) sets up a real one.

```sh
mkdir -m 700 ~/iof-sample
(umask 077 && openssl ecparam -name prime256v1 -genkey -noout -out ~/iof-sample/signing-key.pem)
cat >~/iof-sample/iof.toml <<END
listen = "127.0.0.1:8080"
database = "$HOME/iof-sample/iof.db"
insecure_http = true
max_body_bytes = 65536
request_timeout_seconds = 30
database_wait_ms = 10000
rate_limit_requests = 600
rate_limit_window_seconds = 60

[signer]
kind = "file"
path = "$HOME/iof-sample/signing-key.pem"
key_id = 1
END
export IOF_SERVER=http://127.0.0.1:8080
export IOF_KEY="$(iof-server init ~/iof-sample/iof.toml alice)"
iof-server serve ~/iof-sample/iof.toml 2>~/iof-sample/server.log &
```

## 2. Give the firmware your public key

This replaces `src/operator_key.inc`, which holds the public half of IoF's published test key. A firmware that keeps that one accepts flag sets anyone can sign.

```sh
openssl ec -in ~/iof-sample/signing-key.pem -pubout -outform DER 2>/dev/null | tail -c 65 |
  od -An -v -tx1 | sed 's/\([0-9a-f][0-9a-f]\)/0x\1,/g' >samples/baremetal/serial/src/operator_key.inc
```

## 3. Build and flash

```sh
cmake -GNinja -S samples/baremetal/serial -B build-baremetal-serial \
  -DCMAKE_TOOLCHAIN_FILE="$PWD/agent/ports/chip/examples/stm32l476/toolchain.cmake"
cmake --build build-baremetal-serial
openocd -f board/stm32l4discovery.cfg -c 'reset_config srst_only srst_nogate connect_assert_srst' \
  -c 'init; reset halt; stm32l4x mass_erase 0; shutdown'
openocd -f board/stm32l4discovery.cfg -c 'program build-baremetal-serial/app.elf verify reset exit'
```

The first `openocd` command erases the whole chip, the agent's flag store with it. Do that when the board held other firmware, or when you start a new server: a device refuses a flag set older than the one it holds. To keep what the device holds, as in a firmware update, only program it.

For another Arm compiler, add `-DIOF_ARM_PREFIX=<prefix>`, such as `arm-zephyr-eabi-`.

## 4. Start the connector

Give it a connector key of its own, and the ST-Link's serial port, usually `/dev/ttyACM0`. Close any terminal on that port first: two readers split its bytes. Your user needs access to it, usually through the `dialout` group.

```sh
export IOF_CONNECTOR_KEY="$(iof key create serial connector |
  python3 -c 'import json, sys; print(json.load(sys.stdin)["key"])')"
connectors/serial/serial_connector.py --port /dev/ttyACM0 --baud 115200 \
  --iof-url "$IOF_SERVER" --retry-ms 1000 --retry-max-ms 60000 --timeout-ms 10000 \
  --max-payload-bytes 512 2>~/iof-sample/connector.log &
```

## 5. Turn the flag on

Create the flag with the name the firmware declares, then look for the device. Its ID is the chip's unique ID in hex, and it appears once it has checked in:

```sh
iof flag create green-led
iof device list
```

Turn the flag on:

```sh
iof flag set green-led on
```

Within a few seconds the green LED lights. The firmware confirms the flag once the lit LED's pin reads high, and the report says so. Put the device's ID in place of `<id>`:

```sh
iof device show <id>
```

In its `flags`, `green-led` has `"state": "confirmed"` and `"pending": false`.

Turn it off again with `iof flag set green-led off`, and the LED goes out. When you are done, `kill %1 %2` stops the server and the connector.

## When the LED stays off

| What you see | Look at |
|---|---|
| `iof device list` shows no device | The connector's log: the port, and that nothing else reads it. The firmware prints nothing, since the port carries frames |
| The device shows a refusal for its signature | The firmware was built with another public key: do steps 2 and 3 again |
| The device shows a refusal for an old set | It holds a set from an earlier server: erase the chip and program it again (step 3) |

## When you copy it

- Keep your own public key, and keep the signing key out of the firmware.
- The chip struct is for this chip. Fill in `struct iof_chip` for yours.
- The sizes, the limit on time without server contact and the check-in period are this example's choices, in [`CMakeLists.txt`](CMakeLists.txt) and `src/main.c`. Choose yours; the watchdog's period must be longer than your longest pass of the main loop.
- The serial link has no device authentication and no encryption, as the [serial connector](../../../connectors/serial/README.md) says.
