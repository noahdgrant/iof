# Protocol: late and repeated reports are not applied

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-10 |
| Author | Noah Grant |
| Design | [protocol design](../../protocol.md), [server design](../../server.md) |
| Requirements | IOF-279, IOF-280, IOF-281, IOF-282 |

## Decision

IoF ignores a repeat of the last report and a report taken before it. A report carries a take number under key 9, which orders takes under one sequence number, restarts included. A full report older than the last recorded is applied only when it holds a newer set, and IoF asks for a full report when such a report has sequence number 0. A changes-only report takes no flag out of reverted without a retry. So that a reset device with other keys is still reached, an ignored full report from 0 adds its key IDs to the record, and while a full report is asked for, an older report that refuses the current set records that refusal and its key IDs. The version stays `[2, 0]`: an older server ignores the new key, and an older agent sends none. The rules are in [Over a poor link](../../protocol.md#over-a-poor-link).

## Context

IoF accepted any full report, so a late or repeated copy of an old one replaced a newer record, and a repeat cancelled an operator's request for a full report. Of two takes of one report, the older could arrive last and stand.

## Alternatives

**A flash write at every take**, to number takes. It lost to the wear: a boot number saved once, with a count held in memory, orders them as well.

**Ignore every older full report.** It lost because a factory-reset device starts its sequence again and would not be heard.

**Take nothing from an ignored report.** It lost because IoF would keep signing with a key the reset device does not hold, until its numbers passed the recorded one.
