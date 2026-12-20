# Azure IoT Hub device twins: twin mode beside shadow mode in the Zephyr transport

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-20 |
| Author | Noah Grant |
| Design | [Azure IoT Hub device twin design](../../azure-twin.md#the-device-the-mqtt-transports-twin-mode) |
| Requirements | IOF-62, IOF-83, IOF-137, IOF-138, IOF-140 |

## Decision

Twin mode is a second document mode of the Zephyr MQTT transport, beside shadow mode: `CONFIG_IOF_MQTT_TWIN`, `CONFIG_IOF_MQTT_TWIN_DOCUMENT_SIZE` with no default, and `twin` in `struct iof_mqtt_config`. Both modes select a hidden `CONFIG_IOF_MQTT_DOCUMENT`, which builds `src/document.c` and the shared buffers, the remembered set and the wait for the service's answer, sized to the larger of the two settings. A configuration gives at most one of `shadow` and `twin`; both is `-EINVAL`, and a twin in a build without the mode is `-ENOTSUP`.

## Context

The two services differ in their topics and in how they answer, but not in what the transport must do: wrap the report in JSON, wait for the service's answer before delivering, take the set from a document, and drop a repeated set. One mode for each service keeps each one's topics plain to read, and the shared code keeps their rules the same.

## Alternatives

- **A transport of its own.** It would copy the connection handling, the check-in policy and the envelope, and the two would drift.
- **One generic document mode configured by topic patterns.** IoT Hub's answers carry their status and request ID in the topic, which no pattern of the shadow mode's kind expresses; the configuration would be harder to get right than the code it saves.
