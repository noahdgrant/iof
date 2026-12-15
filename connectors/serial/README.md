# Serial connector

A connector for devices on a serial link, in Python with only the standard library. It reads framed messages from each serial port it is given, calls IoF's check-in call for each check-in and each report, and writes back the flag set IoF answers (IOF-82, IOF-146). It is the connector half of the worked example in the [custom protocol guide](../../docs/custom-protocol.md); the agent half is [the serial transport](../../design/agent.md#serial-example-transport). It is an example, not a gateway to put in front of a fleet: the link has no device authentication and no encryption, and the connector holds a report only in memory.

It calls IoF through the `Connector` of the [TCP connector](../tcp/README.md), and keeps the same rules: it never changes a report or a flag set, it keeps a report until IoF answers 200 or 400, it retries 429, 5xx and no answer, and it stops calling IoF after 401, 403 or an answer the [connector guide](../../docs/connector.md) does not list.

## Run it

```sh
IOF_CONNECTOR_KEY=iof_connector_... ./serial_connector.py \
  --port /dev/ttyUSB0 --baud 115200 --iof-url https://iof.example \
  --retry-ms 1000 --retry-max-ms 60000 --timeout-ms 10000 --max-payload-bytes 4096
```

| Option | Meaning |
|---|---|
| `--port PATH` | A serial port with one device on it. Give it once for each port |
| `--baud N` | The ports' baud rate, 8 data bits, no parity, one stop bit, no flow control |
| `--iof-url URL` | IoF's base URL |
| `--retry-ms N`, `--retry-max-ms N`, `--timeout-ms N` | As in the TCP connector |
| `--max-payload-bytes N` | The longest report a device may send, at most 65535. A longer frame is dropped |

The connector key comes from the `IOF_CONNECTOR_KEY` environment variable, as in the TCP connector. Every option is required: each depends on the fleet. A port that cannot be opened, or a baud rate the system lacks, exits 2.

## Fields

A device on the serial link says only its ID, so on its own the connector cannot find out any of the device's fields, and its calls leave `fields` out. To send what your systems know about a device, write `device_fields(device_id)` in `serial_connector.py`, or pass your own function as `fields` to `SerialConnector`. It works as [in the TCP connector](../tcp/README.md#fields): it returns a dict of field name to text, or `None` when you can't find them out, and until you write it, it returns `None`.

## The serial protocol

A frame starts with the delimiter `0x7E` and holds, in this order:

| Field | Size | Meaning |
|---|---|---|
| Type | 1 | What the frame is, below |
| Number | 1 | The sender's count of its frames, which an ACK echoes. Wraps at 255 |
| Length | 2, big-endian | The payload's length in bytes |
| Payload | Length | The bytes the type says |
| CRC | 2, big-endian | CRC-16/CCITT-FALSE (polynomial `0x1021`, start `0xFFFF`) over type, number, length and payload |

After the delimiter, a byte of `0x7E` or `0x7D` is sent as `0x7D` followed by the byte XOR `0x20`, so a delimiter is always the start of a frame. A receiver drops a frame whose CRC is wrong or whose length is more than it holds, and waits for the next delimiter. A delimiter inside a frame starts a new one.

A frame of each type the device sends, and what the connector answers:

| Type | Name | Payload | Connector answers |
|---|---|---|---|
| `0x01` | HELLO | The device ID, UTF-8: the ID the firmware gives the agent | ACK. It names the device for the rest of the link, and comes first |
| `0x02` | CHECKIN | None | ACK, after it has queued a check-in with nothing to report |
| `0x03` | REPORT | The report, exactly as the agent made it | ACK, after it has queued a check-in carrying the report |

`ACK` (`0x81`, no payload, the number of the frame it answers) means the connector has the frame, not that IoF has it: on it the device's transport calls `iof_core_report_delivered()`, and the agent drops the report. A connector that cannot take a frame, or has not heard HELLO, answers nothing, and the device sends HELLO again before its next frame. A HELLO whose device ID is empty, `.`, `..` or not UTF-8 gets no ACK.

Later, at any time, the connector sends:

| Type | Name | Payload | Meaning |
|---|---|---|---|
| `0x82` | SET | The flag set, exactly as IoF signed it | The device gives it to the agent core |
| `0x83` | REFUSED | None | IoF refused a report with 400: it was malformed or named another device. The report is dropped |

The latest port that said HELLO for a device gets that device's sets. A set that arrives while the device has no port is dropped; IoF offers it again at the next check-in. A device sends one frame at a time and waits for its ACK, so numbers never overlap.

## Conformance

`adapter.py` is the adapter the [conformance suite](../../tests/conformance/README.md) drives. It runs the connector and simulates each device as the other end of a pseudo terminal pair. The suite's own tests run it against an unchanged `iof-server`. To run the suite against it yourself, build the suite and the server as the suite's README says under "Run it", then from `tests/conformance`:

```sh
cargo build --release
target/release/iof-conformance connector check path/to/iof-server -- ../../connectors/serial/adapter.py
```

`python3 -m unittest` in this directory tests the framing and the connector against a fake IoF. `scripts/test-end-to-end-serial.sh` runs the agent's transport against it on `native_sim`, `scripts/test-linux-sample.sh` on Linux, `scripts/test-nuttx-serial.sh` on NuttX's simulator and `scripts/test-threadx-serial.sh` on ThreadX's Linux port.
