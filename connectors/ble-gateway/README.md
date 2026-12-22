# BLE gateway

An IoF connector, in Rust, for devices that reach IoF over Bluetooth Low Energy. The gateway is the device server and the connector in one program: it finds devices that advertise IoF's GATT service, connects to each, calls IoF's check-in call for what the device sends, as "Connector interface" in the [protocol design](../../design/protocol.md) says, and writes IoF's answer back. The [BLE design](../../design/ble.md) gives the service, the chunks and the contact. It shows that a device protocol with no IP needs no change to IoF or to the connector interface (IOF-82), and the agent's side, in [`agent/ports/zephyr/src/ble.c`](../../agent/ports/zephyr/src/ble.c), needs no change to the agent's core (IOF-83). ESP-IDF's is [`agent/ports/esp-idf/iof/src/esp_idf_ble.c`](../../agent/ports/esp-idf/iof/src/esp_idf_ble.c).

The program reaches the radio in one of three ways:

| Radio | Option | What it is |
|---|---|---|
| BlueZ | `--bluez` | This computer's Bluetooth adapter, through BlueZ over D-Bus. Needs a build with `--features bluez`, which links libdbus, and `bluetoothd` running |
| A Zephyr board over TCP | `--board-tcp HOST:PORT` | The [Zephyr gateway](zephyr-radio/README.md)'s frames over a socket, as the end-to-end test and a board behind a serial-to-TCP bridge use them |
| A Zephyr board over a serial device | `--board-file PATH` | The same frames over a UART. Set the device raw, at the board's speed, first: the gateway does not |

A phone is the third kind of gateway in the design, with [its own library](../ble-android/README.md).

## Run it

```sh
cargo build --release --features bluez
IOF_CONNECTOR_KEY=iof_connector_... target/release/iof-ble-gateway --bluez \
  --iof-url https://iof.example --attempts 5 --retry-ms 1000 --timeout-ms 10000 \
  --linger-ms 5000 --max-report-bytes 65536
```

| Option | Meaning |
|---|---|
| `--iof-url URL` | IoF's base URL, `http` or `https` with no query or fragment; the gateway calls `POST {URL}/connector/v1/devices/{device_id}/check-ins` |
| `--attempts N` | How many times to make one check-in call before giving up on it. A report it gives up on stays pending on the device, which sends it again at its next contact |
| `--retry-ms N` | How long to wait before calling IoF again after 429, 5xx or no answer. Each wait doubles, and is never shorter than the answer's `Retry-After`. With BlueZ it is also the wait before connecting again to a device that refused |
| `--timeout-ms N` | How long to wait for IoF to answer one call |
| `--linger-ms N` | How long to keep a connection open for the device's next message once the last was answered. The device sends a report it has just made on the open connection |
| `--max-report-bytes N` | The largest report to take from a device. A longer one is dropped, and the device sends it again |
| `--board-timeout-ms N` | With a board: how long to wait for it to say a write reached the device |

The connector key comes from the `IOF_CONNECTOR_KEY` environment variable, so it is not in the process list; a key with a space, a control character or a non-ASCII character exits 2 without printing the key. Every option is required, because each depends on the fleet. It logs to stderr and runs until interrupted.

## Fields

A device says only its ID and its report over BLE, so on its own the gateway cannot find out any of the device's fields, and its calls leave `fields` out. To send what your systems know about a device, such as the site the gateway is at, write `device_fields` in `src/fields.rs`, or, using the crate as a library, give your own function as `Settings::fields` with `DeviceFields::new`. It takes the device ID and returns `Some` map of field name to text, or `None`, and the gateway calls it before each call to IoF for the device, each attempt included. Until you write it, it returns `None`. It may block, since it runs on a blocking thread of Tokio's, and one that panics is taken as `None`. Return every value you know each time, since IoF replaces what it had with them and an empty one clears them. When you can't find them out, such as when your database is down, return none, and the call leaves `fields` out, so the device keeps the values it has. The [connector guide](../../docs/connector.md) says what IoF takes, and the [lookup design](../../design/lookup.md#from-the-connector) why.

## What it does and does not keep

It keeps nothing between connections. The device holds its report until the gateway says Delivered, so a dropped link, a gateway that restarts and an IoF that is down all end the same way: the report goes at the next contact. After 401, 403 or an answer the protocol does not list, the gateway stops calling IoF for every device until it is restarted; after 413 or 414 it only drops that device's contact. A device ID of `.`, `..` or nothing cannot be one segment of a URL, so the gateway never sends it to IoF. A second connection from a device whose ID is already in contact is disconnected, so one device's calls stay in order and one at a time.

## The boards' frames

`src/stream.rs` has the frames the Zephyr gateway relays, and `design/ble.md` lists them. The gateway tells a board to write one chunk at a time, and waits for the board to say Done or Failed before the next, so the board needs no buffer for a flag set.

## Test it

```sh
cargo test
```

The tests run the [conformance suite](../../tests/conformance/README.md) against the gateway through `iof-ble-adapter`, whose devices are simulated GATT servers that speak the service's chunks and opcodes in memory (IOF-82); they build `iof-server` from [`server/`](../../server) and run the suite against it, or against the server `IOF_CONFORMANCE_SERVER_PROGRAM` names. They also run the gateway against a stub of IoF's check-in call for each way a contact ends, and the board's frames against a board played by the test. [`scripts/test-ble-end-to-end.sh`](../../scripts/test-ble-end-to-end.sh) runs the agent on `native_sim`, this gateway and the real server together, with a simulated board where the radio would be. [`scripts/test-ble-radio.sh`](../../scripts/test-ble-radio.sh) runs the agent's GATT service and the Zephyr gateway on Zephyr's BLE simulation, with this gateway on the board's UART.

The BlueZ radio, `src/bluez.rs`, builds and lints in CI and runs on hardware only: neither CI nor a development machine has a Bluetooth adapter to give it.
