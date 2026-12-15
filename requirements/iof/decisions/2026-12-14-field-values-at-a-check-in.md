# Requirements: IoF takes a device's field values at its check-in

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-14 |
| Author | Noah Grant |
| Design | [lookup design](../../../design/lookup.md) |
| Requirements | IOF-337 to IOF-352, IOF-261, IOF-301 |

This replaces [IoF looks up a device's field values](2026-12-14-look-up-field-values.md).

## Decision

A device's field values can come with the connector's check-in, or from a plugin that IoF calls during it. Asking a service the consumer runs is a first-party plugin. A device that may be excluded by a value IoF does not have is treated as excluded, for each field the operator says must be known.

IOF-348 to IOF-352 are new. IOF-337 to IOF-347 keep their IDs and change: the server asks no service itself, and what was said of the lookup service is now said of a field plugin or of the lookup plugin. IOF-343 now covers any field marked as one that must be known. IOF-261 and IOF-301 let a connector's key set the fields of IOF-348 too.

## Context

An operator wants to roll a flag out to one release channel and leave out some customers. A device commonly knows neither. The consumer's gateway or database does.

## Alternatives

**Keep the lookup service in the server.** Nothing to install, and the core grows an HTTP client, settings and state for one way of finding values (IOF-197).

**Take values from the connector only.** Enough where the gateway knows them, and every other consumer must change its connector.
