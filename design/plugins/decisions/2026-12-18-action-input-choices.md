# Plugins: a string of an action's input takes its choices from one of the plugin's reading actions

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-18 |
| Author | Claude, for Noah Grant |
| Design | [plugins design](../../plugins.md#actions) |
| Requirements | IOF-393, IOF-161, IOF-44, IOF-59, IOF-227 |

## Decision

The schema subset of an action's input and result gains one keyword, on a string with no `enum` or `format`: `iof-choices`, an object of four text fields.

- **`action`**: an action of the same plugin whose answer holds the string's choices.
- **`list`**: the answer's property that is an array of them.
- **`value`** and **`label`**: the property of each item that is sent, and the one a person reads. An item with no text value is left out, and one with no label is labelled by its value.

So the rollout schedules plugin's `create` takes its `schedule_template` from `schedule-template-list`: `{"action": "schedule-template-list", "list": "schedule_templates", "value": "name", "label": "name"}`, as do the `name` of `schedule-template-edit` and of `schedule-template-remove`. `schedule-template-create` names a schedule template that is not there yet, so its name stays free.

Once all of a plugin's actions are described, at install and at each update, the server refuses the plugin when the named action is not one of them, needs more than `reading`, says it changes something, or requires an input property. So any surface can run it with `{}` for any caller who may read, and running it changes nothing. The refusal names the action, the property and which of the four it is. The keyword is kept and listed as the plugin wrote it.

The web UI, `iof plugin act` and the MCP server each read the choices by calling the action as the caller, once: the web UI as the form opens, showing a picker of the labels; `iof` as it reads the action, listing them in `--help` and refusing a value not among them with the list; and the MCP server as it lists the tools, giving the values as the property's `enum`, with the labels in its description, and leaving out the keyword. A list that fails or is empty leaves the string typed. The server passes the caller's `groups` to the action as to any call, so a caller limited to groups is offered only what those reach (IOF-161).

The server neither calls the action for each request nor holds a value to its choices. The plugin's own `act` refuses a value it does not hold, as the rollout schedules plugin refuses a schedule template that is not there.

The keyword is in the schema text, not the interface, so the interface stays at 0.4.0: a plugin built for it that does not use the keyword is described as before.

## Alternatives

**The server checks a value against the choices.** It would call the reading action before each call of an action that names one, a second call into the plugin for every request, and the list can change between the two calls, so the plugin would still have to check. The plugin holds what the value names, and it is the one that can tell.

**The plugin answers `{value, label}` items under a fixed name.** It needs no fields, and a plugin could not use an answer it already gives, as `schedule-template-list` answers its schedule templates under `schedule_templates` with `name`. The keyword says where to look, so one action serves its own result and the choices.

**The choices as a list the plugin describes at install.** `describe` runs with nothing granted, so it can't read what the project holds, and the schedule templates of one project are not another's.

**Letting the choices action take input, such as the flag of the page.** Each surface would have to know what to send it. An action that takes none is one every surface can run the same way.

**A string with both `iof-choices` and an `enum` or a `format`.** Each would say what its values are, and a surface could offer only one, so the schema check refuses it.
