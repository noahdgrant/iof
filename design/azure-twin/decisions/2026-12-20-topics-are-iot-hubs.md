# Azure IoT Hub device twins: the twin topics are IoT Hub's, fixed in the transport

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-20 |
| Author | Noah Grant |
| Design | [Azure IoT Hub device twin design](../../azure-twin.md#the-device-the-mqtt-transports-twin-mode) |
| Requirements | IOF-138, IOF-140 |

## Decision

In twin mode the transport uses IoT Hub's topics, fixed in its code, and `check_in_topic` and `flag_set_topic` must be null; `iof_mqtt_init` gives `-EINVAL` otherwise. Twin topics match by their start and the transport reads `$rid` from the query part; the plain and shadow modes keep exact matching. The firmware developer gives only the key, which has no default (IOF-138). The application sets the client ID and the user name IoT Hub expects, as it sets its credentials.

## Context

IoT Hub's twin topics name no device and never change, and their query part varies with each request. A topic the developer could set would only be a way to get it wrong.

## Alternatives

- **Topics in the configuration, as in shadow mode.** Every value but one would fail against IoT Hub.
- **The transport setting the user name.** It is part of the connection, which the application owns with its credentials; the transport never touches the connection's settings in any mode.
