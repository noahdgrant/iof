# IoF requirements: changelog

Newest first. Each entry names the version it changed.

| Date | Version | Change | By |
|---|---|---|---|
| 2026-12-09 | 2.3 | Plugins declare their name and the memory and time they need: replaces IOF-201 (the operator sets each plugin's limits) with IOF-241, in which the plugin declares them, installing takes no name and no numbers, an install admin may install it under another name, an install admin may override them and cap them for the install, and the tools show what a plugin used and which limit stopped it. Approved by Noah Grant's decision of 2026-12-09. Version 2.2 is superseded. | Noah Grant |
| 2026-12-08 | 2.2 | Percentage rollout, projects, sandboxed plugins with rollout schedules as the first, webhooks, decision hooks, custom fields and an MCP server: moves IOF-57 out of Won't have, replaces IOF-119 with IOF-188 (flag names are unique within a project) and IOF-68 with IOF-233 (one role per project), narrows IOF-58 to gates the schedule plugin does not cover, splits the install admin from a project's admin (changes IOF-160 and IOF-171), and adds IOF-180 to IOF-240, IOF-195 among them as a Won't have (environments inside a project). Settles who manages each new thing, what a project owns, that projects never share a signing key, that decision hooks are asked only about changes to what devices run and which of those skip them, and that any change a schedule did not make pauses it. Approved by Noah Grant's decisions of 2026-12-08. Version 2.1 is superseded. | Noah Grant |
| 2026-12-07 | 2.1 | Roles are sets of permissions, with a limit to owned flags, flag owners and teams: changes IOF-68, IOF-158 to IOF-162 and IOF-164, and adds IOF-171 to IOF-179. Approved by Noah Grant's decisions of 2026-12-07. Version 2 is superseded. | Noah Grant |
| 2026-12-04 | 2 | Approved by Noah Grant from the interview of 2026-12-04. Version 1 is superseded. | Noah Grant |
| 2026-12-04 | 2 | Created from the interview of 2026-12-04: keeps version 1 whole, moves IOF-59, IOF-60, IOF-61, IOF-62 and IOF-68 out of Won't have, adds IOF-137 to IOF-170, and gives IOF-124 a new reason. | Noah Grant |
| 2026-12-01 | 1 | Approved by Noah Grant. | Noah Grant |
| 2026-12-01 | 1 | Created from the requirements interview. | Noah Grant |
