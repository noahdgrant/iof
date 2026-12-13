# Requirements: ready-made transports for the common cases, on open-source clients

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-13 |
| Author | Noah Grant |
| Design | [transports design](../../../design/transports.md) |
| Requirements | IOF-323, IOF-324, IOF-325, IOF-326, IOF-327, IOF-328, IOF-329, IOF-330, IOF-331, IOF-332, IOF-333, IOF-334, IOF-335, IOF-336 |

## Decision

IoF ships ready-made transports for the cases Noah Grant expects most adopters to have: MQTT on ESP-IDF, FreeRTOS, ThreadX, bare metal and Rust on Embassy; BLE on ESP-IDF and Rust on Embassy; and serial on Linux, NuttX and ThreadX (IOF-324 to IOF-332). Each ships in its port, is tested in CI and has a sample (IOF-323, IOF-334).

The serial transports that ship in a port, the ones there before this decision included, are supported ones and not only examples to copy.

None needs an MQTT client or a BLE stack that is not open source (IOF-333). The radio controller a chip's maker supplies is outside that rule.

The other BLE transports (IOF-335) and every LwM2M transport but Zephyr's (IOF-336) are built later, over time.

## Context

The goal is that a team or company can adopt IoF because what it needs is already done. Only the Zephyr package shipped all four transports. On 2026-12-13 no maintained open-source LwM2M client was found outside Zephyr: Anjay and Anjay Lite are licensed for non-commercial use, Wakaama's repository is archived, and NetX Duo has no LwM2M add-on. A LwM2M client in Rust is planned as a separate project.

## Alternatives

**A transport for every platform and protocol at once.** It lost because each is code, a sample and CI to keep, and IoF has no users yet to say which of the others matter.

**Keep the serial transports as examples.** Less to promise. It lost because a developer adopting IoF needs one that works and is kept working.

**LwM2M on Anjay now.** It serves firmware that already runs Anjay, under a licence its developer holds. It lost because IoF would test and document against a client it may not be able to use once it is sold in any form, such as the hosted service of IOF-63.

**Fork Wakaama.** It is open source and written in C. It lost because keeping a C client and writing one in Rust is two clients to maintain.
