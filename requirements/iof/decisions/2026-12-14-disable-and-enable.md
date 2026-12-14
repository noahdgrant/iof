# Requirements: turning a flag off everywhere is called disabling it, and undoing that enabling it

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-14 |
| Author | Noah Grant |
| Design | [server design](../../../design/server.md), [roles design](../../../design/roles.md), [webhooks design](../../../design/webhooks.md), [plugins design](../../../design/plugins.md), [protocol design](../../../design/protocol.md) |
| Requirements | IOF-28, IOF-34, IOF-35, IOF-42, IOF-70, IOF-71, IOF-72, IOF-89, IOF-107, IOF-159, IOF-161, IOF-171, IOF-173, IOF-187, IOF-214, IOF-216, IOF-221, IOF-224, IOF-244, IOF-245, IOF-249, IOF-263, IOF-265, IOF-269, IOF-271, IOF-274 |

## Decision

Turning a flag off on every device, whatever its settings say, was called killing it, and undoing that lifting the kill. They are called **disable** and **enable**, in the requirements, the designs, the API, the command line, the agent and every document. The requirements above change their words and keep their IDs. What the actions do does not change.

| Was | Is |
|---|---|
| `PUT`, `DELETE /v1/flags/{name}/kill` | `PUT`, `DELETE /v1/flags/{name}/disable` |
| the operations, and so the MCP tools, `kill` and `lift` | `disableFlag` and `enableFlag` |
| the field, list parameter, import member and resolution `killed` | `disabled` |
| the previewed changes `kill` and `lift` | `disable` and `enable` |
| the permission `flags.kill` | `flags.disable` |
| the events `flag.killed` and `flag.kill_lifted` | `flag.disabled` and `flag.enabled` |
| the change log's actions `kill` and `lift_kill` | `disable_flag` and `enable_flag` |
| `restore_on_lift` in the configuration | `restore_on_enable` |
| `iof flag kill` and `iof flag lift` | `iof flag disable` and `iof flag enable` |
| `IOF_REASON_KILL` in the agent, `Reason::Kill` in its Rust bindings | `IOF_REASON_DISABLE`, `Reason::Disable` |

**Enabling a flag is not turning it on.** By default it clears the flag's settings (IOF-71), so an active flag stays off until an operator chooses who gets it. With `restore_on_enable` the settings stay (IOF-72), and the devices they turn on get it again. Whatever asks to confirm it says both.

**Nothing keeps an old name working.** There are no users. An old name is refused and never ignored, because a name ignored here could leave a flag on that someone disabled: a route is not found, an unknown parameter, member, permission, event or configuration key is an error, and the client crate and the rollout schedules plugin take a flag that does not say whether it is disabled for an error, not for an enabled one.

**The device protocol does not change.** A flag set lists disabled flags under key 4, a number, so no name is on the wire. Only the comments of `protocol/iof.cddl` and the names and comments of the test vectors change. The route a connector calls carries no such name either. So released agents and connectors work on, and the version of the protocol stays.

**The plugin interface becomes 0.3.0.** A plugin reads event names and members of the API's answers, which its build does not check, so one built before would not see that a flag is disabled. Each component therefore declares the version it was built for, beside its name and needs, and the server refuses one that declares another or none. The migration stops each plugin that is on, with the reason. An install admin installs a version built for 0.3.0. The plugin keeps its grant, settings and storage. A rollout schedule that was running then pauses, since what it stored of its flag was made from the old names, until an operator resumes it.

**A database is renamed by a migration**, on SQLite and PostgreSQL: the table of disabled flags, the permissions of stored roles, the events that endpoints and plugins' grants choose, the deliveries of webhooks, and the actions and names in the change logs. Entries are rewritten so that one filter finds an action from before and after. A name that a person gave, such as a role's or a flag's, is left.

The change log's actions say `flag`, as `create_flag` does, because plugins are turned on and off too, and `set_plugin_enabled` is beside them in the list.

## Context

In other tools a kill switch is mostly a kind of flag kept for emergencies, permanent and wired in on purpose. In IoF it is an action on any flag, so the word told a newcomer the wrong thing, and a flag of that kind is outside IoF's scope (IOF-296). The web application already said Disable and Enable.

## Alternatives

**Keep the API's names and change only what people read.** Nothing would break. It lost because each person who meets both would have to learn that they are one thing, and the API, the command line and the agent are what most of IoF's users read.

**Keep the old names beside the new for a release.** It lost because nobody uses them, and two names for the action that matters in an emergency are one too many.

**Leave the change logs as they were written.** A log is a record. It lost because the action is a name the API gives, not the words of whoever acted: the web UI and a filter would need both names for ever. Who, when and what are untouched.

**Keep the plugin interface at 0.2.0**, since its functions do not change. It lost because an older rollout schedule would go on raising the percentage of a disabled flag, with no sign of it.

**Turn off and turn on.** It lost because those are what a setting does.
