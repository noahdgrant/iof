# Azure IoT Hub device twins: the operator sets the size limit

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-20 |
| Author | Noah Grant |
| Design | [Azure IoT Hub device twin design](../../azure-twin.md#size) |
| Requirements | IOF-138, IOF-140 |

## Decision

The operator sets `--max-desired-bytes`, which has no default and no maximum. A set whose desired patch is over it is not written and is logged with the device, both sizes and the limit. On the device, `CONFIG_IOF_MQTT_TWIN_DOCUMENT_SIZE` has no default either. The guides name IoT Hub's limits on a string value and on the desired properties, and link Microsoft's pages, rather than fix a number in code.

## Context

IoT Hub's limits depend on the hub and may change, and a wrong default would either refuse sets the hub takes or send ones it refuses. The operator knows their hub.

## Alternatives

- **A default of IoT Hub's documented limit.** It would be wrong the day the limit changes, and unsafe to trust.
- **No limit, leaving IoT Hub to refuse.** The refusal is a 400 the connector logs anyway, but the limit says in the log why the device kept its set.
