# Server: the demo image, iof-demo, with a fleet of 24 simulated devices

| | |
|---|---|
| Status | Superseded by [Server: the demo image shows one thing IoF does with each flag, on devices that run it, to people at each access level](2026-12-21-demo-scenarios.md) |
| Date | 2026-12-19 |
| Author | Noah Grant |
| Supersedes | [Server: the demo image, iof-demo, with a fleet's worth of flags, devices, fields and a plugin](2026-12-19-demo-image.md) |
| Design | [server design](../../server.md#configuration), [web UI design](../../ui.md#not-for-production) |
| Requirements | IOF-163, IOF-166 |

## Context

The [demo image decision](2026-12-19-demo-image.md) gave the image eight simulated devices. Eight are too few to look like a fleet: the device list, groups, percentages and health read better with more. Each device is two processes, the Linux sample and its serial connector, and the image started them one after another, waiting for each to check in, so more devices would make the start slower in step. This decision keeps everything the demo image decision chose but the number of devices and how they start, and replaces it.

## Decision

- **The image is `iof-demo`**, published as `ghcr.io/<owner>/<repository>-demo` at each release's version and `latest`, for both architectures. Its guide is [`docs/demo.md`](../../../docs/demo.md), its files `samples/demo`, its stage of the Dockerfile `demo`, its check part `demo`, and its port variables `IOF_DEMO_PORT` and `IOF_DEMO_DEX_PORT`. There is no alias for the old name: IoF has no users yet.
- **What the [try-it decision](2026-12-15-try-it-image.md) chose still holds:** Dex in the image as the identity provider, with one fixed user who is made a system admin at start; plain HTTP on loopback, with an `http://` issuer accepted only on a server with `insecure_http` and a loopback host; Dex on a port of its own, published as itself; not for production, said by the image's name, both programs' log and a banner on every page; nothing kept from one start to the next.
- **24 devices, on several firmware versions and hardware revisions, eight in each of three regions.** Twenty-four is enough for a list, a group and a percentage to read as a fleet's, and keeps the image to 48 small processes besides the server and Dex. Each is a copy of the Linux sample with the serial connector, which takes `--firmware` and `--hardware` so that one build stands for a fleet. The quickstart and the image still share the script that starts them.
- **The devices are listed once**, in `samples/demo/devices.txt`, a line each with its ID, firmware version, hardware revision and region. The image starts the devices from it, and the `demo` check part reads the same file to find each device with its firmware, hardware and region.
- **The devices start side by side.** The start launches every device and its connector, then waits until each has checked in, and only then gives each its region. The shared script has a step that launches a device without waiting for its check-in, beside the step the quickstart uses, which waits.
- **The demo server allows the devices' check-ins.** Every device and the `iof` tool reach the server from the container's own address, which the server counts as one peer, and each device checks in every two seconds. The image lets that peer make 60 requests a minute for each device and 600 besides.
- **A device field and a flag field**, `region` and `owner-team`, each with a list of choices. Every device has a region, and the group `eu-west` is defined by it. Every sample flag has an owner team.
- **A flag in each state**: on for every device, off, on for a group, on for two devices, one with firmware and hardware limits, and one closed as kept, which the stale report lists. Only the flag the sample's firmware declares shows on the devices; the others show their settings.
- **The rollout schedules plugin is installed off**, granted what [the plugins guide](../../../docs/plugins.md) gives it, so its page shows how a plugin is turned on and turning it on is all it takes. The image builds the plugin in a stage of its own, which the quickstart's image copies it from too.
- **Set up as an operator would**, with the `iof` tool at each start, so the image shows the commands that make what it holds.

## Consequences

- A start does not wait for one device before launching the next, so more devices add little to it. It launches 48 processes besides the server and Dex, which a small machine notices.
- The server's `max_body_bytes` is raised in the image, so that the plugin's component fits in the request that installs it, and its `rate_limit_requests` grows with the number of devices.
- Adding or taking out a device is one line of `samples/demo/devices.txt`; the guide names the number.
