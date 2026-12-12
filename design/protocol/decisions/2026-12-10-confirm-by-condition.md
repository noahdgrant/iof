# Protocol: a report says that a condition confirmed a flag

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-10 |
| Author | Noah Grant |
| Design | [protocol design](../../protocol.md) |
| Requirements | IOF-294 |

## Decision

A flag's state in a report may say, under key 5, that the agent confirmed it by the firmware developer's condition. The version stays `[2, 0]`, which no release has yet.

## Context

It adds to [a report carries the fields a device reports](2026-12-10-reported-field-values.md), which is proposed too. What counts towards a condition is in the [agent decision](../../agent/decisions/2026-12-10-confirm-by-condition.md).

## Alternatives

**A fifth flag state for a flag its condition confirmed.** It lost because an earlier server would not know the state, while it skips an unknown key and shows the flag confirmed.

## Consequences

A key an earlier server skips, so the version does not change for it. The [protocol design](../../protocol.md#report) says when it is sent.
