# Flag lifecycle: a closed flag answers for firmware that still declares it

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-13 |
| Author | Noah Grant |
| Design | [flag lifecycle design](../../lifecycle.md) |
| Requirements | IOF-71, IOF-94, IOF-263, IOF-264, IOF-265, IOF-266, IOF-267, IOF-268 |

## Decision

A flag's state is `active`, `kept` or `dropped`, moved by one route, `PUT /v1/flags/{name}/state`. A closed flag keeps its row and its settings. One closed as kept is listed on in the set of every device that declares it, after the kill, the limits and the reverts that any flag answers to. One closed as dropped is left out of every set. Lifting the kill of a closed flag keeps its settings.

The warnings of a closing are counts the preview route answers, not a refusal. Deleting stays, with `flags.delete`, and closing gets `flags.close`. A deleted flag that any device ever declared keeps its row, so its name and identifier stay taken.

The stale report stays as decided before: the caller says what is stale with each request, and nothing is stored.

In a database that has the old states, `made_default` and `deprecated` become `active`, which changes nothing on any device, and `retired` becomes `dropped`.

## Context

The [requirements decision](../../../requirements/iof/decisions/2026-12-13-close-flags-with-an-outcome.md) replaces four states with active and closed. It supersedes [the earlier lifecycle decision](2026-12-10-flag-lifecycle.md), which decided what retiring does.

## Alternatives

**Close as kept by setting the flag on for all devices and clearing its other settings.** It needs no new step in resolution. It lost because reopening could not return the settings, and a device's own off setting would have to be deleted to be overridden.

**List a dropped flag as killed.** It lost because a set that leaves the flag out already turns it off, and would otherwise grow with every flag ever dropped.

**Turn made default flags into kept ones when a database is migrated.** It lost because that turns a flag on for devices its settings leave off, and off is the safe state.

## Consequences

A flag closed as kept stays in the flag set of every device that declares it until the firmware drops it. An older server that read the database would resolve a closed flag by its settings.
