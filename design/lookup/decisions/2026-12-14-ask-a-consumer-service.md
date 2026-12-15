# Lookup service: IoF asks a service the consumer runs

| | |
|---|---|
| Status | Superseded by [field values from the connector or a plugin](2026-12-14-connector-fields-and-a-field-plugin.md) |
| Date | 2026-12-14 |
| Author | Noah Grant |
| Design | [lookup design](../../lookup.md) |
| Requirements | IOF-337 to IOF-347 |

## Decision

A project can register one HTTP service that answers what a device's fields are. A check-in that is due waits for its answer, up to a time the operator sets. With no answer a device keeps its last values, and a device with none gets off any flag that a group of looked-up fields turns off.

## Context

A device commonly knows only its ID, firmware version and hardware revision. Facts such as its release channel or its owner's tier are in the consumer's database, and until now someone had to copy them into IoF.

## Alternatives

The [design](../../lookup.md#alternatives-considered) has each one. The closest were to leave the consumer to push values, which every consumer would have to build, and to have IoF query the database itself, which needs a driver and credentials for each kind.
