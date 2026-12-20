# The lookup plugin: what the design left open

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-20 |
| Author | Noah Grant |
| Design | [lookup design](../../lookup.md#the-lookup-plugin), [plugins design](../../plugins.md) |
| Requirements | IOF-339, IOF-341, IOF-342, IOF-344, IOF-352 |

## Decision

Building the lookup plugin, without its actions, took these choices the design did not make:

1. **When the server did not take an answer.** The plugin keeps, for each device, the question's `supplied_at` it was asked with beside what the request said. A later question with the same `supplied_at` means the server dropped the values it answered, such as after the check-in's wait ran out, so the device is asked about again. An answer's age is measured on the plugin's own clock, from when the service answered.
2. **What counts as the last request.** Only a request that was answered. A request that got no answer leaves what the last answered one said, so a firmware change it was about is asked about again once `retry_seconds` pass.
3. **A changed `url`** asks about a device even within `retry_seconds` of no answer, since the plugin keeps which URL a failure was at.
4. **A 404** is no answer like any other: the device keeps its values and waits `retry_seconds`.
5. **The key of a `secret` that starts `whsec_`** is the bytes the base64 after it encodes, as Standard Webhooks' libraries take a secret; any other is keyed with its own bytes.
6. **The status** names only the origin of `url`, since the rest of a URL may hold a token, and the last request that got no answer in each project.
7. **A missing clock grant** stops the plugin, as an error does, since it can neither tell an answer's age nor sign. A storage error is logged, and the device is asked about.
8. **What it declares**: 32 MiB and 10 s a call. What that limit counts, and when a request gives up so that a service that hangs does not stop the plugin, holds for every plugin and is [a decision of the plugins design](../../plugins/decisions/2026-12-20-call-time.md).
9. **Its release**: each release holds both shipped plugins, each marked `[package.metadata.iof] ships = true` in its `Cargo.toml`, so a release source names the plugin, `github:noahdgrant/iof/<plugin>@<version>`. `github:noahdgrant/iof@<version>` no longer installs from the first release that has both.

## Context

The [lookup design](../../lookup.md#the-lookup-plugin) says when the plugin asks, what it sends and what is no answer. It left how the plugin tells that the server dropped an answer, what it keeps and shows, and how it is released beside rollout schedules.

## Alternatives

- **The age from `supplied_at`.** Needs no storage of its own, but compares the server's clock at the check-in with the plugin's, and can't tell a dropped answer from a kept one.
- **A dropped answer told by `supplied_at` earlier than the answer.** The server stamps `supplied_at` with the check-in's time, which is before the plugin's call, so every answer would look dropped.
- **Each failure recorded as the last request.** A firmware change met by an outage would never be asked about until `refresh_seconds` passed.
- **One release asset of the two plugins together.** An install takes one component at a time.

## Consequences

An install script that names the release without the plugin must name it.
