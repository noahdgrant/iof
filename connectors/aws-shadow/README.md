# AWS IoT Device Shadow connector

An IoF connector, in Rust, for fleets whose devices keep an AWS IoT Device Shadow. The device publishes its report into its shadow's `reported` state, over the MQTT connection it already holds to AWS IoT; the connector takes it from the shadow's `update/accepted` topic, calls IoF's check-in call for it, as "Connector interface" in the [protocol design](../../design/protocol.md) says, and writes IoF's answer into the shadow's `desired` state, which the device takes from the delta. AWS IoT and the shadow service are the device server, so the fleet keeps the one it uses (IOF-67), and neither IoF nor the connector interface changes (IOF-82). The [AWS IoT Device Shadow design](../../design/aws-shadow.md) says why it works this way. The device side is the shadow mode of the Zephyr package's MQTT transport ([Zephyr guide](../../docs/zephyr.md#7-or-connect-it-over-mqtt)).

It reuses the [MQTT connector](../mqtt/README.md)'s library for its calls to IoF, so the answers, retries and halts below are that connector's.

## Run it

```sh
IOF_CONNECTOR_KEY=iof_connector_... cargo run --release --bin iof-aws-shadow-connector -- \
  --broker abc123-ats.iot.eu-west-1.amazonaws.com:8883 --client-id iof-connector \
  --ca-file AmazonRootCA1.pem --cert-file connector.pem.crt --key-file connector.pem.key \
  --keep-alive-s 30 --shadow-name iof --key iof --max-document-bytes 8192 \
  --iof-url https://iof.example --retry-ms 1000 --retry-max-ms 60000 --timeout-ms 10000
```

| Option | Meaning |
|---|---|
| `--broker HOST:PORT` | AWS IoT's data endpoint, from `aws iot describe-endpoint --endpoint-type iot:Data-ATS`, on port 8883 |
| `--client-id ID` | The connector's MQTT client ID. AWS IoT keeps the connector's session under it, so reports accepted while the connector is away wait for it. The connector subscribes on every connection, and logs an error when AWS IoT refuses the subscription |
| `--ca-file FILE`, `--cert-file FILE`, `--key-file FILE` | Mutual TLS, all three or none: the CA that signed AWS IoT's certificate, such as Amazon Root CA 1, and the connector's certificate and private key, PEM files. Without them it connects with no TLS, which only a local test broker takes |
| `--keep-alive-s N` | The MQTT keep-alive, in whole seconds; 0 turns it off |
| `--classic-shadow` or `--shadow-name NAME` | Which of each thing's shadows IoF's messages go through: the classic one, or the named one. Use a shadow that holds nothing else ([why](#the-documents)) |
| `--key KEY` | The key IoF's messages go under in the shadow's state, the same as the devices' |
| `--max-document-bytes N` | The largest shadow document the connector writes or takes: AWS's shadow document size quota, or less ([Size](#size)) |
| `--iof-url URL` | IoF's base URL, `http` or `https` with no query or fragment; the connector calls `POST {URL}/connector/v1/devices/{device_id}/check-ins` |
| `--retry-ms N` | How long to wait before calling IoF again after 429, 5xx or no answer, and before connecting to a lost broker again. Each wait for the same check-in doubles |
| `--retry-max-ms N` | The longest wait between calls for one check-in |
| `--timeout-ms N` | How long to wait for IoF to answer one call |

The connector key comes from the `IOF_CONNECTOR_KEY` environment variable, so it is not in the process list. Every option is required but the TLS files: each depends on the fleet, and IoF sets no default. A wrong option, a TLS file it cannot read or one that holds no PEM certificate or key, exits 2. It logs to stderr and runs until interrupted.

[Set it up on AWS IoT](../../docs/connector.md#aws-iot-device-shadow) gives the IoT policies the connector and the devices need.

## The documents

The device ID is the thing name, so the firmware gives the agent the thing name as its device ID. Every message is QoS 1 and not retained. With `--shadow-name iof --key iof`, the topics are under `$aws/things/<thing>/shadow/name/iof/`:

| Topic | Who publishes | Document |
|---|---|---|
| `update` | The device | `{"state":{"reported":{"iof":"<report>"}},"clientToken":"<token>"}`: its report in base64, or `""` for a check-in with nothing to report |
| `update/accepted` | The shadow service | What it accepted. The connector takes a check-in from each one with a string at `state.reported.iof` |
| `update` | The connector | `{"state":{"desired":{"iof":"<flag set>"}},"clientToken":"iof-connector"}`: a flag set in base64, exactly as IoF signed it, or `""` when IoF refused the report |
| `update/delta` | The shadow service | The set, at `state.iof`, which the device's transport takes |
| `update/rejected` | The shadow service | Why it rejected an update. The connector logs its own rejections |

The connector logs and drops a check-in it cannot pass on, and goes on with the others: one whose value is not a base64 string, one from a thing name that cannot be a device ID (`.` or `..`), one whose document is larger than `--max-document-bytes`, and those the MQTT connector's README lists for a device the connector has stopped calling IoF for.

The shadow service's acceptance is the delivery of the report: the device's transport counts the report delivered when `update/accepted` carries its token, and keeps it when `update/rejected` does ([decision](../../design/aws-shadow/decisions/2026-12-20-delivery-on-accepted.md)). The service may publish the delta again after each report, since the set and the report always differ; the transport takes a set once.

The transport takes every message on the shadow's delta, accepted and rejected topics, so give IoF a shadow of its own: a named one, or a classic one your application leaves alone.

## Size

AWS caps the size of a shadow document by a quota of its own, [8 KB](https://docs.aws.amazon.com/general/latest/gr/iot-core.html#device-shadow-limits) when this was written; check that page and your account's quotas. Set `--max-document-bytes` to it, or to less. IoF sets no maximum of its own. A flag set whose document is larger is not written: the connector logs the device, the document's size and the limit, and the device keeps the set it holds. IoF offers the set again at each check-in, so the log repeats until the operator acts. A write the service rejects anyway, such as for the size of the whole shadow, is logged with the service's code and message.

What that means for a set: base64 makes it about a third larger, and the document adds about 60 bytes and the key's length. A set is about 100 bytes, its signature and header, and about 10 bytes for each flag with no version limit; the shared vector of thirty flags, `protocol/vectors/signed-flag-set/ok-large.hex`, is 406 bytes, 544 in base64. The shadow also keeps the device's last report in `reported`, which grows with the flags too, so leave room for it: with 8 KB, a set of a few hundred flags fits. On the device, `CONFIG_IOF_MQTT_SHADOW_DOCUMENT_SIZE` must hold the delta of the largest set and the accepted document of the largest report.

## Fields

A device's report carries only its ID and its report, so on its own the connector cannot find out any of the device's fields, and its calls leave `fields` out. To send what your systems know about a device, such as a customer's tier, write `device_fields` in `src/fields.rs`, or, using the crate as a library, give your own function as `Settings::fields` with `DeviceFields::new`. It takes the device ID, the thing name, and returns `Some` map of field name to text, or `None`, as the MQTT connector's [Fields](../mqtt/README.md#fields) says. Until you write it, it returns `None`.

## How it calls IoF

As the [MQTT connector](../mqtt/README.md#how-it-calls-iof) does: one device's calls in order, the answer table of the protocol design, its retries after 429, 5xx or no answer, and a halt after 401, 403, 413, 414 or an answer it does not list. Check-ins wait only in the connector's memory once AWS IoT has handed them over, so a restart loses every check-in IoF has not yet answered with 200 or 400, as with the MQTT connector: the device counted each one delivered when the shadow service accepted it.

## Conformance

`iof-aws-shadow-adapter` is the adapter the [conformance suite](../../tests/conformance/README.md) drives. It runs the connector in its own process against the broker given by `--broker`, with `iof-aws-shadow-stand-in`'s service in the same process, and simulates each device as an MQTT client of that broker that takes each set once, as the agent's transport does. The suite runs its checks at the same time, each with its own adapter, so each adapter uses a shadow name of its own. To run the suite yourself:

```sh
docker run --detach --rm --publish 127.0.0.1:1883:1883 eclipse-mosquitto:2.0.22 mosquitto -c /mosquitto-no-auth.conf
cargo build --release
path/to/iof-conformance connector check path/to/iof-server -- target/release/iof-aws-shadow-adapter --broker 127.0.0.1:1883
```

### Run it against AWS IoT

No test touches an AWS account. To run the suite against a test account of your own, with AWS's own shadow service, make a certificate for it, attach a policy that lets the client IDs `iof-connector-*` and `iof-device-*` connect and lets them publish, subscribe and receive on `$aws/things/conformance-*/shadow/name/*`, and run:

```sh
scripts/try-against-aws.sh abc123-ats.iot.eu-west-1.amazonaws.com AmazonRootCA1.pem test.pem.crt test.pem.key
```

It leaves the shadows it wrote in the account.

## The stand-in

`iof-aws-shadow-stand-in --broker HOST:PORT` plays the shadow service for every thing's shadows on an MQTT broker such as Mosquitto, for tests only. It keeps each shadow in memory, merges each update, and publishes `update/accepted`, then `update/delta` while the desired and reported states differ, or `update/rejected` for a document that is not an update. Where AWS's documentation leaves it open, it publishes the most: a delta after every accepted update whose states differ ([decision](../../design/aws-shadow/decisions/2026-12-20-stand-in-on-mosquitto.md)). `--max-document-bytes N` makes it reject a larger update with 413, as AWS rejects one over its quota.

## Build and test

```sh
cargo test
cargo test --test conformance --test device_server --test tls -- --ignored
```

The first tests the documents and the topics against literal examples, how the connector handles each packet from the broker, the stand-in's answers, and the program's refusals. The second needs Docker, and starts Mosquitto by the digest the MQTT connector's `test-support` feature names, whose fake IoF its tests use too. Its `device_server` tests run the stand-in and the connector against a fake IoF, for a classic and a named shadow: a report reaches IoF and the set the device, a refusal reaches the device, the fields go to IoF, and a set over the limit is not written. Its `conformance` test builds `iof-server` from [`server/`](../../server) and the suite from [`tests/conformance`](../../tests/conformance), and runs the suite against the connector through its adapter. Its `tls` test makes a CA and certificates, starts Mosquitto with a listener that takes only clients with one of them, and carries a report and a set through it. `scripts/check.sh aws-shadow` runs both, the second when Docker is running and always in CI, with `cargo fmt`, `cargo clippy` and the licence check. `scripts/test-end-to-end-aws-shadow.sh` runs a device on `native_sim` in shadow mode through the stand-in and the connector to `iof-server`.
