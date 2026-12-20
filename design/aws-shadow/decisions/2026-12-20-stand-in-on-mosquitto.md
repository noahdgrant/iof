# AWS IoT Device Shadow: tests use a stand-in on Mosquitto

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-20 |
| Author | Noah Grant |
| Design | [AWS IoT Device Shadow design](../../aws-shadow.md#validation) |
| Requirements | IOF-139 |

## Decision

Tests never touch a real AWS account. The crate's `iof-aws-shadow-stand-in` is an MQTT client of a Mosquitto broker that plays the shadow service on the shadow's topics: it keeps each shadow in memory, merges each update, and publishes `update/accepted`, `update/delta` and `update/rejected` as AWS documents them. Where the documentation leaves something open it takes the reading that costs the devices most: it publishes a delta after every accepted update whose desired and reported states differ. It rejects a document that is not a JSON object with a `state` object, and one larger than its own `--max-document-bytes` when given. The Docker tests, the conformance test and the end-to-end test run it. A person runs the connector against a test account of their own with a script, never in CI.

## Context

The service is AWS's, and an account in CI would need credentials and cost money. The MQTT side, the topics and the documents, is what the connector and the device depend on, and Mosquitto routes `$aws/...` topics like any other when the filter names its first level.

## Alternatives

- **A mock of the broker in the tests.** It would not prove the topic filters on a real broker.
- **AWS's own local tools.** None plays the shadow service over MQTT.
