# Flag templates: a template carries plugins' attachments, which a flag made from it copies

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-18 |
| Author | Claude, for Noah Grant |
| Design | [templates design](../../templates.md) |
| Requirements | IOF-403, IOF-362, IOF-392 |

## Decision

A template's body gains `attachments`: a list of `{plugin, name, value}`, each a plugin's attachment ([plugins decision](../../plugins/decisions/2026-12-18-attachments.md)). Saving a template holds each to its schema and asks its plugin to check it, where the plugin is on in the project, and refuses the save with the plugin's reason. One the template already has, unchanged, is held only to its schema, where its plugin still declares it, and is not asked about again: what was taken stays, so a template whose plugin has lost the grant is still saved whole. A template shows each with its title and whether its plugin is on, and shows `attachments` always, as it shows `fields`.

A flag made from a template gets a copy of each in the transaction that makes it, as it gets the template's owners and fields, and with no check: the template's were checked when it was saved, and creating a flag never fails because a plugin is off. Saving a template replaces it whole, attachments too; `PUT` and `DELETE /v1/flag-templates/{name}/attachments/{plugin}/{attachment}` set or remove one, for `iof` and the MCP server, under `flag-templates.manage`. An export writes a template's attachments and an import takes them, refusing one whose plugin is not installed.

The offer to apply a template's change to its flags (IOF-392) leaves attachments out, as it leaves out the template's description and owners.

## Alternatives

**Checking the copy when a flag is made.** A plugin that has gone off since the template was saved would stop every flag made from it.

**The web UI sets one attachment of a template at a time.** The form saves the template whole, so a separate save for each attachment would let half a change be made.
