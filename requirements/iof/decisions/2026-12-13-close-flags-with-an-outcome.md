# Requirements: a flag is closed with an outcome, and can be reopened

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-13 |
| Author | Noah Grant |
| Design | [flag lifecycle design](../../../design/lifecycle.md) |
| Requirements | IOF-71, IOF-94, IOF-159, IOF-171, IOF-173, IOF-224, IOF-263, IOF-264, IOF-265, IOF-266, IOF-268, IOF-276, IOF-295 |

## Decision

The four lifecycle states, active, made default, deprecated and retired, become two: active and closed. A closed flag records that its behaviour was kept or dropped, and the server keeps giving that answer to firmware that still declares it. A closed flag can be reopened.

Closing warns of what it leaves unproven and refuses nothing. Closing is how a flag is finished with, and deleting is kept for mistakes: the web UI and the `iof` tool discourage it, it has a permission of its own apart from closing, and it is refused for a declared flag until forced. The name of a flag any device has ever declared is never used again.

Lifting the kill of a closed flag keeps its settings, so that reopening it has them to return to.

IOF-71, IOF-94, IOF-159, IOF-171, IOF-173, IOF-224, IOF-263 to IOF-266, IOF-268, IOF-276 and IOF-295 change and keep their IDs.

## Context

An operator rolls a flag out to every device, watches it, and then removes it from the firmware. The old states did not follow that. Made default and deprecated were labels that changed nothing and both meant "remove it". Retiring, the only end, turned the flag off, so a behaviour that had shipped could not be closed without taking it from every device that had not yet updated, which for IoT devices can be months or never.

## Alternatives

**Active, ready to remove, retired.** One waiting state in place of two labels. It lost because a kept flag would still wait for the last device, and retiring would still turn it off.

**A third outcome, left as it is**, keeping the devices that have it on and no others. It lost because the firmware needs both paths for as long as such devices exist, so nothing is finished. Freezing does this for an active flag.

**Refuse to close a flag until every device has confirmed it.** It lost because a device that never comes back would hold a flag open for ever, and when to close is the consumer's to decide.

**Keep retiring final.** It lost because a mistake could not be undone, and keeping the name from any other flag gives the same protection.

**Never delete a flag.** No name could be reused. It lost because a flag made by mistake would be listed for ever, and a name no device has declared is safe to free.

**Keep a deleted flag's name only while devices declare it.** It lost because a device that was offline or in store may declare it again.
