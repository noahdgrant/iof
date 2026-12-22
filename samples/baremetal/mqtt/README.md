# Bare metal sample over MQTT: a flag turned on from IoF

A firmware with no operating system that checks in with IoF over MQTT, and prints `status-led: on` while the flag `status-led` is on, as a device would light an LED (IOF-327). Copy it as the start of your own firmware.

It runs on Linux, as a program that is one main loop, so it needs no board. Its MQTT client is [coreMQTT](https://github.com/FreeRTOS/coreMQTT) 2.3.1, which speaks MQTT 3.1.1, over a plain socket. Its [pin](../../../agent/ports/chip/examples/coremqtt/coremqtt.cmake) and the [chip struct](../../../agent/ports/chip/examples/posix/src/chip_posix.c) for a computer are shared with the other MQTT samples. It talks to an MQTT broker, and the [MQTT connector](../../../connectors/mqtt/README.md) takes its check-ins from the broker to `iof-server`. The [bare metal guide](../../../docs/bare-metal.md#mqtt) says how to wire the same calls to a client on a device.

The checks build this sample and run it against Mosquitto, the connector and the server. **It has not been run on a board.**

## What you need

A Linux machine with `git`, `cmake` 3.16 or later, a C compiler, OpenSSL 3 with its headers (`libssl-dev` on Debian and Ubuntu), `python3`, `cargo` to build IoF from source, and `mosquitto`. The first build downloads coreMQTT and zcbor, each pinned by hash.

The steps run everything on one machine, on `127.0.0.1`, over plain HTTP and a broker with no TLS or password. That is for this trial only: the [install guide](../../../docs/install.md) sets up a server for real devices.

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
export demo="$HOME/iof-baremetal-mqtt-demo"
mkdir -p "$demo"
```

## 2. Make the signing key, and start the server and the broker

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
printf 'listener 1883 127.0.0.1\nallow_anonymous true\n' >"$demo/mosquitto.conf"
mosquitto -c "$demo/mosquitto.conf" 2>"$demo/mosquitto.log" &
```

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
  --broker 127.0.0.1:1883 --client-id iof-connector --keep-alive-s 30 \
  --max-packet-bytes 65536 --topic-root iof --iof-url "$IOF_SERVER" \
  --retry-ms 1000 --retry-max-ms 60000 --timeout-ms 10000 \
  2>"$demo/connector.log" &
```

## 4. Build and run the firmware

```sh
cmake -S samples/baremetal/mqtt -B "$demo/firmware" -DIOF_OPERATOR_KEY="$demo/operator-key.bin"
cmake --build "$demo/firmware"
"$demo/firmware/iof-baremetal-mqtt-sample" 127.0.0.1 1883 iof baremetal-1 \
  "$demo/state" "$demo/retained" >"$demo/sample.log" &
```

The build stops while the operator's key is unset. The program's arguments are the broker's host and port, the topic root, the device ID, the folder for the agent's records and the file that stands for the RAM a reset keeps. None has a default.

Within a few seconds it has checked in:

```sh
iof device list
```

## 5. Turn the flag on

```sh
iof flag set status-led on
```

The program checks in every 2 seconds, so `tail "$demo/sample.log"` soon ends in `status-led: on`. The firmware then confirms the flag, and its report comes back:

```sh
iof device show baremetal-1
```

`status-led` shows `"state": "confirmed"` and `"pending": false`. Turn it off again with `iof flag set status-led off`.

Stop the program, the connector, the broker and the server with `kill %4 %3 %2 %1`. To the agent, a program that was killed crashed, so its next start reverts a flag on trial that it read.

## What to change for your product

| Where | What |
|---|---|
| [`flags/`](flags) | Your flags, one file each |
| [`src/main.c`](src/main.c) | The behaviour behind each flag, and when it is confirmed; the firmware version, hardware revision and key ID; the check-in period; the MQTT client, its network, TLS and credentials; on a device, a millisecond count and a watchdog that the loop feeds |
| `iof_settings` in [`CMakeLists.txt`](CMakeLists.txt) | The agent's sizes, the tick interval and the limit on time without server contact. IoF has no default for them |
| [`chip_posix.c`](../../../agent/ports/chip/examples/posix/src/chip_posix.c) | The [chip struct](../../../agent/ports/chip/include/iof/chip.h), here for a computer: storage, retained memory, reset cause, watchdog and signature check, for your chip |
| [`iof/baremetal_mqtt.h`](../../../agent/ports/baremetal/include/iof/baremetal_mqtt.h) | The transport on your client: the calls your firmware makes |

`scripts/test-mqtt-sample.sh baremetal` runs the sample against Mosquitto, the server and the connector.
