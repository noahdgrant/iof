# Requirements: IoF looks up a device's field values

| | |
|---|---|
| Status | Superseded by [field values at a check-in](2026-12-14-field-values-at-a-check-in.md) |
| Date | 2026-12-14 |
| Author | Noah Grant |
| Design | [lookup design](../../../design/lookup.md) |
| Requirements | IOF-337 to IOF-347 |

## Decision

IoF can get a device's field values from a service the consumer runs, so that targeting follows the consumer's own records without copying them. The fields are the consumer's to name. A device that may be excluded by a value IoF has not yet got is treated as excluded.

IOF-337 to IOF-347 and the user story S17 are new.

## Context

An operator wants to roll a flag out to one release channel and leave out some customers. A device commonly knows neither. The consumer's database does, and changes as devices are added.

## Alternatives

**Only push.** The API and import take values already. Each consumer then builds a job to keep them current, and a new device is unknown until it runs.

**The device reports them** (IOF-260). It can't report what it does not know.
