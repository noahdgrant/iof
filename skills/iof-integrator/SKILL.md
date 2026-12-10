---
name: iof-integrator
description: Write an IoF connector that carries flag sets and reports through a fleet's existing device server, and prove it with the connector conformance suite, as an IoF integrator. Use when asked to connect a device server, MQTT broker, LwM2M server or other device protocol to IoF, or to run the conformance suite against a connector.
---

# Write an IoF connector

The words used here (flag set, report, integrator, connector, device server, check-in) mean what the [Terms of the requirements](../../requirements/iof.md#terms) say. The interface is in the [connector guide](../../docs/connector.md); follow it section by section. This page says what to get right and what to ask the person.

## 1. Read before you write

- The [connector guide](../../docs/connector.md) is the interface: read it whole before writing code.
- [Connector interface](../../design/protocol/decisions/2026-12-10-reported-field-values.md#connector-interface) in the protocol design is the rule the guide follows. When they seem to differ, the design wins; tell the person.
- A worked example in the device server's own protocol saves guessing: the [Leshan connector](../../connectors/leshan/README.md) for LwM2M, the [MQTT example](../../connectors/mqtt-example/README.md), or the [Python example](../../connectors/python-example/README.md) for a line protocol.

## 2. Ask the person

- Which device server, and how its devices are named in it, so the connector can map it to the agent's device ID.
- How the device server reaches a device and how a device's message reaches the connector, so flag sets and reports travel as the bytes they are.
- Where the device server keeps its secrets, for the connector key. An operator makes the key, as in [step 1 of the guide](../../docs/connector.md#1-get-a-connector-key):

```sh
iof key new my-connector connector
```

## 3. Keep the guide's rules

A first connector most often breaks the guide's rules on the messages, in [how it works](../../docs/connector.md#how-it-works); on the key, in [step 1](../../docs/connector.md#1-get-a-connector-key); and on retries and order, in [step 3](../../docs/connector.md#3-act-on-the-answer). Check the connector's code against each rule there before running the suite, and tell the person which rule a choice of theirs would break.

## 4. Prove it

Write the adapter the [conformance suite](../../tests/conformance/README.md#the-adapter) drives the connector through, then run the suite against an unchanged `iof-server`, as [step 5 of the guide](../../docs/connector.md#5-prove-it-with-the-conformance-suite) installs them:

```sh
iof-conformance connector check "$(command -v iof-server)" -- path/to/your-adapter
```

The [suite's README](../../tests/conformance/README.md) says what each check tests and what its exit status means. Fix the connector, not the adapter, when a check fails for one of the guide's rules. Add the run to the connector's own tests, as the MQTT example's do.
