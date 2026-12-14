# Import and export: one file of current state, compared and applied whole

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-13 |
| Author | Noah Grant |
| Design | [import design](../../import.md) |
| Requirements | IOF-275, IOF-276, IOF-277, IOF-278, IOF-295 |

## Decision

A project's state is one versioned JSON file, whose schema is in the OpenAPI document. The server compares it with the project, refuses it whole for the first line at fault, and applies the differences in one transaction with one change log entry. A dry run is a route of its own that answers the same changes.

An import undoes nothing: it removes no setting and lifts no kill. Limits, a group's device list and its conditions are each replaced whole, and settings and field values are merged.

The dry run answers a digest of what it tells and what its changes do, and an import may be held to it: it is refused when it would do anything else. The import always compares the file again in the transaction that writes, and writes only what the hooks were asked about.

A file that says what a group holds, a value of a device or a device's setting needs `devices.read` beside the permission to change it, whether or not it changes anything.

The decision hooks are asked about a file's changes a few at a time, and a file they can't all decide in one request is refused. A change that was never asked about is never taken for one without an answer, and neither is one the server had no socket to ask about. The server has a fixed number of questions out at a time, over all requests.

A device's custom field values may be set by an import before the device has checked in, so they no longer reference its row.

## Context

The requirements fix what the file carries, that it removes nothing and who may use it. They leave open the format, what a partial file means, what a kill in the project does against a file that does not mention it, and what happens to the values of a device that has not checked in.

## Alternatives

**Refuse values of devices that have not checked in.** The fields design did, so that values never sat on an ID nobody sees. It lost because a file that describes a fleet comes before the fleet, groups and settings already take such IDs, and the file of an export could not then be imported into a new project.

**Let a file lift a kill.** The project would match the file exactly. It lost because a file written before an emergency would turn the flag back on.

**A `dry_run` parameter.** One route fewer. It lost because forgetting it changes a fleet, and a client could not tell the read from the write.
