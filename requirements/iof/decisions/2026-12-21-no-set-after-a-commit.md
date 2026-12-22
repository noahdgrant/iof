# Requirements: a check-in that runs out of time after it has committed gets no set

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-21 |
| Author | Claude, for Noah Grant |
| Requirements | IOF-15, IOF-53, IOF-409 |
| User stories | S1, S4, S12 |

## Decision

A check-in that runs out of its database wait after the server has committed part of it, its report or its decision, is answered 200 with no set, `200 {}`, which the protocol already allows. The device keeps the set it holds and gets the current set at its next check-in.

IOF-15 and IOF-53 are amended in place, keeping their IDs: each says the device gets the current set at its next check-in, except after such an answer, when it gets it at the check-in after.

## Context

A server past what it can serve refuses with 503 what it cannot serve in time, and never answers 503 to a check-in that has applied anything (IOF-409), since a connector takes a 503 as nothing applied. A check-in with a field source commits its report before it asks the source, and one with a signing service commits its decision before the signer answers. If either then runs out of time, it can give no new set, and the stored one is not safe to serve: it may be from before a disable. As they were written, IOF-15 ("applies the current flag set at its next check-in") and IOF-53 ("reaches each one at its next check-in") left no room for that answer. The [server decision](../../../design/server/decisions/2026-12-21-turns-by-project-and-refusing-overload.md) says how the server gets there.

## Alternatives

**Serve the stored set.** It is checked only against what the device holds or refused, not against the flags as they are now, so it could turn a disabled flag back on.

**Answer 503.** The connector would treat the check-in as not applied when its report was, and send it again.

**Wait past the budget to finish.** That is the collapse IOF-409 is there to stop.
