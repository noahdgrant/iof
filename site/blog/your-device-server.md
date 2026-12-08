+++
title = "Feature flags over the device server you already run"
date = 2026-12-08
description = "IoF opens no new connection to your devices. A connector in your device server carries flag sets down and reports back."
draft = true
+++

Your devices already connect to something: an LwM2M server, an MQTT broker, a gateway, a server of your own. IoF (Internet of Flags) calls that your **device server**, and it sends feature flags through it.

The device gets no added connection and no new server registration. The [requirements](../../requirements/iof/v2.1.md) rule out a device server of IoF's own: devices already talk to one, and a second connection buys nothing. It would still cost something. The [MQTT design](../../design/mqtt/v1.md), for one, turns down a client of IoF's own because it would double the connections, the broker sessions and the keep-alive traffic the fleet pays for.

## What a connector does

A **connector** is the code that joins your device server to IoF. IoF has two messages, a flag set going down and a report coming back, and to a connector both are opaque bytes.

```mermaid
sequenceDiagram
    participant D as Device
    participant C as Device server + connector
    participant I as IoF server
    D->>C: check-in
    C->>I: POST check-ins {}
    I-->>C: {flag_set}
    C->>D: flag set
    D->>C: report
    C->>I: POST check-ins {report}
    I-->>C: {}
```

At each **check-in**, which is a device making contact with its device server, the connector makes one HTTPS call:

```text
POST /connector/v1/devices/{device_id}/check-ins
Authorization: Bearer <connector key>

{"report": "<base64>"}        or  {}
200 {"flag_set": "<base64>"}  or  200 {}
```

