# Plugins: a plugin declares attachments, which flags and flag templates hold and it checks

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-18 |
| Author | Claude, for Noah Grant |
| Design | [plugins design](../../plugins.md#attachments) |
| Requirements | IOF-403, IOF-196, IOF-393 |

## Decision

Interface 0.5.0. `describe`'s description gains `attachments`, each a `name`, a `title` and a `schema`: an object in the subset of an action's input, with `iof-choices` as there. The server refuses a plugin whose attachment has a name that is not valid, an empty title, a schema outside the subset or a name given twice, as it refuses a bad action. A new export, `check-attachment`, takes `{"attachment", "project", "flag", "template", "value"}`, one of `flag` and `template` null, and answers ok or the reason it refuses. It runs as a reading action does: it may only read, and a change it tries refuses the value. `act`'s request gains `plugin`, the name the plugin is installed under, so a plugin finds its own attachments on a flag it reads.

The server keeps a flag's attachments in `flag_attachments`, one row of a flag, a plugin and a name with the value as JSON as it was given, which goes with the flag and with the plugin. `PUT /v1/flags/{name}/attachments/{plugin}/{attachment}` sets one and `DELETE` removes it. A value is held to the schema, then to the plugin's check where the plugin is on in the project. A plugin that is off or has failed is not asked, so the value is held to the schema alone, and a flag is never refused for a plugin being off. Only a plugin granted the project can have its attachments set there. The permission is that of a flag's field values: `flags.create`, refused to a caller limited to groups, and only an owned flag for one limited to its own. The change log records `set_flag_attachment` and `remove_flag_attachment`, and both are the webhook event `flag.attachment_set`.

A flag's attachments are shown with it, each with its plugin's title and whether that plugin is on in the project, and left out of a flag that has none, as its fields are. `GET /v1/plugin-attachments` lists what the plugins granted the project declare, with whether each is on, for any operator of the project. Every decision hook question about a flag that has attachments carries them, as it carries `template`. Removing a plugin removes its attachments from every flag and template.

The web UI makes a section of each from the schema, titled with its title, on the flag's page and in a template's form; `iof flag attach` and `iof template attach` take the schema's properties as options, as `iof plugin act` takes an action's; the MCP server offers a tool for each on a flag and on a template.

## Alternatives

**Storing attachments in the plugin's own storage.** A plugin can't see a flag being made from a template or a flag being deleted, the API could not show them with the flag, and decision hooks and exports would not carry them.

**A flag field the plugin reads.** The field takes any text, nothing says which plugin reads it, and a bad value is found only when the plugin uses it.

**Calling the check for a plugin that is off.** A plugin that is off is not run. Refusing the value instead would stop every flag made from a template with the attachment while the plugin is off.

**One JSON value of all of a flag's attachments.** Two people setting two plugins' attachments would overwrite each other, and the permission and the log would be of all of them at once.
