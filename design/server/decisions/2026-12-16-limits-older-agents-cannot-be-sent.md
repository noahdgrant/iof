# Server: limits an older agent can't be sent, in decision hooks and narrowing

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-16 |
| Author | Noah Grant |
| Design | [server design](../../server.md#narrowing-limits), [decision hooks design](../../decision-hooks.md#what-is-asked-about), [requirements decision](../../../requirements/iof/decisions/2026-12-16-dotted-versions.md) |
| Requirements | IOF-98, IOF-221, IOF-370, IOF-371, IOF-372 |

## Context

A range end may have any number of numbers (IOF-98). An agent before protocol version [2, 1] reads only ends of three numbers, so IoF leaves a flag whose limits hold a longer end out of that agent's set, and the flag is off there whatever its limits say. Comparing limits as versions alone misses this. Changing `1.0.0..1.2.3.4` to `1.0.0..1.2.0` admits fewer versions, yet it turns the flag on for every such agent on 1.1.0. A decision hook would not be asked, and narrowing many flags, which only moves devices toward off and asks no hook, would turn devices on.

## Decision

- **A change of a flag's limits is asked about** when an agent before [2, 1] can be sent the new firmware limits and not the old, as well as when the new limits admit a version or revision the old did not.
- **Narrowing many flags refuses such a change** with 409, naming each flag: agents before [2, 1] can't be sent its current limits, so it is off on them, and the refusal says to change the flag's limits instead, which asks the hooks. Nothing is narrowed. Its preview refuses the same.
- **Creating a flag from a template narrows as before.** A new flag turns nothing on until a setting does, so its limits narrow whatever an older agent can be sent.

That an agent before [2, 1] matches a range only to a firmware version of three numbers needs nothing here: it only takes versions away.

## Alternatives

**Put the narrowing to the decision hooks.** It would let the change through where a hook allows it, at the cost of a narrowing that sometimes asks and sometimes does not. A narrowing that only narrows, and a change of limits that is asked about, keep one rule for each.
