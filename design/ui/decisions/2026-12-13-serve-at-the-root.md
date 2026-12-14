# Web UI: the application is served from the root

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-13 |
| Author | Noah Grant |
| Design | [web UI design](../../ui.md) |
| Requirements | IOF-166 |

## Decision

The web application is served from `/`, so the flag list is `/flags`. Its calls go to `/api`, and sign-in uses `/sign-in/start`, `/callback` and `/sign-out`. An unknown path under `/v1`, `/connector`, `/mcp`, `/api` or `/ui` is not found.

The pages the server rendered stay under `/ui` until the application replaces them. Nothing redirects old paths, since IoF has no users yet; an install registers the new redirect URL with its provider.

## Context

The application was to be built up at `/ui/next` and take `/ui`. A server whose main interface to a person is its web application serves it at its root, and the prefix bought nothing but a longer URL.

## Alternatives

**Keep `/ui`.** No change to an install's configuration. It lost because the prefix only separated the application from the server's other routes, which a short list of paths does as well.

**Keep the sign-in routes under `/ui`.** The provider's redirect URL would not change. It lost because the prefix would then outlive the pages it was named for, and changing it later costs more.
