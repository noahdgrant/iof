# Web UI: the rail's foot is one account button, and a flag's limits are its supported devices

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-23 |
| Author | Noah Grant |
| Design | [web UI design](../../ui.md) |
| Requirements | IOF-59, IOF-76, IOF-77, IOF-78 |

## Decision

- **The rail's foot** is one button with the person's name and, below it, their role in plain text. It opens the menu that Preferences opened, with the same items.
- **A system admin's badge** is the primary colour, filled, in place of crit.
- **The rule of a flag's limits** is titled Supported devices. It says the flag can only be on for the devices listed, joins the values of one kind with "or", says "both" when hardware and firmware are both limited, and says that the rules below decide for these devices.

## Context

The foot held a name, a badge and a button of three shapes. The badge's light colours are made for a page, and the rail is dark in both themes, so it outweighed the name. Crit marks what is wrong, and being a system admin is not.

The rule was titled Unsupported devices above a list of the supported ones, so it read as the opposite of what it does. Nor did it say that a device has to match both the hardware and the firmware limits.

## Alternatives

- **Limits that name what is not supported.** A hardware revision made later would get the flag before anyone had tried it there. The list of what is supported keeps it off until someone adds it, and the device holds to the same list offline.
- **A badge in colours made for the rail.** It would still draw more attention than the name, about something the person knows.