That is the whole [connector interface](../../design/protocol/v1.2.md#connector-interface). It has four rules:

1. Call at each check-in and for each report.
2. Keep a report until IoF answers 200 or 400.
3. Send one device's reports in order, one request at a time.
4. Pass both messages unaltered.

A connector needs no CBOR library and no signing key. The device verifies each flag set's signature, and IoF checks each report. The one secret a connector holds is its connector key, which works on this call and no other.

IoF never pushes. A change, a kill included, waits for the device's next check-in. In return, IoF needs no route into your device server.

## LwM2M, with Leshan

The reference connector is for [Eclipse Leshan](https://github.com/eclipse-leshan/leshan) 2.0.0-M18, which is a milestone release of Leshan. It is a Java library that you attach to your own Leshan server.

It is **not on Maven Central yet**, so build it from a checkout of the repository, with the JDK that `connectors/leshan/.java-version` names:

```sh
cd connectors/leshan
./mvnw install
```

That puts `io.github.noahdgrant:iof-connector-leshan` in your local Maven repository, for your server's build to depend on.

You add IoF's object to your model provider, then attach:

```java
List<ObjectModel> models = new ArrayList<>(ObjectLoader.loadDefault());
models.add(IofConnector.objectModel(objectId));
LeshanServer server = new LeshanServerBuilder()
        .setObjectModelProvider(new VersionedModelProvider(models))
        // ... your endpoints and security
        .build();

IofClient iof = new IofClient(URI.create("https://iof.example"), connectorKey,
        timeout, attempts, firstWait);
IofConnector connector = IofConnector.attach(server, objectId, iof,
        Executors.newCachedThreadPool());
server.start();
```

You choose every value, the object ID included. It must match the one in the firmware.

The object has two resources: the server writes the flag set to one, and the report is read from the other. A registration or registration update is the check-in, so a connected device sends nothing extra to ask for changes. A report travels the way your LwM2M version allows:

- **LwM2M 1.1:** the device uses Send. With nothing to report, IoF adds no message to the link.
- **LwM2M 1.0:** the connector observes the report after each registration, and the device notifies. That observation is one extra exchange per registration.

On the device, the [Zephyr package](../../docs/zephyr.md#5-connect-it-to-the-lwm2m-client) adds the object to your application's own LwM2M client. It is the one LwM2M agent transport IoF has.

Three things to know before you rely on it:

- The device ID IoF sees is the LwM2M endpoint name. Give the agent the same string. If they differ, IoF refuses every report.
- Reports that IoF hasn't answered are held in memory. A restart of your Leshan server loses them.
- When IoF refuses the connector key, the connector logs an error and stops calling. Call `resume` with a client that has a good key.

The [connector's README](../../connectors/leshan/README.md) has the rest.

## MQTT

For a fleet on MQTT, the broker and a connector together are the device server. The [MQTT example connector](../../connectors/mqtt-example/README.md), written in Rust, uses three topics per device, under a root you name:

| Topic | Who publishes | Payload |
|---|---|---|
| `ROOT/<device ID>/check-in` | The device | The report, or nothing |
| `ROOT/<device ID>/flag-set` | The connector | The flag set, as IoF signed it |
| `ROOT/<device ID>/refusal` | The connector | Nothing: IoF refused a report |

The agent has an MQTT transport that uses your application's own client, in the [Zephyr package](../../docs/zephyr.md#7-or-connect-it-over-mqtt) and in the [POSIX layer](../../agent/ports/posix/include/iof/mqtt.h) for Linux and NuttX. The two are not equally proven. The POSIX one has been tested against a fake MQTT client, not yet against a broker or the MQTT connector.

MQTT has no registration update to ride on, so a check-in is a publish your firmware chooses to make. How often is your trade of data against delay.

It is an example, not something to put in front of a fleet. It connects to the broker with no TLS and no password. Your broker has to stop one device publishing or subscribing as another.

## A serial link, and your own protocol

If your devices speak something IoF has no transport for, you write two small pieces: an agent transport in the firmware and a connector at the device server. The IoF server and the agent core stay as they are. The [custom protocol guide](../../docs/custom-protocol.md) lists what the two sides must agree on:

- what counts as a check-in,
- how a whole message is cut out of the stream,
- how damage is found,
- what an acknowledgement means,
- how the device is named.

The worked example answers them for a serial link:

| Question | The serial example's answer |
|---|---|
| Check-in | A CHECKIN frame at a period the firmware sets |
| Cutting messages out | A delimiter byte, escaped inside a frame, and a length |
| Damage | A CRC-16 on every frame. A bad frame is dropped |
| Acknowledgement | An ACK per frame, sent once the connector has queued it |
| Naming | A HELLO frame with the device ID comes first |

Take care over the acknowledgement. Once your device server acknowledges a report, the agent drops it, and the connector holds the only copy.

The [serial connector](../../connectors/serial-example/README.md) is Python with only the standard library. The [agent transport](../../agent/examples/serial/README.md) is there for Zephyr, FreeRTOS, bare metal and Rust. Like the MQTT one, it is an example: the link has no device authentication and no encryption.

## The conformance suite

To test your connector, use the [conformance suite](../../connectors/conformance/README.md). It runs a real, unchanged `iof-server` and plays your devices through an **adapter**, a small program you ship with the connector. The two talk in JSON lines, so your connector can be in any language.

The suite and the server are **not on crates.io yet**, so build both from a checkout, with a Rust toolchain. From the top of the repository:

```sh
(cd server && cargo build --release -p iof-server)
(cd connectors/conformance && cargo build --release)
connectors/conformance/target/release/iof-conformance connector check \
    server/target/release/iof-server -- path/to/your-adapter
```

It makes five checks:

| Check | Passes when |
|---|---|
| `bytes-unchanged` | The report and the flag set arrive exactly as sent |
| `device-id` | Each device's report goes under its own ID, and it gets its own set |
| `key-only-on-check-in` | The connector key is sent on no other request |
| `refusal-not-retried` | A refused report reaches the device as a refusal, and is sent once |
| `unavailable-retried` | After two 503 answers, the report still gets through |

A pass is not the whole contract. The suite has no check for the order of one device's reports, or for stopping on 401 or 403. Test those yourself.

The MQTT and serial example connectors pass it in the repository's own tests. **The Leshan connector doesn't run it:** it has no adapter. It is tested against Leshan clients on LwM2M 1.0 and 1.1 with a fake IoF. `scripts/test-end-to-end.sh` also runs it between a Zephyr device on `native_sim` and a real `iof-server`, as the [protocol design's validation](../../design/protocol/v1.2.md#validation) asks.

## What it costs you

- **A connector to run.** One comes ready for Leshan. For BLE devices reached through an Android phone, the [phone gateway library](../../connectors/phone/README.md) makes your app the connector. It isn't published to a package repository yet, so you add its sources or build the jar, and no test runs its Android code. For anything else you write one, or adapt an example. IoF includes none for AWS IoT or Azure IoT Hub.
- **Trust in the connector.** Reports are not signed. Whoever controls a connector or its key can report false status, read any device's flag set, and delay or drop sets, kills included. They can't make or alter a flag set. See [protocol security](../../design/protocol/v1.2.md#security).

## Try it

The [quickstart](../../docs/quickstart.md) runs a server, the serial connector and a simulated device on your own machine, and turns a flag on. It needs no hardware.
