# TCP connector

A device server for a plain TCP line protocol, with an IoF connector in it, in Python with only the standard library. Devices connect to it, and it calls IoF's check-in call for each check-in and each report, as "Connector interface" in the [protocol design](../../design/protocol.md) says (IOF-46). It is an example of a connector for a device protocol other than LwM2M, not a device server to put in front of a fleet: the line protocol has no device authentication and no encryption.

## Run it

```sh
IOF_CONNECTOR_KEY=iof_connector_... ./iof_connector.py \
  --listen 127.0.0.1:7000 --iof-url https://iof.example \
  --retry-ms 1000 --retry-max-ms 60000 --timeout-ms 10000 --max-line-bytes 65536
```

| Option | Meaning |
|---|---|
| `--listen HOST:PORT` | Where devices connect |
| `--iof-url URL` | IoF's base URL; the connector calls `POST {URL}/connector/v1/devices/{device_id}/check-ins` |
| `--retry-ms N` | How long to wait before calling IoF again after 429, 5xx or no answer. Each wait for the same report doubles |
| `--retry-max-ms N` | The longest wait between calls for one report |
| `--timeout-ms N` | How long to wait for IoF to answer one call |
| `--max-line-bytes N` | The longest line a device may send, newline included. A longer line closes the connection |

The connector key comes from the `IOF_CONNECTOR_KEY` environment variable, so it is not in the process list. A key with a space, a control character such as a stray `\r`, or a non-ASCII character exits 2 without printing the key. Every option is required: each depends on the fleet. It logs to stderr. A wrong option exits 2.

## Fields

A device on the line protocol says only its ID, so on its own the connector cannot find out any of the device's fields, and its calls leave `fields` out. To send what your systems know about a device, such as a customer's tier, write `device_fields(device_id)` in `iof_connector.py`, or pass your own function as `fields` to `serve()`. It returns a dict of field name to text, or `None`, and the connector calls it before each call to IoF for the device, retries included. Until you write it, it returns `None`. A function that raises, or returns anything but a dict of text to text, is taken as `None`, and the connector logs why. Return every value you know each time, since IoF replaces what it had with them and an empty one clears them. When you can't find them out, such as when your database is down, return none, and the call leaves `fields` out, so the device keeps the values it has. The [connector guide](../../docs/connector.md) says what IoF takes, and the [lookup design](../../design/lookup.md#from-the-connector) why.

## The line protocol

A device opens one TCP connection and keeps it open while it is reachable. Every line is UTF-8 and ends with `\n`. Bytes are hex.

| Device sends | Device server answers | Meaning |
|---|---|---|
| `HELLO <device ID>` | `OK` | Names the device. It comes first, once per connection. The device ID is the rest of the line and is the ID the firmware gives the agent |
| `CHECKIN` | `OK` | A check-in with nothing to report |
| `REPORT <hex>` | `OK` | A check-in carrying a report |

`OK` to `CHECKIN` or `REPORT` is the acknowledgement the protocol design means by "the device server acknowledged it": on it the device's transport calls `iof_core_report_delivered()`, and the agent drops the report. It means the device server has the report, not that IoF has it. A line the device server cannot take is answered `ERROR <reason>` instead, the device keeps any report in it, and the connection stays open, except after a line longer than `--max-line-bytes`.

Later, at any time, the device server sends:

| Line | Meaning |
|---|---|
| `SET <hex>` | A flag set, exactly as IoF signed it. The device gives it to the agent core |
| `REFUSED` | IoF refused a report with 400: it was malformed or named another device. The report is dropped |

The latest connection that said `HELLO` for a device gets that device's sets. A set that arrives while the device has no connection is dropped; IoF offers it again at the next check-in.

## How it calls IoF

For each check-in the connector calls IoF with `{"report": "<base64>"}`, or `{}` with nothing to report, with any [fields](#fields), and the connector key as a bearer token. One device's calls go in order, one at a time; different devices' calls go in parallel. It follows the answer table in the protocol design:

- **200**: it sends the device any `flag_set`. A 200 whose body is not a check-in answer is logged, and the report is not sent again.
- **400**: it sends the device `REFUSED` and drops the report.
- **401, 403**: it logs that the key is wrong or revoked and stops calling IoF until restarted. It keeps the reports it has not delivered, in memory.
- **429, 5xx, no answer**: it keeps the report and calls again, waiting `--retry-ms` and then twice as long each time, up to `--retry-max-ms`, until IoF answers. A wait is never shorter than the answer's `Retry-After`, in whole seconds.
- **Any other answer**, such as 404 or a redirect: the same as 401. The protocol design does not list it, so the operator has to look.
- **A call that fails in a way the connector does not expect**, such as an `--iof-url` with no scheme: the same as 401. It logs the error, since trying again would hide it.

It does not follow redirects, so the key goes only to `--iof-url`. Reports wait only in the connector's memory, and the device dropped them when it got `OK`. A restart, or a stop after 401 or 403, loses every report IoF has not yet answered with 200 or 400.

## Conformance

`adapter.py` is the adapter the [conformance suite](../../tests/conformance/README.md) drives. It runs the connector on a free local port and simulates each device as a TCP client. The suite's own tests run it against an unchanged `iof-server`. To run the suite against it yourself, build the suite and the server as the suite's README says under "Run it", then from `tests/conformance`:

```sh
cargo build --release
target/release/iof-conformance connector check path/to/iof-server -- ../../connectors/tcp/adapter.py
```

`python3 -m unittest` in this directory tests the device server and connector against a fake IoF.

## Written from the documentation

This connector was written from the protocol design and the server's OpenAPI document. The adapter also needed the conformance suite's README, which defines the adapter's interface. What was missing, and what was assumed instead:

- **The OpenAPI document does not describe the check-in call.** It covers only the operator API. The call, its body and its answers come from the protocol design alone. That its errors are `{"error": "<sentence>"}`, as the OpenAPI document says of the operator API, is a guess; the connector only logs them.
- **The base64 alphabet** is not named. Standard base64 with padding was assumed, and it works against the server.
- **How long to wait before retrying** is not given beyond "at the next check-in at the latest". The connector retries on its own, after waits the operator sets, so a set reaches a device that stays connected.
- **Answers the table leaves out**, such as 404 or a redirect, were treated like 401: keep the report, stop and tell the operator, since trying again would hide an answer nobody expected.
- **What "stops" means for 401 and 403**: whether one device or the whole connector stops. The whole connector stops, since one key serves every device.
- **Whether a check-in with nothing to report is retried.** It is, so the device gets its set.
- **Telling the device about a 400.** The protocol design says only to drop the report; the conformance suite needs the device told, so the line protocol has `REFUSED`.

Nothing had to be asked.
