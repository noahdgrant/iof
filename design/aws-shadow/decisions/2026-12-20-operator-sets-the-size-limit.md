# AWS IoT Device Shadow: the operator sets the size limit

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-20 |
| Author | Noah Grant |
| Design | [AWS IoT Device Shadow design](../../aws-shadow.md#size) |
| Requirements | IOF-139 |

## Decision

The connector takes `--max-document-bytes`, with no default, and IoF sets no maximum of its own. A document over it is not published, and the connector logs the device, the document's size and the limit. A check-in document over it is dropped and logged. On the device, `CONFIG_IOF_MQTT_SHADOW_DOCUMENT_SIZE` bounds what the transport sends and takes, with no default either.

## Context

AWS caps a shadow document's size by a quota of its own, which it can change and which may differ by account. A limit written into IoF would be wrong for someone. A set that the service would reject is better refused where the connector can say which device and how large.

## Alternatives

- **No limit in the connector.** The service rejects the write, and the connector can log only the service's code, after the publish.
- **AWS's quota as the default.** It would be a value IoF would have to keep in step with AWS.
