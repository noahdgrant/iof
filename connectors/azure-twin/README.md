# Azure IoT Hub device twin connector

An IoF connector, in Rust, for fleets whose devices connect to Azure IoT Hub. The device publishes its report as a patch of its twin's reported properties, over the MQTT connection it already holds to IoT Hub. The connector learns of the change from the hub's twin change events and calls IoF's check-in call for it, as "Connector interface" in the [protocol design](../../design/protocol.md) says. It writes IoF's answer into the twin's desired properties, and IoT Hub sends the device the desired patch. IoT Hub is the device server, so the fleet keeps the one it uses (IOF-67), and neither IoF nor the connector interface changes (IOF-82). The [Azure IoT Hub device twin design](../../design/azure-twin.md) says why it works this way. The device side is the twin mode of the Zephyr package's MQTT transport ([Zephyr guide](../../docs/zephyr.md#7-or-connect-it-over-mqtt)).

It reuses the [MQTT connector](../mqtt/README.md)'s library for its calls to IoF, so the answers, retries and halts below are that connector's.

## Run it

```sh
IOF_CONNECTOR_KEY=iof_connector_... \
IOTHUB_CONNECTION_STRING="HostName=fleet.azure-devices.net;SharedAccessKeyName=service;SharedAccessKey=..." \
EVENTHUB_CONNECTION_STRING="Endpoint=sb://...;SharedAccessKeyName=service;SharedAccessKey=...;EntityPath=fleet" \
  cargo run --release --bin iof-azure-twin-connector -- \
  --consumer-group iof --checkpoint-file /var/lib/iof/checkpoint.json --key iof \
  --max-desired-bytes 4096 --iof-url https://iof.example --retry-ms 1000 \
  --retry-max-ms 60000 --timeout-ms 10000
```

| Option | Meaning |
|---|---|
| `--consumer-group NAME` | The consumer group of the endpoint the connector reads twin change events in. Give it one of its own, so it competes with no other reader |
| `--checkpoint-file FILE` | Where the connector records the last event it handled in each partition, after each one, so a restart reads on from there. Without the file it starts at the newest event |
| `--stand-in-feed URL` | In place of the two above, for tests: the change feed of `iof-azure-twin-stand-in` |
| `--hub-url URL` | The twin REST API. Leave it out for `https://` and the connection string's `HostName`; tests give the stand-in's |
| `--key KEY` | The twin property IoF's messages go under, the same as the devices'. It may not hold `"`, `\`, `.`, `$`, a space or a control character |
| `--max-desired-bytes N` | The largest desired patch the connector writes ([Size](#size)) |
| `--iof-url URL` | IoF's base URL, `http` or `https` with no query or fragment; the connector calls `POST {URL}/connector/v1/devices/{device_id}/check-ins` |
| `--retry-ms N` | How long to wait before calling IoF or IoT Hub again after 429, 5xx or no answer, and before reading a lost change feed again. Each wait for the same call doubles |
| `--retry-max-ms N` | The longest wait between calls for one check-in or one write |
| `--timeout-ms N` | How long to wait for IoF or IoT Hub to answer one call |

The secrets come from the environment, so they are not in the process list, and no log or error quotes them:

| Variable | What |
|---|---|
| `IOF_CONNECTOR_KEY` | The [connector key](../../docs/connector.md#1-get-a-connector-key) |
| `IOTHUB_CONNECTION_STRING` | The hub's connection string, of a shared access policy with ServiceConnect, such as `service`. A device's connection string is refused |
| `EVENTHUB_CONNECTION_STRING` | With `--consumer-group`: the Event Hubs-compatible connection string of the endpoint the twin change events are routed to, with its `EntityPath` |

Every option is required but `--hub-url`: each depends on the fleet, and IoF sets no default. A wrong option, a connection string it cannot read, or a checkpoint file that is not one exits 2. It logs to stderr and runs until interrupted.

[Set it up on IoT Hub](../../docs/connector.md#azure-iot-hub-device-twins) gives the route and the policy the connector needs.

## The documents

The device ID is the twin's device ID, so the firmware gives the agent its IoT Hub device ID. With `--key iof`:

| Where | Who writes | Value |
|---|---|---|
| Reported patch, on `$iothub/twin/PATCH/properties/reported/?$rid=<rid>` | The device | `{"iof":{"report":"<report>","token":"<rid>"}}`: its report in base64, or `""` for a check-in with nothing to report, and the patch's `$rid`, so that every check-in changes the twin and raises a change event ([decision](../../design/azure-twin/decisions/2026-12-20-document-shape.md)) |
| Twin change event | IoT Hub | `{"version":n,"properties":{"reported":{"iof":{"report":"<report>","token":"<rid>"},...}}}`. The connector takes a check-in from each one with a string at `properties.reported.iof.report` |
| `PATCH /twins/{id}` | The connector | `{"properties":{"desired":{"iof":"<flag set>"}}}`: a flag set in base64, exactly as IoF signed it, or `""` when IoF refused the report |
| Desired patch, on `$iothub/twin/PATCH/properties/desired/?$version=<n>` | IoT Hub | The set, at `iof`, which the device's transport takes |

The connector skips an event that is not a twin change or is a module twin's, and one without a report, such as its own write. It logs and drops a check-in it cannot pass on, and goes on with the others: one without `deviceId`, one whose value is not `{"report":"<base64>",...}`, one from a device ID that cannot be one (`.` or `..`), and those the MQTT connector's README lists for a device the connector has stopped calling IoF for.

IoT Hub's answer is the delivery of the report: the device's transport counts the report delivered on a 2xx answer carrying its `$rid`, and keeps it on any other ([decision](../../design/azure-twin/decisions/2026-12-20-delivery-on-the-answer.md)). A desired patch written while the device is away is not sent when it returns, so the transport asks for its full twin at each connection and takes the set from it. It takes a set once.

The transport takes every twin answer and desired patch on its connection, so the twin's topics are IoF's on it: your application keeps its own state in reported properties it never needs answered, or in a module twin on a connection of its own.

## Writes

The connector writes each answer in order, with a shared access signature good for an hour. A write IoT Hub refuses with a 4xx, such as for a value over its limit, is logged with its status and IoT Hub's message, and not tried again. A 429, as when the hub throttles twin updates ([quotas](https://learn.microsoft.com/azure/iot-hub/iot-hub-devguide-quotas-throttling)), a 5xx or no answer is tried again after `--retry-ms`, doubling up to `--retry-max-ms`, five times in all, then logged. Either way the device keeps the set it holds, and IoF offers the new one at the next check-in.

## Size

IoT Hub limits a twin's string values and its desired properties ([Device twin size](https://learn.microsoft.com/azure/iot-hub/iot-hub-devguide-device-twins#device-twin-size)): when this was written, a string value of 4 KB and desired properties of 32 KB. Check that page. Set `--max-desired-bytes` to what fits, or to less. IoF sets no maximum of its own. A flag set whose patch is larger is not written: the connector logs the device, the patch's size and the limit, and the device keeps the set it holds. IoF offers the set again at each check-in, so the log repeats until the operator acts.

What that means for a set: base64 makes it about a third larger, and the desired patch adds 34 bytes and the key's length. A set is about 100 bytes, its signature and header, and about 10 bytes for each flag with no version limit; the shared vector of thirty flags, `protocol/vectors/signed-flag-set/ok-large.hex`, is 406 bytes, 544 in base64. With a string value of 4 KB, a set of about three hundred flags fits. On the device, `CONFIG_IOF_MQTT_TWIN_DOCUMENT_SIZE` must hold the full twin, with the largest set, the largest report and your application's properties.

## Fields

A device's report carries only its ID and its report, so on its own the connector cannot find out any of the device's fields, and its calls leave `fields` out. To send what your systems know about a device, such as a customer's tier, write `device_fields` in `src/fields.rs`, or, using the crate as a library, give your own function as `Settings::fields` with `DeviceFields::new`. It takes the device ID and returns `Some` map of field name to text, or `None`, as the MQTT connector's [Fields](../mqtt/README.md#fields) says. Until you write it, it returns `None`.

## How it calls IoF

As the [MQTT connector](../mqtt/README.md#how-it-calls-iof) does: one device's calls in order, the answer table of the protocol design, its retries after 429, 5xx or no answer, and a halt after 401, 403, 413, 414 or an answer it does not list. The checkpoint is written once a check-in is handed to the connector, so a restart loses every check-in IoF has not yet answered with 200 or 400, as with the MQTT connector: the device counted each one delivered when IoT Hub took its patch, and its next check-in reports again.

## Conformance

`iof-azure-twin-adapter` is the adapter the [conformance suite](../../tests/conformance/README.md) drives. It runs the connector in its own process with the stand-in's hub in the same process: the connector reads its change feed and writes its twins over its REST API, and each simulated device patches its reported properties and takes each set once, as the agent's transport does. Each adapter uses a key of its own. To run the suite yourself:

```sh
cargo build --release
path/to/iof-conformance connector check path/to/iof-server -- target/release/iof-azure-twin-adapter
```

### Run it against IoT Hub

No test touches an Azure account (IOF-141). To run the suite against a test hub of your own, set it up as [the guide](../../docs/connector.md#azure-iot-hub-device-twins) says, add the devices `conformance-a` and `conformance-b`, and run:

```sh
IOTHUB_CONNECTION_STRING="HostName=...;SharedAccessKeyName=iothubowner;SharedAccessKey=..." \
EVENTHUB_CONNECTION_STRING="Endpoint=sb://...;EntityPath=..." \
  scripts/try-against-azure.sh CONSUMER_GROUP
```

The policy needs ServiceConnect for the twins and DeviceConnect for the simulated devices, which connect over MQTT with tokens it signs. The suite runs its checks one at a time there, since IoT Hub takes one connection for each device. It leaves the twin properties it wrote in the hub.

## The stand-in

`iof-azure-twin-stand-in --listen HOST:PORT` plays IoT Hub for tests only. It takes REST calls signed with the key of the connection string in `IOTHUB_CONNECTION_STRING`, answering 401 to any other, keeps each twin in memory, merges each patch, and records a twin change event for each. It serves the twin REST API, `PATCH /twins/{id}?api-version=2021-04-12`, and the change feed, `GET /changes?from=N`, a long poll that `--stand-in-feed` reads. With `--broker HOST:PORT --device-id ID` it also plays IoT Hub's twin topics for that one device on an MQTT broker such as Mosquitto: it answers a reported patch with `res/204` and a GET with `res/200` and the twin, or `res/400` for a patch that is not a JSON object, and sends each desired patch. It prints `subscribed` once its subscriptions stand. The topics name no device, so one stand-in plays one device ([decision](../../design/azure-twin/decisions/2026-12-20-stand-ins.md)).

## Build and test

```sh
cargo test
cargo test --test conformance --test programs -- --ignored
```

The first tests the documents, the signature against the same literal vector as `iof convert azure-twin`, the change events' mapping and the checkpoint, the stand-in's answers and the programs' refusals. Its `device_server` tests run the connector against the stand-in's feed and REST API over HTTP and a fake IoF: a report reaches IoF and the set the twin, a refusal reaches the twin, the fields go to IoF, a set over the limit is not written, a write signed with another key gets 401, a refused write is not tried again and a throttled one is. The second builds `iof-server` from [`server/`](../../server) and the suite from [`tests/conformance`](../../tests/conformance) and runs the suite through the adapter; its `programs` test needs Docker, and runs both programs and a device on Mosquitto, by the digest the MQTT connector's `test-support` feature names. `scripts/check.sh azure-twin` runs both, the Docker test when Docker is running and always in CI, with `cargo fmt`, `cargo clippy` and the licence check. `scripts/test-end-to-end-azure-twin.sh` runs a device on `native_sim` in twin mode through the stand-in and the connector to `iof-server`.
