# Web UI: a flag's reverted devices at any scale

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-14 |
| Author | Noah Grant |
| Design | [web UI design](../../ui.md), [server design](../../server.md#a-flags-reverts) |
| Requirements | IOF-117, IOF-318, IOF-319 |

## Context

A flag's page listed the devices that reverted it from `GET /v1/devices?health=reverted`, which holds every device that reverted any flag, 100 at a time, and dropped those of other flags in the browser. A page could hold none of this flag's devices, and a flag that failed on thousands of devices took dozens of presses to see, as a list that said little about why.

## Decision

- `GET /v1/devices` takes `flag` and `state`: the devices whose last report has that flag, in that state. They are searched, sorted, paged and limited to the caller's groups like every other filter of the list.
- `GET /v1/flags/{name}/reverts` counts the devices that reverted the flag by reason, firmware version and hardware revision. It reads only those devices, by an index on the reported flags by project, flag and state, so a page may read it on its timer.
- The flag's page shows that breakdown, the most devices first, and the first five devices with a retry for each. A firmware version or hardware revision, and a link under the devices, lead to the Devices page filtered to the flag's reverted devices, which shows the filter as a chip that clears it.

## Considered

- **Adding the breakdown to `GET /v1/flags/{name}/status`.** That count passes over the whole fleet, and `GET /v1/flags?counts=true` would then carry every flag's versions. A read of the reverted devices alone stays cheap where reverts are few.
- **A filter by reason on the list of devices.** Left out: the reasons are three, and the breakdown already says how many gave each. A version or revision is what a person narrows by next.

## Consequences

The flag's page asks for two small reads, whatever the number of reverts. A version shared by many reverted devices is shown first.
