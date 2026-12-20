# AWS IoT Device Shadow: the envelope is in the Zephyr package

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-20 |
| Author | Noah Grant |
| Design | [AWS IoT Device Shadow design](../../aws-shadow.md#the-device-the-mqtt-transports-shadow-mode) |
| Requirements | IOF-62, IOF-83, IOF-137, IOF-138 |

## Decision

The shadow mode is part of the Zephyr MQTT transport, added to `struct iof_mqtt_config` by one field, `shadow`, null for the plain topics. The JSON and base64, the envelope, live in the Zephyr package's `src/document.c`, not in the agent's core, which does not change (IOF-83). The envelope takes a path of keys and knows nothing of AWS: the transport gives it `state`, `reported` and the key for a report and `state` and the key for a delta, and a device twin mode can give its own paths. `CONFIG_IOF_MQTT_SHADOW` builds it, and `CONFIG_IOF_MQTT_SHADOW_DOCUMENT_SIZE` bounds a document, with no default.

The firmware developer gives the shadow's topics, as on the plain topics, and the key. `IOF_MQTT_AWS_SHADOW(thing)` and `IOF_MQTT_AWS_NAMED_SHADOW(thing, shadow)` write their common start as a string literal, so the topics need no buffer in the transport.

## Context

The core sees only bytes: a set to check and a report to send. What wraps them is the link's business, as the LwM2M object and the MQTT topics are.

## Alternatives

- **The envelope in the core.** Every port would build JSON it does not use, and the core would change for one link.
- **The transport building the topics from the thing and shadow names.** It needs a buffer for the longest names, which the transport would have to bound.
- **A JSON library**, such as Zephyr's `json.h`. Its descriptors are fixed at build time, and the key is set at run time.
- **Zephyr's base64 decoder**, `sys/base64.h`, in place of the envelope's own. It refuses JSON's `\/` escape, which a JSON encoder may write for each `/` of the base64, and takes what the service never sends: spaces, newlines and missing padding. It also needs a buffer of its own for what it writes, where the envelope's decoder writes the set over the text it reads, by design, since the bytes never run ahead of the text: the delta's buffer holds the set, and no second buffer the size of a set is needed. The envelope's decoder is a short loop, tested on the cases the service sends and those it does not.
