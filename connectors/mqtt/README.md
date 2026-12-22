# MQTT connector

An IoF connector, in Rust, for devices that speak MQTT through a broker. The broker and the connector together are the device server: devices publish their check-ins to the broker, the connector takes them from it and calls IoF's check-in call for each, as "Connector interface" in the [protocol design](../../design/protocol.md) says, and publishes IoF's answer back to the device. It shows that a device protocol other than LwM2M needs no change to IoF or to the connector interface (IOF-82). It is an example, not a device server to put in front of a fleet: it connects to the broker without TLS or a password, and it leaves device authentication to the broker.

## Run it

```sh
IOF_CONNECTOR_KEY=iof_connector_... cargo run --release --bin iof-mqtt-connector -- \
  --broker 127.0.0.1:1883 --client-id iof-connector --keep-alive-s 30 \
  --max-packet-bytes 65536 --topic-root iof \
  --iof-url https://iof.example --retry-ms 1000 --retry-max-ms 60000 --timeout-ms 10000
```

| Option | Meaning |
|---|---|
| `--broker HOST:PORT` | The MQTT broker devices publish to |
| `--client-id ID` | The connector's MQTT client ID. The broker keeps the connector's session under it, so check-ins published while the connector is away wait for it. The connector subscribes on every connection, and logs an error when the broker refuses the subscription |
| `--keep-alive-s N` | The MQTT keep-alive, in whole seconds; 0 turns it off |
| `--max-packet-bytes N` | The largest MQTT packet the connector sends or passes on to IoF, which bounds a report and a flag set. The connector takes a larger check-in from the broker, logs it and drops it, so that it does not hold up the check-ins behind it |
| `--topic-root ROOT` | The topic levels every device's topics are under, such as `iof` |
| `--iof-url URL` | IoF's base URL, `http` or `https` with no query or fragment; the connector calls `POST {URL}/connector/v1/devices/{device_id}/check-ins` |
| `--retry-ms N` | How long to wait before calling IoF again after 429, 5xx or no answer, and before connecting to a lost broker again. Each wait for the same check-in doubles |
| `--retry-max-ms N` | The longest wait between calls for one check-in |
| `--timeout-ms N` | How long to wait for IoF to answer one call |

The connector key comes from the `IOF_CONNECTOR_KEY` environment variable, so it is not in the process list. A key with a space, a control character or a non-ASCII character exits 2 without printing the key. Every option is required: each depends on the fleet. A wrong option, such as an `--iof-url` the connector cannot call, exits 2. It logs to stderr and runs until interrupted.

## The topics

The device ID is one topic level, so it holds no `/`, and it is the ID the firmware gives the agent. Every message is QoS 1 and not retained.

| Topic | Who publishes | Payload |
|---|---|---|
| `ROOT/<device ID>/check-in` | The device | The report's bytes, or nothing for a check-in with nothing to report |
| `ROOT/<device ID>/flag-set` | The connector | A flag set, exactly as IoF signed it. The device gives it to the agent core |
| `ROOT/<device ID>/refusal` | The connector | Nothing. IoF refused a report with 400, as malformed or naming another device. The report is dropped |

The connector logs and drops a check-in it cannot pass on, and goes on with the others:

- from a device ID of `.` or `..`, or an empty one: a URL drops such a path segment, so IoF could not be told which device it is;
- from a device ID so long that IoF's URL for it is longer than an HTTP client sends;
- in a packet larger than `--max-packet-bytes`;
- from a device the connector has stopped calling IoF for, after 413 or 414, until it is restarted;
- from any device once the connector has stopped calling IoF, after 401, 403 or an unlisted answer, until it is restarted.

The connector takes any packet MQTT allows from the broker before it drops it. To bound the memory that costs, set the broker's own limit, `max_packet_size` in Mosquitto, to `--max-packet-bytes` or a little more.

The broker's PUBACK to the device's check-in is the acknowledgement the protocol design means by "the device server acknowledged it": on it the device's transport calls `iof_core_report_delivered()`, and the agent drops the report. A device subscribes to its `flag-set` and `refusal` topics before it checks in. A set published while the device is not subscribed is lost unless the device keeps a session with the broker; IoF offers it again at the next check-in.

