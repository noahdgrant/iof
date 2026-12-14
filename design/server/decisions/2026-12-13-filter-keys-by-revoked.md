# Server: the list of keys is filtered by whether a key is revoked

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-13 |
| Author | Noah Grant |
| Design | [server design](../../server.md), "Lists" |
| Requirements | IOF-59, IOF-73, IOF-318 |

## Decision

`GET /v1/keys` takes the filter `revoked`, `true` or `false`, as the list of flags takes `killed`. Left out, the list holds both, as before. `iof key list --revoked` and the Rust client's `KeyQuery` pass it on.

## Context

The web UI's access page shows the live keys, a page at a time. The list holds revoked keys for good, so a page of it could hold no live key, and its total would count keys the page does not show.

## Alternatives

**Leaving revoked keys out of the page in the browser.** Pages would be of any length, and the total wrong.

**Showing revoked keys too, marked.** They can do nothing, and on an install that makes a key for each job they would bury those that can.
