# Server: the demo image, iof-demo, with a fleet's worth of flags, devices, fields and a plugin

| | |
|---|---|
| Status | Superseded by [Server: the demo image, iof-demo, with a fleet of 24 simulated devices](2026-12-19-demo-fleet.md) |
| Date | 2026-12-19 |
| Author | Noah Grant |
| Supersedes | [Server: a try-it image](2026-12-15-try-it-image.md) |
| Design | [server design](../../server.md#configuration), [web UI design](../../ui.md#not-for-production) |
| Requirements | IOF-163, IOF-166 |

## Context

The try-it image is the first thing a newcomer runs. It showed three devices on one firmware version, three flags, no device field, no flag field and no plugin, so most of the web UI's pages were empty. Its name said less than "demo" does. This decision keeps everything the [try-it decision](2026-12-15-try-it-image.md) chose but the name and what the image holds, and replaces it.

## Decision

- **The image is `iof-demo`**, published as `ghcr.io/<owner>/<repository>-demo` at each release's version and `latest`, for both architectures. Its guide is [`docs/demo.md`](../../../docs/demo.md), its files `samples/demo`, its stage of the Dockerfile `demo`, its check part `demo`, and its port variables `IOF_DEMO_PORT` and `IOF_DEMO_DEX_PORT`. There is no alias for the old name: IoF has no users yet.
- **What the try-it decision chose still holds:** Dex in the image as the identity provider, with one fixed user who is made a system admin at start; plain HTTP on loopback, with an `http://` issuer accepted only on a server with `insecure_http` and a loopback host; Dex on a port of its own, published as itself; not for production, said by the image's name, both programs' log and a banner on every page; nothing kept from one start to the next.
- **Eight devices, on several firmware versions and hardware revisions.** Each is a copy of the Linux sample with the serial connector, which takes `--firmware` and `--hardware` so that one build stands for a fleet. The quickstart and the image still share the script that starts them.
- **A device field and a flag field**, `region` and `owner-team`, each with a list of choices. Every device has a region, and the group `eu-west` is defined by it. Every sample flag has an owner team.
- **A flag in each state**: on for every device, off, on for a group, on for two devices, one with firmware and hardware limits, and one closed as kept, which the stale report lists. Only the flag the sample's firmware declares shows on the devices; the others show their settings.
- **The rollout schedules plugin is installed off**, granted what [the plugins guide](../../../docs/plugins.md) gives it, so its page shows how a plugin is turned on and turning it on is all it takes. The image builds the plugin in a stage of its own, which the quickstart's image copies it from too.
- **Set up as an operator would**, with the `iof` tool at each start, so the image shows the commands that make what it holds.

## Consequences

- A start takes longer than before: it starts eight devices and sets up the fields, the flags and the plugin.
- The server's `max_body_bytes` is raised in the image, so that the plugin's component fits in the request that installs it.
