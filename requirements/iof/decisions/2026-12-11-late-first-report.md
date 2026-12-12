# Requirements: what late and repeated reports may still change

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-11 |
| Author | Noah Grant |
| Design | [protocol design](../../../design/protocol.md) |
| Requirements | IOF-280, IOF-281 |

## Decision

IOF-281 gains one exception: IoF may ask for a full report when a full report numbered 0 arrives late or again. IOF-280 gains one with it: that report's key IDs may be added to those IoF has for the device. No version or flag state changes, and the change log gains no entry.

IOF-280 gains one more: a late copy of a refusal for a signature, taken before the device's keys changed, may put the old key IDs back while a full report is asked for, and show a set as refused, until the device's next report that lists its keys. The rules are in [Over a poor link](../../../design/protocol.md#over-a-poor-link).

IOF-280 gains one for a report with no take number, as an agent of an earlier release sends: of two takes under one sequence number, the older may be applied when it arrives last, and IoF may show its state. IoF still leaves a reverted flag off (IOF-30). The rules are in the same section of the design.

## Context

A device that lost its store starts its sequence again, and its first full report reads the same as a late copy of the first report it ever sent. It may also hold other signing keys than before (IOF-135). A refusal for a signature names no set, so an old one from a device with other keys reads like one from a reset device.

Released agents send no take number, and the server works with them (IOF-108).

## Alternatives

**Ignore such a report entirely.** It lost because a reset device would not be heard until its sequence passed the recorded one.

**Apply it as a reset.** It lost because a late copy would then replace newer state.

**Ignore a second take under one sequence number from an agent with no take number.** It lost because the later take, which says what changed since, would be ignored too.
