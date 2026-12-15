# Platforms: the bare metal clock counts from the first poll

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-14 |
| Author | Noah Grant |
| Design | [platforms design](../../platforms.md) |
| Requirements | IOF-92, IOF-93, IOF-148 |

## Decision

The bare metal layer takes the count its first `iof_baremetal_poll` passes as 0, and its `uptime_s` is the milliseconds since that poll. The firmware's count may start at any value.

## Context

The layer read the count as the milliseconds since the firmware started. A count that starts elsewhere, such as a computer's uptime, was added whole to the time without server contact at each start, so powered-off time counted toward the limit (IOF-92).

## Alternatives

**Every firmware subtracts its own starting count.** The layer stays as it was. It lost because a firmware that forgets reverts flags on trial for lost contact, and nothing tells it why.

## Consequences

Time between the firmware's start and its first poll does not count toward the limit.
