---
name: iof-integrator
description: Write an IoF connector that carries flag sets and reports through a fleet's existing device server, and prove it with the connector conformance suite, as an IoF integrator. Use when asked to connect a device server, MQTT broker, LwM2M server or other device protocol to IoF, or to run the conformance suite against a connector.
---

# Write an IoF connector

<!-- x-release-please-start-version -->The words used here (flag set, report, integrator, connector, device server, check-in) mean what the [Terms of the requirements](https://github.com/noahdgrant/iof/blob/v0.2.0/requirements/iof.md#terms) say. The interface is in the [connector guide](https://github.com/noahdgrant/iof/blob/v0.2.0/docs/connector.md); follow it section by section. This page says what to get right and what to ask the person.<!-- x-release-please-end -->

## 1. Read before you write

<!-- x-release-please-start-version -->- The [connector guide](https://github.com/noahdgrant/iof/blob/v0.2.0/docs/connector.md) is the interface: read it whole before writing code.<!-- x-release-please-end -->
<!-- x-release-please-start-version -->- [Connector interface](https://github.com/noahdgrant/iof/blob/v0.2.0/design/protocol.md#connector-interface) in the protocol design is the rule the guide follows. When they seem to differ, the design wins; tell the person.<!-- x-release-please-end -->
<!-- x-release-please-start-version -->- A worked example in the device server's own protocol saves guessing: the [Leshan connector](https://github.com/noahdgrant/iof/blob/v0.2.0/connectors/lwm2m-leshan/README.md) for LwM2M, the [MQTT connector](https://github.com/noahdgrant/iof/blob/v0.2.0/connectors/mqtt/README.md), or the [Python example](https://github.com/noahdgrant/iof/blob/v0.2.0/connectors/tcp/README.md) for a line protocol.<!-- x-release-please-end -->

## 2. Ask the person

- Which device server, and how its devices are named in it, so the connector can map it to the agent's device ID.
- How the device server reaches a device and how a device's message reaches the connector, so flag sets and reports travel as the bytes they are.
<!-- x-release-please-start-version -->- Where the device server keeps its secrets, for the connector key. An operator makes the key, as in [step 1 of the guide](https://github.com/noahdgrant/iof/blob/v0.2.0/docs/connector.md#1-get-a-connector-key):<!-- x-release-please-end -->

```sh
iof key new my-connector connector
```

<!-- x-release-please-start-version -->- What the device server knows of a device that the device does not, such as a customer's tier, and whether the operator wants to target by it. The connector sends it as `fields` with the check-in, for fields an operator defines with `--connector`: every value each time, and no `fields` at all when it can't find them out, never `{}`. The guide's [step 2](https://github.com/noahdgrant/iof/blob/v0.2.0/docs/connector.md#2-make-the-check-in-call) has the rules.<!-- x-release-please-end -->

## 3. Keep the guide's rules

<!-- x-release-please-start-version -->A first connector most often breaks the guide's rules on the messages, in [how it works](https://github.com/noahdgrant/iof/blob/v0.2.0/docs/connector.md#how-it-works); on the key, in [step 1](https://github.com/noahdgrant/iof/blob/v0.2.0/docs/connector.md#1-get-a-connector-key); and on retries and order, in [step 3](https://github.com/noahdgrant/iof/blob/v0.2.0/docs/connector.md#3-act-on-the-answer). Check the connector's code against each rule there before running the suite, and tell the person which rule a choice of theirs would break.<!-- x-release-please-end -->

## 4. Prove it

<!-- x-release-please-start-version -->Write the adapter the [conformance suite](https://github.com/noahdgrant/iof/blob/v0.2.0/tests/conformance/README.md#the-adapter) drives the connector through, then run the suite against an unchanged `iof-server`, as [step 5 of the guide](https://github.com/noahdgrant/iof/blob/v0.2.0/docs/connector.md#5-prove-it-with-the-conformance-suite) installs them:<!-- x-release-please-end -->

```sh
iof-conformance connector check "$(command -v iof-server)" -- path/to/your-adapter
```

<!-- x-release-please-start-version -->The [suite's README](https://github.com/noahdgrant/iof/blob/v0.2.0/tests/conformance/README.md) says what each check tests and what its exit status means. Fix the connector, not the adapter, when a check fails for one of the guide's rules. Add the run to the connector's own tests, as the MQTT example's do.<!-- x-release-please-end -->
