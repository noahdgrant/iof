# Web UI: a change to a flag is confirmed with the devices it turns on and off

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-14 |
| Author | Noah Grant |
| Design | [web UI design](../../ui.md#changes-and-confirmation), [server design](../../server.md), [percentage design](../../percentage.md) |
| Requirements | IOF-320, IOF-57 |

## Decision

The confirmation of every change to a flag's settings, its limits, disabling or enabling it, freezing or closing it says how many devices it turns on and how many it turns off at their next check-in, or that it changes no device. It never gives the size of the change's target as what the change does.

- **One way of counting.** `POST /v1/flags/{name}/preview` answers `effect` for every change but a retry, from the counting an import's changes use (`api/moves.rs`): the flag as it is, the flag as the change leaves it, and every device decided both ways. Enabling clears the settings and ends the freeze unless the server restores them, and the preview counts what it does. `iof ... --dry-run` prints it, as it prints the preview.
- **A percentage gives `picked`** in place of `in`: the devices it decides for and how many of them it picks. For all devices those are the devices no setting of the flag for a group or a device decides for ([decision](../../percentage/decisions/2026-12-14-count-the-remaining-devices.md)).
- **A percentage is a number of today's devices and a share of those to come.** Wherever one is chosen or shown, the page says, in the same words: "Picks 4 of the 60 remaining devices IoF knows now. About 10% of devices that check in later get it." 0% and 100% say none and every device.
- **A group's row gives its size** as the devices in the group, not as devices that checked in, which read as the number it turns on.
- **A combobox of the application's own** replaces the browser's `<datalist>` in every box that suggests a name. It follows the ARIA combobox pattern, its list is drawn under its box in the dialog it is in, and it looks like the other controls.
- **The rail names an install admin as one**, beside their role in the project.

A retry keeps its count of the devices that reverted the flag: it puts the flag on trial again for those, and the counting of changes does not model a retry.

## Context

Trying the web UI with 80 simulated devices showed confirmations that counted a change's target. With every device at 0%, adding a group set to off said "Reaches 43 devices", though it changes none. The all-devices row said "7 of 80 picked" where the percentage decides for 60 devices and picked 4 of them, and nothing said that 10% of 80 devices need not be 8.

## Alternatives

**Count in the browser.** The page would read every device and the flag's settings and repeat the server's resolution, which only the server knows whole and which would differ from it in time.

**Keep "Reaches N" and add the changes.** Two numbers about the same devices, one of which is not what the change does, is the confusion found.

**A third-party combobox.** The one menu package the application has is for menus; a combobox of one file follows the look and the pattern with no new package.
