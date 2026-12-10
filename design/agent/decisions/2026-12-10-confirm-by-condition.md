# Agent: confirm a flag on a condition the firmware developer set

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-10 |
| Author | Noah Grant |
| Design | [agent design](../../agent.md) |
| Requirements | IOF-291, IOF-292, IOF-293, IOF-294 |

## Decision

The agent confirms a flag that has read on once a condition the firmware developer set holds: powered-on seconds, boots with no crash, or both. Every revert still applies until then, and IoF has no default.

## Context

A firmware may have no confirm call for every flag yet, so those flags would stay on trial for ever, and turning revert off would give up what IoF is for.

## Alternatives

**Confirm a flag that was never read once its time passes.** Matches the words "since the flag turned on" with less state. It lost because the first run of the behaviour would then have no revert.

**One record holding the powered-on time for every flag.** One write per interval instead of one per counting flag. It lost to the extra state: a count each flag starts from, which a damaged record or an update must keep right.

## Consequences

A flag's record grows by eight bytes in a build with a condition, which its piece must fit, and the counts cost flash writes until the flag is confirmed. A condition shorter than the time a fault takes to appear confirms a bad flag, which then needs a kill. The [agent design](../../agent.md#confirming-by-condition) says what counts.
