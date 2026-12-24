# Write a connector

<!-- group: Connect devices -->

Carry the flag set from IoF to a device and the report back, through the device server your devices already use. The piece that does it is a connector, and this guide is for the integrator who writes one, for any device server and any device protocol, with no change to IoF. It covers the one call a connector makes, what to do with each answer, what the device side needs, and how to prove the connector with the conformance suite.

"Connector interface" in the [protocol design](../design/protocol.md#connector-interface) defines the call, its answers and the rules a connector keeps; this guide says how to meet them. The [Leshan connector](../connectors/lwm2m-leshan/README.md) is a worked example for LwM2M. Each release publishes it to Maven Central, so an integrator who runs Leshan adds it to the build instead of building it:

```xml
<dependency>
  <groupId>io.github.noahdgrant</groupId>
  <artifactId>iof-connector-leshan</artifactId>
  <version><!-- the release's version --></version>
</dependency>
```

The Java package stays `dev.iof.connector.leshan`.

`scripts/test-guides.sh` runs this guide's `sh` blocks against a server installed with the [install guide](install.md).

## How it works

At each check-in, when a device makes contact with its device server, the connector makes one HTTPS call to IoF, naming the device and carrying the report the device sent, if it sent one. IoF answers with a flag set for that device when it has one to send, and the connector passes it to the device.

Both messages are opaque bytes to a connector. It never reads, changes, stores or makes either one: the device's agent checks each flag set's signature, and IoF checks each report. So a connector needs no CBOR library and no key but its connector key.

## 1. Get a connector key

An operator creates one connector key for each connector, as in step 8 of the [install guide](install.md). The key is printed once, as the `key` of the answer:

```sh
IOF_CONNECTOR_KEY="$(iof key create my-connector connector | sed -n 's/.*"key": "\([^"]*\)".*/\1/p')"
```

Keep it where your device server keeps its secrets, never in the code or a log. It lets its holder read any device's flag set and send reports in any device's name, and it works on the check-in call alone: IoF refuses it on every other route, and a connector sends it on no other request.

## 2. Make the check-in call

```
POST /connector/v1/devices/{device_id}/check-ins
Authorization: Bearer <connector key>
Content-Type: application/json

{"report": "<base64>", "fields": {"tier": "standard"}}
```

- `{device_id}` is the device ID the firmware gives the IoF agent, percent-encoded. Your device server knows the device by its own name for it, such as the LwM2M endpoint name; mapping that name to the device ID is the connector's job. When the two differ, IoF answers 400, because the report names another device. Serve no device whose ID is empty, `.` or `..`: a proxy would read that path as another route.
- `report` carries the report the device sent, in base64 with padding (RFC 4648, section 4). When the device made contact with no report, leave it out.
- `fields` carries what your device server knows about the device and the device does not, such as a customer's tier, for the project's device fields defined as set by the connector (`iof field create device tier --connector --must-be-known`). That check-in's flag set follows them. Leave it out with no other member, and the body is `{}`.

  - Send every value you know each time: they replace every value the connector set for the device before, so a field you leave out has no value, and `{}` clears them all.
  - When you can't find them out, such as when your own database is down, leave `fields` out. The device keeps the values it has. Never send `{}` for "I don't know".
  - A name that is not such a field of the project is ignored, so one connector can serve projects that use different fields.
  - A value is text that is not empty and has no control character. When one value isn't, or `fields` is not an object, IoF takes none of them, keeps the device's values, writes why in its log, and still answers the check-in: a 400 would make you drop the report.
  - Send them when you call for a report too: they are applied even when IoF has seen the report before.
  - Each connector under `connectors/` has a place for them that sends none until you write it, such as `device_fields` in the [TCP connector](../connectors/tcp/README.md#fields) (IOF-350). Its README says where.

With `curl`, a check-in from a device with no report:

```sh
curl --fail-with-body -sS -X POST \
  -H "Authorization: Bearer $IOF_CONNECTOR_KEY" \
  -H "Content-Type: application/json" \
  -d '{}' \
  "$IOF_SERVER/connector/v1/devices/sensor-17/check-ins"
```

IoF has not seen `sensor-17` before, so it answers `200` with a flag set that turns nothing on and asks the device for a full report: `{"flag_set":"0oRGogEo..."}`. The device's next report, sent in its next check-in, tells IoF its firmware version and the flags it declares.

## 3. Act on the answer

The table of answers and the four rules a connector keeps are in [Connector interface](../design/protocol.md#connector-interface). Read them first; what follows is how to keep them, and why each one holds.

- **On 200,** pass the flag set, if the answer holds one, to the device while it is reachable: decode the base64 and send the bytes as they are. Don't keep a set to pass on later: the next check-in fetches the current one.
- **On 400,** tell the device, or the adapter that plays it, that IoF refused its report, and never send that report again: it will be refused every time.
- **On 401 or 403,** the key is wrong, revoked or not a connector key. Alert the connector's operator, and keep the reports you hold until you have a key IoF accepts.
- **On 429, 5xx or no answer,** keep the report and try again. Wait longer after each failure, and at least as many seconds as the answer's `Retry-After` gives, so a busy server is not made busier.
- **Call even with nothing to report,** because IoF may have a set for the device.
- **Keep the report until IoF answers 200 or 400.** Once your device server acknowledges a report, the agent counts it as delivered and does not send it again, so the connector is the only one holding it.
- **Send one device's reports one at a time, in order,** for example from one queue per device. IoF ignores a report older than one it has already recorded. Calls for different devices can run at the same time. [Over a poor link](poor-links.md) says what IoF guarantees when the link to the device delays, repeats or loses messages.

IoF answers each check-in within the server's request timeout, which its operator sets. Give your HTTP client a timeout of its own, and run the calls off your device server's own threads, so a slow IoF does not stall the devices.

Keep connections to IoF open and use them again, instead of opening one for each check-in. A new connection costs both sides a TLS handshake and round trips before the check-in starts, and when a whole fleet reconnects, thousands of them at once can make check-ins wait. Most HTTP clients do this for you if the connector makes one client when it starts and uses it for every call. The server closes a connection that has had no request for its request timeout, so a call on one you kept can end with no answer: send it again on a new connection, as for any call with no answer.

With several copies of the server, a kept connection stays on the copy it first reached. A load balancer that spreads connections and not requests then sends a new copy little until connectors reconnect, so choose one that spreads requests, or have the connector replace each connection now and then.

## 4. The device side

On the device, the IoF agent's transport carries the same two messages over your device protocol: it hands each flag set to the agent's core, takes the report the core has ready, and tells the core when the device server acknowledged it. "Agent core and transport" in the [protocol design](../design/protocol.md) gives the calls. For LwM2M, the Zephyr package's transport and the Leshan connector already agree on an object; for any other protocol, choose how the bytes travel, such as a topic or a resource of your own, and write the transport and the connector to match. A large flag set may arrive in pieces, and the transport passes it to the core only when it is whole. For LwM2M, a connector that writes a flag set block-wise also gives the set's whole size in Size1 on the first block; the rule and its reason are in "LwM2M transport and reference connector" in the [protocol design](../design/protocol.md#lwm2m-transport-and-reference-connector). The Leshan connector gives Size1 through Californium's block-wise layer.

## 5. Prove it with the conformance suite

The [connector conformance suite](../tests/conformance/README.md) checks the rules above against an unchanged `iof-server`. It runs your connector through an adapter, a small program you ship with it, that plays the devices: it starts your connector against a URL and key the suite gives it, makes simulated devices send reports, and says what each device received. The suite's README gives the adapter's JSON lines and every check.

With a Rust toolchain, install the suite and `iof-server` from crates.io and run the suite against your adapter:

<!-- guide-test: skip, the suite's own tests run it against a connector written from this guide -->
```sh
cargo install iof-conformance iof-server --locked
iof-conformance connector check "$(command -v iof-server)" -- path/to/your-adapter
```

Or build both from a checkout of the repository, with the Rust toolchain it pins:

<!-- guide-test: skip, the suite's own tests run it against a connector written from this guide -->
```sh
(cd server && cargo build --release --bin iof-server)
(cd tests/conformance && cargo build --release)
tests/conformance/target/release/iof-conformance connector check \
  server/target/release/iof-server -- path/to/your-adapter
```

It prints `pass <check>` or `fail <check>: <reason>` for each check, and exits 0 when the connector passes all of them. A connector that passes carries IoF's messages correctly.

## AWS IoT Device Shadow

A fleet whose devices keep an AWS IoT Device Shadow needs no connector of its own: the [AWS IoT Device Shadow connector](../connectors/aws-shadow/README.md) carries the set and the report in each thing's shadow, over the MQTT connection the device already holds to AWS IoT, and passes the conformance suite. The [design](../design/aws-shadow.md) says how. To set it up:

1. **Choose a shadow and a key.** Use a named shadow that holds nothing else, such as `iof`, and a key, such as `iof`. The devices and the connector take both; IoF sets no default. Each device's thing name is its device ID.
2. **Give the devices the shadow's topics.** On Zephyr, the MQTT transport's shadow mode takes them ([Zephyr guide](zephyr.md#7-or-connect-it-over-mqtt)). Each device's certificate is attached to its thing, and it connects with its thing name as its client ID, so the policy below can name its own topics with `${iot:Connection.Thing.ThingName}`.
3. **Attach a policy to the devices' certificates** that lets each device use its own shadow's topics and no other's. With `REGION` and `ACCOUNT` yours:

   ```json
   {
     "Version": "2012-10-17",
     "Statement": [
       {"Effect": "Allow", "Action": "iot:Connect",
        "Resource": "arn:aws:iot:REGION:ACCOUNT:client/${iot:Connection.Thing.ThingName}"},
       {"Effect": "Allow", "Action": "iot:Publish",
        "Resource": "arn:aws:iot:REGION:ACCOUNT:topic/$aws/things/${iot:Connection.Thing.ThingName}/shadow/name/iof/update"},
       {"Effect": "Allow", "Action": "iot:Subscribe",
        "Resource": [
          "arn:aws:iot:REGION:ACCOUNT:topicfilter/$aws/things/${iot:Connection.Thing.ThingName}/shadow/name/iof/update/delta",
          "arn:aws:iot:REGION:ACCOUNT:topicfilter/$aws/things/${iot:Connection.Thing.ThingName}/shadow/name/iof/update/accepted",
          "arn:aws:iot:REGION:ACCOUNT:topicfilter/$aws/things/${iot:Connection.Thing.ThingName}/shadow/name/iof/update/rejected"
        ]},
       {"Effect": "Allow", "Action": "iot:Receive",
        "Resource": [
          "arn:aws:iot:REGION:ACCOUNT:topic/$aws/things/${iot:Connection.Thing.ThingName}/shadow/name/iof/update/delta",
          "arn:aws:iot:REGION:ACCOUNT:topic/$aws/things/${iot:Connection.Thing.ThingName}/shadow/name/iof/update/accepted",
          "arn:aws:iot:REGION:ACCOUNT:topic/$aws/things/${iot:Connection.Thing.ThingName}/shadow/name/iof/update/rejected"
        ]}
     ]
   }
   ```

   Add these statements to the policy your devices already have; it keeps the rest of what they do.
4. **Make a certificate for the connector** and attach a policy that lets it connect as its client ID, subscribe to and receive every thing's `update/accepted` and `update/rejected`, and publish to every thing's `update`. A policy treats the `+` of a topic filter as a plain character, so the filter is the one the connector subscribes with:

   ```json
   {
     "Version": "2012-10-17",
     "Statement": [
       {"Effect": "Allow", "Action": "iot:Connect",
        "Resource": "arn:aws:iot:REGION:ACCOUNT:client/iof-connector"},
       {"Effect": "Allow", "Action": "iot:Publish",
        "Resource": "arn:aws:iot:REGION:ACCOUNT:topic/$aws/things/*/shadow/name/iof/update"},
       {"Effect": "Allow", "Action": "iot:Subscribe",
        "Resource": [
          "arn:aws:iot:REGION:ACCOUNT:topicfilter/$aws/things/+/shadow/name/iof/update/accepted",
          "arn:aws:iot:REGION:ACCOUNT:topicfilter/$aws/things/+/shadow/name/iof/update/rejected"
        ]},
       {"Effect": "Allow", "Action": "iot:Receive",
        "Resource": [
          "arn:aws:iot:REGION:ACCOUNT:topic/$aws/things/*/shadow/name/iof/update/accepted",
          "arn:aws:iot:REGION:ACCOUNT:topic/$aws/things/*/shadow/name/iof/update/rejected"
        ]}
     ]
   }
   ```

   The connector's certificate can then write any thing's shadow under that name, so keep its key as you keep the connector key. A principal that can write a shadow can at worst withhold a set or offer an older one, which the agent refuses: it trusts only a set's signature.
5. **Run the connector** with the account's data endpoint, the certificate and a [connector key](#1-get-a-connector-key). Set `--max-document-bytes` to AWS's shadow document size quota, or less; the README's [Size](../connectors/aws-shadow/README.md#size) says what it means for how many flags a set holds.

   ```sh
   IOF_CONNECTOR_KEY="$IOF_CONNECTOR_KEY" iof-aws-shadow-connector \
     --broker "$(aws iot describe-endpoint --endpoint-type iot:Data-ATS --query endpointAddress --output text):8883" \
     --client-id iof-connector --ca-file AmazonRootCA1.pem \
     --cert-file connector.pem.crt --key-file connector.pem.key --keep-alive-s 30 \
     --shadow-name iof --key iof --max-document-bytes 8192 --iof-url "$IOF_SERVER" \
     --retry-ms 1000 --retry-max-ms 60000 --timeout-ms 10000
   ```

For the classic shadow, give the connector `--classic-shadow`, and drop `name/iof/` from every topic above.

## Azure IoT Hub device twins

A fleet whose devices connect to Azure IoT Hub needs no connector of its own: the [Azure IoT Hub device twin connector](../connectors/azure-twin/README.md) carries the set and the report in each device's twin, over the MQTT connection the device already holds to IoT Hub, and passes the conformance suite. The [design](../design/azure-twin.md) says how. To set it up:

1. **Choose a key**, such as `iof`: the twin property IoF's messages go under. The devices and the connector take it; IoF sets no default. Each device's IoT Hub device ID is its device ID.
2. **Give the devices twin mode.** On Zephyr, the MQTT transport's twin mode speaks IoT Hub's twin topics ([Zephyr guide](zephyr.md#7-or-connect-it-over-mqtt)). Each device connects with its own key or certificate, as it does now, and may read and write only its own twin.
3. **Route the twin change events.** IoT Hub sends none until a route asks for them: add a route whose data source is *Device Twin Change Events* to the built-in endpoint, `events`, or to an Event Hubs of your own ([message routing](https://learn.microsoft.com/azure/iot-hub/iot-hub-devguide-messages-d2c)). Once a hub has any route, the built-in endpoint takes only what a route sends it, so if you read your devices' telemetry there and had no route before, add a route for it too.
4. **Give the connector a consumer group of its own** on that endpoint, so it competes with no other reader:

   ```sh
   az iot hub consumer-group create --hub-name HUB --name iof
   ```

5. **Take two connection strings.** The hub's, of a shared access policy with ServiceConnect, such as the `service` policy every hub has, lets the connector write any twin's desired properties; keep it as you keep the connector key. The endpoint's lets it read the events: for the built-in endpoint, its Event Hubs-compatible connection string, with the same policy.

   ```sh
   az iot hub connection-string show --hub-name HUB --policy-name service
   az iot hub connection-string show --hub-name HUB --policy-name service --default-eventhub
   ```

   A principal that can write a twin can at worst withhold a set or offer an older one, which the agent refuses: it trusts only a set's signature.
6. **Run the connector** with both strings and a [connector key](#1-get-a-connector-key). Set `--max-desired-bytes` within IoT Hub's limits on a string value and on the desired properties ([Device twin size](https://learn.microsoft.com/azure/iot-hub/iot-hub-devguide-device-twins#device-twin-size)), or less; the README's [Size](../connectors/azure-twin/README.md#size) says what it means for how many flags a set holds. The checkpoint file keeps how far it has read, so keep it across restarts.

   ```sh
   IOF_CONNECTOR_KEY="$IOF_CONNECTOR_KEY" \
   IOTHUB_CONNECTION_STRING="$(az iot hub connection-string show --hub-name HUB --policy-name service --query connectionString --output tsv)" \
   EVENTHUB_CONNECTION_STRING="$(az iot hub connection-string show --hub-name HUB --policy-name service --default-eventhub --query connectionString --output tsv)" \
     iof-azure-twin-connector --consumer-group iof --checkpoint-file /var/lib/iof/checkpoint.json \
     --key iof --max-desired-bytes 4096 --iof-url "$IOF_SERVER" \
     --retry-ms 1000 --retry-max-ms 60000 --timeout-ms 10000
   ```
