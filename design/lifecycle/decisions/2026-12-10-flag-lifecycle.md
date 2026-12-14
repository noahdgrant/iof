# Flag lifecycle: what retiring does, and who says what is stale

| | |
|---|---|
| Status | Superseded by [closing flags with an outcome](2026-12-13-close-flags-with-an-outcome.md) |
| Date | 2026-12-10 |
| Author | Noah Grant |
| Design | [flag lifecycle design](../../lifecycle.md) |
| Requirements | IOF-263, IOF-264, IOF-265, IOF-266, IOF-267, IOF-268 |

## Decision

A retired flag keeps its row and is left out of every flag set. The caller says what is stale with each request for the report, and nothing is stored.

## Context

A flag's name must never be used again once it is retired, and IoF sets no default for what is stale.

## Alternatives

**A stored definition of stale for each project.** It would need its own permission, log entry and pages. It lost because the query is enough for a report that is read on demand, and a CI job can keep its own definition in its script.

**List a retired flag as killed in the set.** It lost because a set that leaves the flag out already turns it off, and would otherwise grow with every flag ever retired.

## Consequences

A retired flag's settings stay as a record, and an older server that read them would turn it on again.