The broker must let a device publish only to its own `check-in` topic and subscribe only to its own answers, and let only the connector subscribe to every device's check-ins. Without that, one device can check in as another, which IoF answers with the other device's flag set.

## Fields

A device's check-in on the broker carries only its ID and its report, so on its own the connector cannot find out any of the device's fields, and its calls leave `fields` out. To send what your systems know about a device, such as a customer's tier, write `device_fields` in `src/fields.rs`, or, using the crate as a library, give your own function as `Settings::fields` with `DeviceFields::new`. It takes the device ID and returns `Some` map of field name to text, or `None`, and the connector calls it before each call to IoF for the device, retries included. Until you write it, it returns `None`. It may block, since it runs on a blocking thread of Tokio's, and one that panics is taken as `None`. Return every value you know each time, since IoF replaces what it had with them and an empty one clears them. When you can't find them out, such as when your database is down, return none, and the call leaves `fields` out, so the device keeps the values it has. The [connector guide](../../docs/connector.md) says what IoF takes, and the [lookup design](../../design/lookup.md#from-the-connector) why.

## How it calls IoF

For each check-in the connector calls IoF with `{"report": "<base64>"}`, or `{}` with nothing to report, with any [fields](#fields), and the connector key as a bearer token. One device's calls go in order, one at a time; different devices' calls go in parallel. It follows the answer table in the protocol design:

- **200**: it publishes any `flag_set` to the device. A 200 whose body is not a check-in answer is logged, and the report is not sent again.
- **400**: it publishes to the device's `refusal` topic and drops the report.
- **413, 414**: the report, or the device ID in the URL, is larger than IoF takes. The protocol design does not list these, and keeps a report until 200 or 400, so the connector logs an error, stops calling IoF for that device until restarted, and keeps the check-ins it already had in memory. It drops and logs the device's later check-ins, so they cannot pile up; until the restart, the device gets no flag set, not even one that disables a flag. Other devices go on. Keep `--max-packet-bytes` small enough that a report's base64, about 4/3 of its size, fits IoF's body limit, and devices never meet 413.
- **401, 403**: it logs that the key is wrong or revoked and stops calling IoF until restarted. It keeps the check-ins it had not delivered, in memory, and drops and logs later ones, so they cannot pile up.
- **429, 5xx, no answer**: it keeps the report and calls again, waiting `--retry-ms` and then twice as long each time, up to `--retry-max-ms`, until IoF answers. A wait is never shorter than the answer's `Retry-After`, in whole seconds.
- **Any other answer**, such as 404 or a redirect: the same as 401. The protocol design does not list it, so the operator has to look.

It does not follow redirects, so the key goes only to `--iof-url`. Check-ins wait only in the connector's memory once the broker has handed them over, so a restart loses every check-in IoF has not yet answered with 200 or 400.

## Conformance

`iof-mqtt-adapter` is the adapter the [conformance suite](../../tests/conformance/README.md) drives. It runs the connector in its own process against the broker given by `--broker`, and simulates each device as an MQTT client of that broker. The suite runs its checks at the same time, each with its own adapter, so each adapter puts its topics under a root of its own. To run the suite yourself, start a broker, build the suite and the server as the suite's README says under "Run it", then from this directory:

```sh
docker run --detach --rm --publish 127.0.0.1:1883:1883 eclipse-mosquitto:2.0.22 mosquitto -c /mosquitto-no-auth.conf
cargo build --release
path/to/iof-conformance connector check path/to/iof-server -- target/release/iof-mqtt-adapter --broker 127.0.0.1:1883
```

## Build and test

```sh
cargo test
cargo test --test conformance --test device_server -- --ignored
```

The first tests the connector against a fake IoF, how it handles each packet from the broker, and the program's refusals. The second needs Docker. Its `device_server` tests start Mosquitto, by digest, in a container. They check that check-ins published while the connector is away wait at the broker and reach IoF in order, and that a check-in larger than `--max-packet-bytes` does not hold up the next. Its `conformance` test builds `iof-server` from [`server/`](../../server) and the suite from [`tests/conformance`](../../tests/conformance), starts Mosquitto, by digest, in a container, and runs the suite against the connector through its adapter. `scripts/check.sh` runs both, the second when Docker is running and always in CI, with `cargo fmt`, `cargo clippy` and the licence check.
