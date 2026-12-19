# One set of verbs for every action, held by a check

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-18 |
| Author | Noah Grant |
| Design | [web UI design](../../ui.md#one-set-of-verbs) |
| Requirements | IOF-406, IOF-43, IOF-44, IOF-59, IOF-227, IOF-230, IOF-305, IOF-311 |

## Decision

The web UI, `iof`'s commands and help, the MCP server's tools, the API's operation names and routes, the change log's entry names and the documents name each action with one verb from the list in the web UI design: Create, Edit and Delete for a thing with a name and a page of its own, Add and Remove for what a list holds, Set for giving a value or a whole list at once, Save for the button of a dialog that submits an edit, and a verb of its own for each move between states. New, Change, Update and Start are never the verb of an action. There are no aliases for the old names, since IoF has no users yet.

The choices made in applying it:

- **Delete, not Remove, for a device and an installed plugin.** Each has a page of its own. `iof device delete`, `iof plugin delete`, `deleteDevice`, `deletePlugin` and the entries `delete_device` and `delete_plugin`. A group is deleted too: `deleteGroup` and `delete_group`, as the web UI already said.
- **Upgrade for a plugin's newer release.** It is not an edit of the plugin's own parts, so it has a verb of its own: `iof plugin upgrade`, the Upgrade button, `POST /v1/plugins/{name}/upgrade`, `upgradePlugin` and `upgrade_plugin`. The old route answers 404. IOF-305 and IOF-311 say upgrade where they said update, and keep their IDs.
- **Edit where the whole of a thing is replaced from its form**: `iof template edit`, `iof role edit`, `iof webhook edit` and `iof decision-hook edit`; `editFlagTemplate`, `editRole`, `editTeam`, `editWebhook`, `editDecisionHook` and `editGroupDevices`; the entries `edit_flag_template`, `edit_role`, `edit_team`, `edit_webhook` and `edit_decision_hook`. An import's change to a flag template is `edit_flag_template` too.
- **Set stays for a value or a whole list**: `iof flag set`, `iof key set`, `iof person set`, `iof team set`, `iof group set` and `iof plugin set`, `setGroupDevices`, `setTeamMembers`, `setKeyAccess`, `setPersonAccess` and the `set_*` entries that give a value. The entries the [change log names decision](2026-12-13-change-log-names.md) lists keep their names: none uses a verb the list replaces.
- **Create for every thing made with a name**: `iof flag create`, `field create`, `template create`, `group create`, `key create`, `role create`, `team create`, `webhook create`, `decision-hook create` and `project create`. `iof flag create` had been an alias of `iof flag new`; it is now the command.
- **The rollout schedules plugin deletes a schedule template** with `schedule-template-delete`, which takes the place of the `schedule-template-remove` the [schedule template decision](../../rollout-schedules/decisions/2026-12-18-schedule-template-create-edit.md) named.
- **Other verbs stay** where they name an action of their own and not another word for one of the list: Enable and Disable, Freeze and Unfreeze, Import and Export, Install, Revoke, Preview, Own and Disown, Attach and Detach. A row's menu button is named "Actions for" the row, as it holds several.
- **Labels that are not buttons follow the list too**: the box for a choice to add is "Choice to add", for an owner "Owner to add", and a project's new name is "Name".

The verbs part of the checks refuses, in `web/src`, a label that starts with New, Change, Update or Start, Remove of a thing with a page of its own, Delete of what a list holds, and one control that says both Remove and Delete. The docs part refuses the same of a button a document names, and a command `iof` no longer has. Permissions keep their names, such as `devices.remove`, which the roles design owns.

## Context

The web UI made a thing with Create, New or Start, changed it with Edit, Change or Update, and got rid of it with Remove or Delete. `iof` had `flag new` and `template remove` beside `group delete`. A person could not tell whether two words meant two things.

## Alternatives

**Keeping the old names as aliases.** They would keep two words for one action in the help and the documents, which is what this removes, and no one uses them yet.

**A check that knows each thing's verb from its type.** The labels are text, and a check that reads them as text catches a new one on the day it is written, which a list of types would not. What it cannot tell alone, a bare Remove or Delete, the title of its dialog says.

**Edit in place of Set everywhere.** A flag's setting for a group is a value given, not the flag's own parts changed, and `iof flag edit dark-mode on --group beta` reads worse than `set`.
