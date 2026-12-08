# NuttX sample: an LED on a flag

Firmware for the STM32L476 Discovery kit on [Apache NuttX](https://nuttx.apache.org) that checks in with IoF over its serial port and lights the green LED (LD5) while the flag `green-led` is on (IOF-146, IOF-152). Copy it to start a firmware of your own.

The board reaches IoF through the [serial example connector](../../../connectors/serial-example/README.md), on the ST-Link's serial port, so one USB cable is all it needs.

| File | What it is |
|---|---|
| `src/main.c` | The application, and the system's first program: starts the agent and the link, runs the LED, confirms the flag, feeds the watchdog |
| `src/app_flags.h` | Its one flag |
| `src/serial_link.[ch]` | The link to the connector over a serial device, on the [serial framing](../../../agent/examples/serial/README.md). It uses only POSIX, and `test/link_test.c` tests it on Linux |
| `src/operator_key.inc` | The public key flag sets must be signed with |
| `CMakeLists.txt`, `Kconfig` | The application as NuttX builds it, with the agent's settings |

The rest is used from where it is: the agent core, the [POSIX platform layer](../../../agent/ports/posix), which checks signatures with mbedTLS, and the [board glue](../../../agent/ports/nuttx/stm32l476vg-disco) for what NuttX lacks on this board. [`scripts/build-nuttx-sample.sh`](../../../scripts/build-nuttx-sample.sh) fetches NuttX and sets its configuration.

## What you need

- The STM32L476 Discovery kit (32L476GDISCOVERY), and a USB-A to mini-B cable in its ST-Link port.
- A Linux machine with the board plugged into it, with `git`, `cmake`, `ninja`, `make`, `arm-none-eabi-gcc` with newlib, `openocd`, `openssl`, `python3` with `pip`, and a Rust toolchain from [rustup](https://rustup.rs).
- Access to the serial port, usually by being in the `dialout` group.

Run every command from the root of a checkout of this repository.

## 1. Start iof-server

This runs a server for a try on this machine only, in plain HTTP, on port 8080; if something else listens there, use another port everywhere below. For a real server, follow the [install guide](../../../docs/install.md).

```sh
(cd server && cargo build --release --locked --bins)
export PATH="$PWD/server/target/release:$PATH"
mkdir -m 700 iof-try
(umask 077 && openssl ecparam -name prime256v1 -genkey -noout -out iof-try/signing-key.pem)
cat >iof-try/iof.toml <<END
listen = "127.0.0.1:8080"
database = "$PWD/iof-try/iof.db"
insecure_http = true
max_body_bytes = 65536
request_timeout_seconds = 30
rate_limit_requests = 600
rate_limit_window_seconds = 60

[signer]
kind = "file"
path = "$PWD/iof-try/signing-key.pem"
key_id = 1
END
export IOF_SERVER=http://127.0.0.1:8080
export IOF_KEY="$(iof-server init iof-try/iof.toml alice)"
iof-server serve iof-try/iof.toml 2>iof-try/server.log &
```

Make the flag, which is off until you set it, and a key for the connector:

```sh
sleep 1
iof flag new green-led
iof key new serial connector
```

Keep the `key` the last command prints.

## 2. Build and flash the firmware

The firmware accepts only flag sets signed with the key in `src/operator_key.inc`. The one in the repository is IoF's test key, whose private half is published, so put your server's public key there:

```sh
openssl ec -in iof-try/signing-key.pem -pubout -outform DER 2>/dev/null | tail -c 65 |
  od -An -v -tx1 | sed 's/\([0-9a-f][0-9a-f]\)/0x\1,/g' >samples/nuttx/serial/src/operator_key.inc
```

Build it. NuttX 13.1.1 and its apps are cloned into `build-nuttx`, and mbedTLS, littlefs and zcbor are downloaded:

```sh
scripts/build-nuttx-sample.sh build-nuttx
```

Erase the board, so no flags an earlier firmware stored remain, then flash it:

```sh
openocd -f board/stm32l4discovery.cfg -c 'init; reset halt; stm32l4x mass_erase 0; shutdown'
openocd -f board/stm32l4discovery.cfg -c 'program build-nuttx/build/nuttx verify reset exit'
```

## 3. Run the connector

In a second terminal, with the key from step 1. The ST-Link's serial port is usually `/dev/ttyACM0`; nothing else may have it open.

```sh
IOF_CONNECTOR_KEY=iof_connector_... connectors/serial-example/serial_connector.py \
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

When you are done, stop the connector and the server (`kill %1`), and put the repository's key back with `git checkout samples/nuttx/serial/src/operator_key.inc && rm -rf build-nuttx`.

## If the LED stays dark

The serial port carries frames only, so the firmware prints nothing; IoF and the connector's output are where to look.

| What you see | Likely cause |
|---|---|
| `iof device list` is empty | The connector is on the wrong port, something else has the port open, or the board is not running the firmware |
| The device has a `refusal` | The firmware does not hold the server's public key: repeat step 2 |
| `green-led` has `"state": "reverted"` | The device crashed or its watchdog reset it while the flag was on trial. `iof flag retry green-led --device <id>` tries it again |

## With the board on a Raspberry Pi

On the rig of the [hardware tests](../../../docs/hardware-tests.md), `scripts/test-board-nuttx-sample.sh <pi>` builds the sample with the repository's test key, flashes it, and checks the flag, IoF's record of it and the LED's pin.

## Make it your own

- **Flags:** declare yours in `src/app_flags.h`, and confirm each only once its behaviour has proved itself.
- **Settings:** `CMakeLists.txt` sets the flag set and report sizes and the limit on time without server contact, which is 3600 s here (IOF-32). `src/main.c` sets the check-in period, the watchdog's period and the serial device.
- **Reports:** the link sends each as soon as it waits. To send them on a policy of your own (IOF-101), change `send_due` in `src/serial_link.c`.
- **Shutting down:** a firmware that restarts itself on purpose calls `iof_posix_shutdown` first, so that the next start takes it for no crash (IOF-154).
- **Another board:** `src/serial_link.c` stays as it is. Give the agent that board's reset cause, retained memory and storage, as the [POSIX platform layer](../../../agent/ports/posix/include/iof/posix_port.h) asks, with its own LED and watchdog in `src/main.c` and its own configuration.
- **A real fleet:** the serial link has no device authentication and no encryption.
