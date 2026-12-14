# Web UI: the session says how often pages read again

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-14 |
| Author | Noah Grant |
| Design | [web UI design](../../ui.md) |
| Requirements | IOF-319 |

## Decision

`GET /api/session` answers with `refresh_seconds`, from the server's `[ui]` table. The application reads everything it shows again that often, the session included, so a page does not choose its own time or forget to. Not on that timer are the numbers in a confirmation, what a search box suggests, the calls the flag list makes for each row's devices and last change, the call a flag's page makes for the size of each group, and the stale report, which reads what every device declares.

## Context

The application had 10 seconds written in it, and each page named the reads to repeat. The flag list repeated none.

## Alternatives

**A route of its own, or a value in `index.html`.** The application waits for the session before it shows a page, so the time is there before it is needed, and no page needs another call.

**Repeating the flag list's calls for each row.** A list of 50 flags would make 100 calls each time, which can pass the server's own `rate_limit_requests`.
