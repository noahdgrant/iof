# Field values at a check-in: the connector sends them, or a plugin supplies them

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-14 |
| Author | Noah Grant |
| Design | [lookup design](../../lookup.md) |
| Requirements | IOF-337 to IOF-352, IOF-261, IOF-301 |

This replaces [a lookup service in the server](2026-12-14-ask-a-consumer-service.md).

## Decision

A connector's check-in may carry a device's field values, for fields defined as set by the connector. A plugin granted as a project's field source is called during the check-in and may supply values, for fields defined as set by a plugin. Asking an HTTP service the consumer runs is a first-party plugin, not part of the server. A field can be marked as one that must be known, and a device with no value for it gets off any flag that a group of that field turns off. A check-in that first records a device queues an event.

## Context

A device commonly knows only its ID, firmware version and hardware revision. The gateway that calls IoF often knows more, and where it does not, the consumer's systems do. The server had been going to ask an HTTP service itself. The same can be done by a plugin once IoF can call one during a check-in, which other consumers can then use for sources IoF does not know.

A plugin in the check-in's path costs time on every check-in of its project. A consumer chooses that by granting one.

## Alternatives

The [design](../../lookup.md#alternatives-considered) has each one. The closest were to keep the lookup service in the server, and to take values from the connector only.
