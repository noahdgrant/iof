# Flag lifecycle: deleted names have a table, and a disabled flag stays disabled when it is closed

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-14 |
| Author | Noah Grant |
| Design | [flag lifecycle design](../../lifecycle.md), [import design](../../import.md), [decision hooks design](../../decision-hooks.md) |
| Requirements | IOF-94, IOF-224, IOF-263, IOF-264, IOF-265, IOF-266, IOF-276, IOF-277 |

## Decision

This settles what [closing with an outcome](2026-12-13-close-flags-with-an-outcome.md) left open. It replaces one sentence of it, that a deleted flag keeps its row. The rest of that decision stands.

**A deleted flag loses its row, and its name goes to a table of its own,** `deleted_flags`, when any device has ever declared it. The identifier is made from the name, so it stays taken with it. A column of `flags` says whether a device has declared the flag. Every flag in a database from before counts as one that was, since nothing says otherwise.

**A disabled flag stays disabled when it is closed or reopened.** Closing it as kept turns nothing on until it is enabled, and enabling it then turns it on for every device that declares it, so the confirmation says so, decision hooks are asked, as about any enabling, and it needs `flags.set-all` beside `flags.disable`, as closing it as kept did. One closed as dropped refuses to be enabled.

**Closing as kept and reopening a dropped flag always ask the decision hooks,** also when no device would turn the flag on now. A device that updates the next day may declare it.

**An import closes and reopens as the route does.**

- It reopens a flag before its other changes and closes it after them. A file that moves a flag between kept and dropped is refused at that line.
- Its counts are of the fleet as the file leaves the flag, with the groups as they are before it. Its digest holds whether a move turns any device on, turns any off and is declared by any, and not how many, which every check-in moves.
- It warns of a closing as kept always, and of another move where a device declares the flag.

**A caller without `devices.read` gets the preview without its counts.** It may still close, reopen or delete the flag, by an import too, and is not told how many devices that reaches or on which firmware. Where a deletion needs force it learns that some device declares the flag, since it has to choose.

**The change log keeps the states as they were called** in entries from before, `made_default`, `deprecated` and `retired`.

`iof flag remove` becomes `iof flag delete`, the word the requirements, the API and the web UI use.

## Alternatives

**Keep the row of a deleted flag and hide it.** Everything that reads flags, the list, the sets, the export, the counts and the next route somebody writes, would have to leave it out, and one that forgot would bring the flag back. Its settings and owners would go anyway.

**Clear the disabling when a flag is closed as kept.** The flag would do what its state says. It lost because someone disabled it, perhaps in an emergency, and off is the safe state.

**Ask the hooks only when a device would turn on now.** Fewer questions. It lost because what is closed as kept turns on for devices that declare it later, with nothing left to ask about.

**Rewrite the old states in the change log,** as disabling was renamed. It lost because the old states are not new names for the new ones: a deprecated flag had no outcome.

## Consequences

A device that declared a name only before the flag was made, and no longer did when it was made, is not remembered. Deleting that flag can free its name.
