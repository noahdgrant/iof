# Server: show that a flag's condition confirmed it

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-10 |
| Author | Noah Grant |
| Design | [server design](../../server.md) |
| Requirements | IOF-294 |

## Decision

`device_flags` records that the agent confirmed a flag by its condition, and a device's flag shows it as `confirmed_by_condition` in the API, the `iof` tool, the MCP server and the web UI.

## Context

It stores and shows what the [protocol decision](../../protocol/decisions/2026-12-10-confirm-by-condition.md) reports.

## Alternatives

**Show it in the web UI alone, from the stored report.** It lost because every operator action and view is also in the API, from which the `iof` tool and the MCP server read.

## Consequences

A migration adds a column to `device_flags` in SQLite and in PostgreSQL, which stays if the change is reverted.
