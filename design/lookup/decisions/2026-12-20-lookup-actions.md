# The lookup plugin's actions: how a mark is kept, and what `try` answers

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-20 |
| Author | Claude, for Noah Grant |
| Design | [lookup design](../../lookup.md#the-lookup-plugin) |
| Requirements | IOF-340, IOF-345, IOF-346, IOF-347 |

## Decision

Building the lookup plugin's `changed` and `try` took these choices the design did not make:

1. **A mark is a random ID**, kept in a key of the device's, or of the project's for every device, that only `changed` writes. A request keeps the marks it read before it was sent, and the device is due while the marks now differ from those. A request that gets no answer keeps them too, so a mark made since lifts the `retry_seconds` hold.
2. **A mark counts from when the last request was sent**, not from when it was answered, as the design first said. A record that changes while a request is out may have been read by the service before the change, so the device is asked about again after it.
3. **`changed` marks only devices IoF knows.** It reads each from the operator API under the plugin's `viewer` level before it marks any, and refuses the whole list, marking none, when one is not known. The plugin's storage is shared by every project it is granted, so marks of made-up IDs would let one project's admin fill it for all.
4. **`try` builds its own question.** It reads the device's versions and the project's fields a plugin sets from the operator API under the plugin's `viewer` level, as the server would give them at a check-in, with no `supplied_at`. It is refused for a device IoF does not know, while a setting is missing, and in a project with no field a plugin sets.
5. **What `try` answers**: `{"device", "status", "takes", "ignored", "no_answer"}`, where `status` is left out when the service gave no response, `takes` and `ignored` are there when IoF would take the answer, and `no_answer` says why when it would not.
6. **`try` says it changes something.** It stores nothing, but its request to the service is a POST, which the server refuses an action that says it changes nothing. So the web UI asks before running it.
7. **A name that is no field, given twice, takes none of the answer**, as a field a plugin sets given twice does and as the [fields design](../../fields.md#fields-a-plugin-sets) says.

## Context

The [lookup design](../../lookup.md#the-lookup-plugin) names both actions, what they take and that they need `managing-groups`. It left how a mark is kept against a request that is out, which IDs may be marked, and how `try` learns what a check-in would send.

## Alternatives

- **A mark as a time, compared with when the last request was answered.** Needs no ID, but a record changed while a request is out is never asked about again until `refresh_seconds`, and a mark and a request in the same millisecond can't be told apart.
- **The mark in the device's own key.** One key a device, but `supply` rewrites that key after its request and would lose a mark made meanwhile.
- **Marking IDs as given.** One call fewer for each device, and the storage every project shares has no bound.
- **Removing a mark once a request that saw it is answered.** Less storage, but the read and the removal are not one step, so a mark made between them would be lost.
- **`try` asked of the server with a check-in's question.** Exactly what a check-in sends, but needs a new route or host function for one plugin.

## Consequences

`changed` makes one call to the operator API for each device it names. A mark stays in storage after the device is removed. `try` shows in the web UI as an action that changes what it holds.
