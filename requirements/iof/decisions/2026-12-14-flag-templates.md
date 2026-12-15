# Requirements: a new flag starts from a template

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-14 |
| Author | Noah Grant |
| Requirements | IOF-353 to IOF-362, IOF-171, IOF-197 |

## Decision

A project's admins make flag templates, each a set of what a new flag starts with: a description, limits, owners, field values, and settings for every device and for groups, a percentage included. An operator creates a flag from one in a single transaction. An admin can require that every new flag in the project comes from a template, and an import is held to that too.

A template is a starting point. What it gives a flag is copied when the flag is created, and the flag then changes like any other. A rule that must hold for a flag's whole life is kept by roles, such as one that may create flags but not set their limits, and by decision hooks, which are told the template each flag came from.

Using a template needs only the permission to create a flag, since an admin chose what it sets. A caller limited to groups still can't reach past them through one. A template that turns a flag on for any device goes to decision hooks before the flag exists, and a denial makes no flag.

Templates are built into the server and are not a plugin. IOF-197 builds an optional feature as a plugin where it can be one, and a plugin can't do this one well (below).

IOF-353 to IOF-362, the user story S18 and the term "flag template" are new. IOF-171 keeps its ID and gains the permission to manage flag templates.

## Context

A company making products wants each new flag to start with the same restrictions: the firmware versions the code works on, the team that owns it, its fields, and often on for an internal test group from the start. Today a flag is created with only a name and a description, and each of those takes a call of its own, which can be forgotten or left half done.

## Alternatives

**A plugin.** A plugin hears that a flag was created only after the fact, through a queued event, so the flag is seen without its restrictions, and if the plugin has failed it never gets them (IOF-203). A plugin action can't create a flag for the operator: actions need only reading or setting a flag, and the flag would be the plugin's, logged under its name. And the API, `iof`, the web UI, MCP and import would each have to know the plugin to offer it, or to require it. Making the plugin interface able to do all this would be larger than the feature.

**A template as a lasting rule**, with each flag bound to its template, changes that break it refused, and a change to the template reaching every flag made from it. It lost because roles and decision hooks already keep lasting rules, and a template that can turn flags on would turn many on with one edit, outside the per-flag decision hooks and change log.

**Restrictions only, never a setting that turns a flag on.** Creating a flag would never need a decision hook. It lost because companies ask to start each flag on for their own test devices, and asking the hooks at creation costs little.

**Let the request override the template.** It lost because a project that requires templates would then be required in name only. The flag changes as usual once it exists.

**Templates that start a rollout schedule.** Schedules belong to the rollout schedules plugin, and an operator starts one when the flag reaches devices. Left out.
