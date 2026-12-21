# Connector conformance suite

The tests a connector must pass to carry flag sets and reports between devices and IoF (IOF-46, IOF-82, IOF-110). The [protocol design](../../design/protocol.md) defines what a connector does, in "Connector interface". The suite runs an unchanged `iof-server` and drives your connector through an adapter, a program you ship with the connector, so it works for a connector in any language and over any device protocol.

## Run it

Install the suite and the server from crates.io, with a Rust toolchain, and run the suite against your adapter:

```sh
cargo install iof-conformance iof-server --locked
iof-conformance connector check "$(command -v iof-server)" -- path/to/your-adapter --its-flags
```

Or build it from a checkout of the repository:

```sh
cargo build --release
target/release/iof-conformance connector check path/to/iof-server -- path/to/your-adapter --its-flags
```

It prints one line per check on stdout, in a fixed order: `pass <check>`, or `fail <check>: <reason>`. It exits 0 when the connector passes every check, 1 when it fails one, and 2 when the suite could not run, with the reason on stderr. Your adapter's stderr passes through, so log there.

`--time-limit-ms` sets how long a simulated device waits for what its device server sends it, retries included. `iof-conformance connector check --help` gives its default.

The checks run at the same time, and share the devices' IDs `conformance-a` and `conformance-b`. `--one-at-a-time` runs them one after another, for a service that takes one connection for each device, such as Azure IoT Hub: each check waits for its adapter to exit after `stop`, within the time limit, before the next starts.

## The checks

Each check starts its own `iof-server` with a throwaway database, signing key, operator key and connector key, a proxy in front of it, and a new copy of your adapter. The adapter is given the proxy's URL as IoF's URL, so the suite sees every request the connector makes and every answer it gets.

| Check | Passes when |
|---|---|
| `bytes-unchanged` | The report reaches IoF as the device sent it, and the device gets the flag set exactly as IoF answered it |
| `device-id` | Two devices each send a report: each report goes to IoF under that device's ID, and each device gets the set IoF answered for it |
| `key-only-on-check-in` | The connector key is in no request but `POST /connector/v1/devices/{device_id}/check-ins`, in its URL, headers or body, from `start` until the adapter replies to `stop` |
| `refusal-not-retried` | A report IoF refuses with 400 reaches the device as a refusal, and is sent to IoF once: the device's next report gets its set |
| `unavailable-retried` | The proxy answers 503 to the connector's first two check-ins and passes every other request on. A later check-in carries the same report and gets IoF's answer, and the device gets its set within the time limit |

## The adapter

The adapter speaks JSON lines: one request per line on its stdin, one reply per line on its stdout. The suite sends a request and waits for its reply before the next one. Every reply carries the request's `id` and `ok`. When `ok` is `false`, it carries `error`, a sentence saying why, and the check fails. Bytes are lowercase or uppercase hex.

```
{"id": 1, "op": "start", "iof_url": "http://127.0.0.1:41234", "connector_key": "iof_connector_..."}
{"id": 1, "ok": true}
{"id": 2, "op": "device_send", "device_id": "conformance-a", "report": "a500820100..."}
{"id": 2, "ok": true}
{"id": 3, "op": "device_receive", "device_id": "conformance-a", "timeout_ms": 10000}
{"id": 3, "ok": true, "received": "set", "flag_set": "d28446a201..."}
{"id": 4, "op": "stop"}
{"id": 4, "ok": true}
```

| Op | Request fields | Reply fields when `ok` | What the adapter does |
|---|---|---|---|
| `start` | `iof_url`: the IoF server's base URL. `connector_key`: the key to call it with | none | Starts the connector against that URL with that key. It comes first, once |
| `device_send` | `device_id`: the device's identity, a string. `report`: hex, optional | none | A simulated device with that identity contacts its device server and sends the report; without `report`, it checks in with nothing to report. Reply once the device server has it, without waiting for IoF |
| `device_receive` | `device_id`. `timeout_ms`: a whole number of milliseconds | `received`: `"set"`, `"refusal"` or `"nothing"`. With `"set"`, `flag_set`: hex | Waits at most `timeout_ms` for the next thing that device's device server sends it, and reports it. `"refusal"` means the connector told the device IoF refused its report. `"nothing"` means nothing came in time |
| `stop` | none | none | Stops the connector, replies, then exits |

The identity the adapter gives a simulated device is `device_id`; mapping it to the device ID in the check-in call is the connector's job, and `device-id` checks it. Each device receives in the order its device server sent: a set or refusal not yet taken by `device_receive` waits for the next one.

## The stub connector

`iof-conformance-stub` is a connector and its adapter in one program, whose device server is the adapter itself. It passes every check, so it shows what the suite expects. Its `--fault` option breaks one rule at a time; the suite's own tests use it to show each check failing.

## Build and test

```sh
cargo test
```

The tests build `iof-server` from [`server/`](../../server) and run the suite against the stub, once correct and once with each fault, and against `tests/fixtures/guide-connector`, a second connector, in Python, written against the [connector guide](../../docs/connector.md) (IOF-46). They also run it against the [TCP connector](../../connectors/tcp/README.md) through its adapter. The [MQTT connector](../../connectors/mqtt/README.md) runs the suite against itself in its own tests (IOF-82). `scripts/check.sh` runs them, with `cargo fmt`, `cargo clippy` and the licence check. With `IOF_CONFORMANCE_SERVER_PROGRAM` naming an `iof-server` program, the tests run against that one instead of building `server/`, and so does the MQTT connector's: [`scripts/check-earlier-connectors.sh`](../../scripts/check-earlier-connectors.sh) runs each release's tests that way against the current server, so a connector written for an earlier release keeps working (IOF-110).
