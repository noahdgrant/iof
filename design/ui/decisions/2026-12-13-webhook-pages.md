# Web UI: a webhook's page goes by its host, and the session says whether webhooks are on

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-13 |
| Author | Noah Grant |
| Design | [web UI design](../../ui.md) |
| Requirements | IOF-216, IOF-220, IOF-230 |

## Decision

`/webhooks/{id}` is headed and titled with the host of the webhook's URL. The whole URL is in the page, and in the list at `/webhooks`.

`GET /api/session` says whether webhooks are on. Where they are off, both pages say so and why, and offer only to remove a webhook.

## Context

A webhook has no name, only an ID and a URL. A URL's path or query often carries a token, and a browser keeps the title of each page in its history, which people sync between machines. The change log leaves the same parts out.

A server whose configuration has no `[webhooks]` table refuses to register or change a webhook. The operator API says so only when asked to, and a page offers only what can be done.

## Alternatives

**The whole URL as the title.** It says more where two webhooks share a host, and puts the token in the history. The ID in the breadcrumb tells the two apart.

**Offering the forms and showing the refusal.** A person would fill one in to learn that it can't work.

**A field in the answer of `GET /v1/webhooks`.** A key learns that webhooks are off from the refusal, and the session already says the like of rollout schedules.
