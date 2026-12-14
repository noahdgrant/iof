# Web UI: the sign-in page says why a sign-in failed

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-14 |
| Author | Noah Grant |
| Design | [web UI design](../../ui.md) |
| Requirements | IOF-59, IOF-163 |

## Decision

The server renders no page. A sign-in that fails sends the browser to the application's `/sign-in?failed=<code>`, with the page it was for, and the application has the words for each code: the provider could not be reached, it refused, it answered without a code, the sign-in was begun in another browser, it expired or was used, its answer could not be checked, or the server failed. A code it does not know is shown as a sign-in that did not finish. What the provider said goes to the server's log and not to the page.

`/ui` is no longer a path of the server's, so a path under it is one of the application's, which has no such page.

## Context

The pages the server rendered are removed, since the application covers them. They were also what showed a failed sign-in, which the application can't see happen: the browser goes from the provider to the server's `/callback`.

## Alternatives

**Answer `/callback` with plain text.** Less to keep in step. It lost because it strands the person on a page with no way on.

**Put the message in the URL.** No list of codes in two places. It lost because anyone could then make a link to an operator's own server that says what they like.

**Keep `/ui` not found.** An old link would say 404. It lost because IoF has no users yet, and the path would be reserved for nothing.
