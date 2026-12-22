# Plugins: WebAssembly components the server runs in a sandbox

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all what a grant holds and what a failure does |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | [`plugins.rs`](../server/iof-server/src/plugins.rs), [`api/plugins.rs`](../server/iof-server/src/api/plugins.rs), [`api/attachments.rs`](../server/iof-server/src/api/attachments.rs), [`plugins/sandbox.rs`](../server/iof-server/src/plugins/sandbox.rs), [`plugins/host.rs`](../server/iof-server/src/plugins/host.rs), [`plugins/needs.rs`](../server/iof-server/src/plugins/needs.rs), [`iof-plugin-actions`](../server/iof-plugin-actions), [`field_source.rs`](../server/iof-server/src/field_source.rs), [`plugin.wit`](../server/iof-plugin/wit/plugin.wit), [`iof-plugin`](../server/iof-plugin), [the example](../server/plugins/example) |
| Related | [Server design](server.md); [roles design](roles.md); [web UI design](ui.md); [rollout schedules design](rollout-schedules.md); [decision hooks design](decision-hooks.md); [webhooks design](webhooks.md); [projects design](projects.md); [plugin guide](../docs/plugins.md) |

Approved by Noah Grant's decisions of 2026-12-08 and 2026-12-09.

## Summary

A system admin installs **plugins**: WebAssembly components on a published interface, which `iof-server` runs with Wasmtime. A plugin does only what it is granted. Its operations are the operator API's own routes, checked against its grant, logged under its name and put to decision hooks. It can be a decision hook itself. A plugin declares the memory and time one call needs, and is held to them unless a system admin gives others, within a maximum the install may set. A plugin that traps, errs, runs too long or passes its memory limit is stopped and shown as failed, with which limit and by how much, and the server goes on serving check-ins. Each call is a fresh instance, so what a plugin keeps, it keeps in the storage it is granted.

## Problem

The requirements ask for a small core, with optional features as plugins that operators turn on and off (IOF-196, IOF-197), written in any language that builds to a component, and held to what they are granted. A plugin runs inside the server that signs every flag set, so a fault in one must not stop check-ins or turn a flag on.

## Requirements

### Goals

- IOF-196: components on a versioned interface, proven with plugins in two languages.
- IOF-198, IOF-199, IOF-208: installed and turned on and off from the configuration file, `iof` and the web UI; off until turned on.
- IOF-200, IOF-231, IOF-234, IOF-239: only system admins install, grant and remove; a plugin has only its grant.
- IOF-241, which replaces IOF-201: a plugin declares its limits, a system admin may override and cap them, and what a plugin used is shown.
- IOF-202, IOF-203: a failure stops the plugin, is shown, and makes no change.
- IOF-204, IOF-205, IOF-206: changes logged under the plugin's name and put to decision hooks; a plugin as a hook.
- IOF-207, IOF-230: settings and status shown in `iof` and the web UI.
- IOF-236: a plugin offers actions that operators of a project call, held to the access the action says it needs.
- IOF-403: a plugin declares attachments, typed values a flag or a flag template holds, which the plugin checks when they are saved.
- IOF-216: a plugin's events reach webhooks.
- IOF-351: a plugin that chose it hears of a device's first check-in.
- IOF-337, IOF-339, IOF-341, IOF-342: a plugin as a project's field source, asked at check-ins ([lookup design](lookup.md#from-a-plugin)).
- IOF-232: installing and changing plugins is in the install's change log.

### Non-goals

- **Any plugin on by default** (IOF-208): the ones that ship, [rollout schedules](rollout-schedules.md) and [lookup](lookup.md#the-lookup-plugin), are off until a system admin turns them on, so a new or upgraded install runs none.
- **Pages of a plugin's own:** settings and status are all it shows (IOF-207).
- **A registry** to fetch plugins from: the operator gives the server the file.

## Constraints

- On SQLite check-ins and changes take one database connection in turn; on PostgreSQL they take turns by project ([decision](server/decisions/2026-12-21-turns-by-project-and-refusing-overload.md)). No transaction is open while a plugin's code runs, and what a call only reads runs [beside it](server.md#reads-beside-check-ins).
- IoF sets no default where a wrong one is unsafe: a hook's rule is required, and IoF sets no maximum. A wrong limit is not unsafe: too low stops the plugin, which makes no change, and too high is bounded by the maximum the install sets.

## Design

### The interface

[`plugin.wit`](../server/iof-plugin/wit/plugin.wit) is the package `iof:plugin`, with a version, which is 0.7.0 since a grant and an action's request carry a `role` in place of a `level` ([decision](roles/decisions/2026-12-22-roles-and-editors.md)), was 0.6.0 once they carried a level in place of a role and limits ([decision](roles/decisions/2026-12-19-four-access-levels.md)), was 0.5.0 once a plugin declared attachments and checked them ([below](#attachments), [decision](plugins/decisions/2026-12-18-attachments.md)), and was 0.4.0 once its storage was held by project ([below](#storage), [decision](projects/decisions/2026-12-17-renaming-a-project.md)), its actions describe what they take, where they go and what they answer ([decision](plugins/decisions/2026-12-17-action-descriptions.md)), a description carries a plugin's guide ([guides](server.md#guides)), a plugin can be a project's field source ([below](#field-source)), an HTTP request can carry its own `timeout-ms`, and an action can need `managing-groups`. The names of events and of the API's members count as part of it, since a plugin reads them and its build does not check them. A component declares the version it was built for ([below](#memory-time-and-names)), and one that declares another, or none, is refused when it is installed and stopped when it is called. An import of `host` would not tell, since a decision hook need not import it, and one that does not know an event allows it. A plugin exports `describe`, `start`, `on-event`, `on-timer`, `decide`, `supply`, `act`, `check-attachment` and `status`, and may import `host`. The server compiles against the same file. A change that breaks a built plugin is a new version of the package: the second number until 1.0, and the first after.

| Export | Called |
|---|---|
| `describe` | At install, with nothing granted, for a summary, the settings it takes and its actions |
| `start` | Once after the plugin is turned on, and after its grant, limits or settings change |
| `on-event` | For each event it receives, as the JSON a [webhook](webhooks.md) is sent |
| `on-timer` | When a timer it set is due |
| `decide` | Before a change that can turn a flag on, if it is a hook. It may only read |
| `supply` | At a check-in, if it is the project's field source, for the device's values of the fields a plugin sets ([below](#field-source)) |
| `act` | When an operator calls one of its actions, as [below](#actions) |
| `status` | After `start`, `on-event`, `on-timer` and `act`, in the same instance, for the lines to show |

Each call is a new instance. A hung or broken instance is thrown away with its memory, and a plugin that is a hook on its own change can be asked while it waits for that change.

[`iof-plugin`](../server/iof-plugin) is the Rust crate: a trait with the exports and one macro.

### The grant

A system admin replaces a plugin's whole grant at once. What it leaves out is not granted, and a new plugin has nothing.

| Field | Lets the plugin |
|---|---|
| `projects` | act in these projects, and hear their events |
| `role` | call the operator API in each of them as a key of that role would: `viewer`, `editor` or `project_admin`. Without a role it calls nothing |
| `events` | receive these of the [webhook events](webhooks.md) |
| `storage_bytes` | keep keys and values, in its projects and across the install, up to this many bytes in all of those it can reach ([below](#storage)) |
| `clock` | read the time and set timers |
| `hosts` | send HTTP requests to these `host` or `host:port` |
| `decision_hook` | be asked about changes in its projects, with `on_no_answer` of `allow` or `deny` |
| `field_source` | be asked for device field values at its projects' check-ins, with `timeout_ms` and `max_concurrent` ([below](#field-source)) |

The projects named must exist. Only a system admin grants, who is a project admin in every project, so no grant exceeds its giver (IOF-234), and no field of a grant can make a plugin a system admin.

A plugin has no other access to the machine. It is given WASI with no file, directory, environment variable, argument or socket, and clocks that stand still unless it has the clock. A request goes to a granted host only, over `http` or `https`, follows no redirect, may not set its own `Host` header, and its answer is read up to the plugin's memory limit. A request with a `timeout-ms` fails once that has passed without the whole answer, so a plugin can give up on a service and remember that it did, within its own time.

### Operations

`host.call(project, method, path, body)` serves an operator API route inside the server, as the web UI does for a person. So a plugin can do nothing the API can't, and every route's checks, change log entry, webhook event and decision hooks apply (IOF-204, IOF-205). The change log names the plugin, with `by_kind` `plugin`. A flag a plugin makes is its own, so a plugin is a kind of [flag owner](roles.md#flag-owners).

The grant is read again at each call of a host function, so a plugin turned off or changed while one runs can do nothing more with it.

### Events and timers

An event is queued for each plugin that is on, has not failed, and is granted both its project and its type, in the transaction of what it tells of. A plugin is not sent the events it caused. `host.emit` sends an event of type `plugin.<name>.<event>`, which webhooks and plugins that chose `plugin` receive.

A dispatcher looks each second for plugins with work: `start`, then queued events in order, then due timers, one call at a time for each plugin and each plugin beside the others. A queued event or timer is removed once its call returns, so a server that stops in between runs it again.

Turning a plugin off, or changing its grant, drops its waiting events and timers. Its storage stays until it is removed. Renaming a project changes no grant but the name, so it drops nothing, and a waiting event is delivered naming the project's name at delivery ([projects design](projects.md#renaming-a-project)).

### Storage

Each storage function, `storage-get`, `storage-set`, `storage-delete` and `storage-keys`, takes a `project` as `call` and `emit` do. A key with a project is held by that project: it is stored with the project, goes with it when the project is renamed, and the plugin reads or writes it only while it is granted the project. A key with no project is the plugin's across the install, and a rename leaves it as it is. A plugin keeps what is about one project in that project's keys, so it never puts a project's name in a key. `storage_bytes` counts what the plugin can reach: its install-wide keys and the keys of the projects it is granted. The keys of a project its grant no longer names are kept, and don't count. They are there again, and count again, if it is granted the project again, and go when the plugin is removed. Counting them would leave a plugin that filled such a project's keys unable to store anything, with no way to delete them. Granting the project again can put the plugin over its size, and then every `storage-set` is refused until the plugin deletes keys or a system admin raises `storage_bytes`.

A call names a project as the grant named it when the call began. A project renamed during the call keeps its place in the grant, and any other change to the grant ends the call, so the host acts in the project at the same place under its name now (IOF-386). It reads the name in the transaction that writes the key or the event, so a project created under the old name meanwhile gets nothing. A request of `call` that is already under way when the rename commits, such as one held by a decision hook, is refused (401), as a person's or a key's request would be; the plugin's later calls act in the renamed project.

### Limits and failure

A plugin is held to `memory_bytes` and `call_timeout_ms`. Memory counts the instance's linear memories and tables. The time counts one call's own work and its HTTP requests. It leaves out what its operations wait for in the server, such as a decision hook, however long, and what its other host functions that touch the database wait for, its storage, `emit`, the clock, timers and the check `fetch` makes before it sends, up to as long again as the limit over the call, after which waiting counts. So a busy database does not stop a plugin, and one that loops on a host function is still stopped. An HTTP request gives up once a tenth of the call's limit is left, whatever its `timeout-ms`, and fails at once with no time left, as any request fails, so the plugin can go on from a service that does not answer ([decision](plugins/decisions/2026-12-20-call-time.md)).

**Named.** The plugin is installed under the name it declares, so installing takes no name. `--as <name>` for the `iof` tool, `name` in a `[[plugins]]` entry and the page's name field install it under another, such as a second copy with other grants or settings. A name already installed is refused as a conflict that names the plugin there, by the fingerprint of its component, and suggests another name; there is no other way to update a plugin than the configuration file, which takes up a new file for an entry's name as before. An entry with no `name` is installed under the declared one, and two entries that come to one name are refused.

**Declared.** Only the plugin's author knows what it needs, so the component says. It carries a custom section named `iof:plugin-needs` holding JSON, `{"name": "watch", "interface": "0.7.0", "memory_bytes": 67108864, "call_timeout_ms": 500}`: a name that is valid for a plugin, the version of the interface it was built for, and both numbers above 0, and nothing else. The server reads it from the bytes, at the top of the component or inside a core module in it, before it compiles or runs anything. One that has none, has two, or cannot be read is refused, and the message says how to declare. The `export!` macro of the [`iof-plugin`](../server/iof-plugin) crate writes it for a Rust plugin, from a string literal and two number literals, with the version of the interface; a plugin in another language adds the section in its build. It is not in the WIT interface, so declaring needs changed no version of the interface.

**Overridden.** Installing takes no numbers. A system admin may give either limit in place of the declared one, at install and later with `iof plugin limit` or the web UI, and a `[[plugins]]` entry may carry `memory_bytes` or `call_timeout_ms`. A limit left out is the declared one, so setting limits again with one left out returns it. What is stored is the limit in force, and the declared needs beside it.

**Capped.** A system admin may set a maximum for any plugin in the configuration file's `[plugin_maximum]` table, `memory_bytes` and `call_timeout_ms`, each optional. IoF sets none. A plugin whose limit in force, declared or overridden, passes a maximum is refused at install and when its limits change, with a message naming the limit and both values and whether the plugin declares it. At each start the server writes the table into the database and records `set_plugin_maximum` in the install's change log, as `configuration`, when it changed. A maximum does not stop a plugin already installed, whose limits stay until they change; a `[[plugins]]` entry that would take a new file or limits over it can't be applied and stops the server from starting, as any such entry does.

**Used.** After each call, successful or not, the server keeps the most memory the instance held and the call's own time in milliseconds, rounded up so a call that ran at all is 1, and shows the largest of each as `used`, with `peak_memory_bytes` and `slowest_call_ms`. They count calls since the plugin was last turned on or changed, because a change of limits or grant makes the old figures about another plugin; a call that began before the change records nothing.

A plugin **fails** when a call traps, returns an error, runs past its time or is refused memory. It is stopped: shown as `failed` with why and when, and for a limit, which one and by how much: "it passed its memory limit of 4194304 bytes by 1048576 bytes" is the memory it asked to hold less the limit, and "it ran past its time limit of 200 ms by 12 ms" is its own time when the server stopped it less the limit, its waiting events and timers dropped, and not run again, a restart of the server included, until a system admin turns it on again or changes its grant, limits or settings. A failure makes no change of its own (IOF-203): what the call had already done through the API stays done and logged.

Wasmtime runs each call on a thread of its own, off the threads that serve requests, and interrupts it by epoch when its time is up. A call that is waiting rather than computing is dropped.

### Decision hooks

A plugin granted `decision_hook` and turned on is asked beside the project's [HTTP hooks](decision-hooks.md), with the same question and the same effect: one denial refuses the change. Its `decide` may call `GET` routes and send requests to its hosts, and may change nothing.

While it has failed, its `on_no_answer` rule stands for its answer (IOF-206). Turning it off, removing it or taking the grant away makes it a hook no more. Each project's change log records `add_plugin_hook` and `remove_plugin_hook`. A hook's `call_timeout_ms`, declared or overridden, must be under the server's request timeout, and a plugin over it is refused as a hook at grant and when turned on, with both values.

### Field source

A plugin granted `field_source` is the field source of each project its grant names, and a project has at most one: a grant that would give a project a second is refused, naming the plugin that is. Both members are required, with no default (IOF-341): `timeout_ms`, how long a check-in waits for the answer, the wait for a turn included, above 0 and under the server's request timeout, and `max_concurrent`, how many of these calls one server copy runs at once, above 0. What a check-in asks, and what it does with the answer, is in the [lookup design](lookup.md#from-a-plugin).

`supply` runs beside the plugin's other calls: it takes none of the plugin's turns, so one check-in does not wait for a timer, and calls for different devices run side by side up to `max_concurrent`, each in its own instance. A check-in that waits past `timeout_ms` drops the call, which goes on until it ends and is held to the plugin's limits as any call is: no answer in time does not stop the plugin, and a trap, an error or a passed limit does, though the check-in has gone on (IOF-342). It may call `GET` routes, use its storage, the clock, its settings, `fetch` and the log; it may not set a timer, emit an event or call any other route. `status` is not asked after it.

### Actions

A plugin's own work for an operator, such as starting a schedule, needs a way in that is not the system admin's settings. `describe` lists the plugin's **actions**, each with a name, a description, what it `needs`, what it takes, where it is offered, what it answers and whether it changes anything (IOF-393):

| Needs | The caller must |
|---|---|
| `reading` | hold `devices.read`: a viewer |
| `managing-groups` | hold `groups.manage`, a project admin: for an action whose answer decides which devices a group holds |
| `setting-a-flag` | be allowed to set the flag the request's `flag` names, for the group its `group` names or for all devices without one, as the routes that set a flag need it: `flags.set` for a group, or `flags.set-all` for all devices, and for an editor the flag among those it owns. A request with no `flag` is about every flag, such as a plugin's schedule templates for them, and needs a project admin; it names no `group` |

| Field | Holds |
|---|---|
| `input` | A JSON Schema of the request's body, in the subset below, with an object at the top |
| `result` | A JSON Schema of the answer, in the same subset. `{}` is any JSON |
| `applies-to` | `project`, offered on the plugin's page, or `flag`, offered on the page of the flag its input's required `flag` names |
| `changes` | Whether it changes anything |

The subset is what a form can show: `type` of `object`, `string`, `integer`, `number`, `boolean` or `array`; `enum` of text and numbers, each of the type; `properties`, `required` and `items`; `title`, `description` and `default`; and `format` `iof-flag` or `iof-group` on a string, for a flag picker and a group picker. `{}` is any JSON. The server checks each schema when the plugin is installed and refuses one that uses more, or an action for a flag whose input does not require a `flag` of the format `iof-flag`.

What a description is lives in one crate, `iof-plugin-actions` ([decision](plugins/decisions/2026-12-18-action-description-crate.md)): `Action` and `Attachment`, the subset and its format names, the check at install and against a body, and the reading of a string's choices from an answer. The server, the MCP server, `iof` and `iof-plugin` use it, and a Rust plugin writes its schemas with its types, each kind with only the keywords the subset gives it, so one outside the subset does not compile where a type can tell. The JSON is what the interface carries either way.

A string whose value names something the plugin holds, such as a schedule template, takes its choices from one of the plugin's own actions with `iof-choices`: `{"action", "list", "value", "label"}`, each text, where `action` is the reading action whose answer holds them, `list` the answer's array property, and `value` and `label` each item's property sent and shown ([decision](plugins/decisions/2026-12-18-action-input-choices.md)). It goes on a string with no `enum` or `format`, in the input or the result, at any depth. Once all of a plugin's actions are described, at install and at each update, the server refuses the plugin when the named action is not one of them, needs more than `reading`, says it changes something or requires an input property, so that a surface can run it with an empty body for any caller who may read; the refusal names the action, the property and which it is. The server keeps the keyword as the plugin wrote it, and does not call the action or hold a value to its choices: `act` is the plugin's, and refuses a value it does not hold. The choices are what the action answers the caller. As in JSON Schema, an object lets through a property it does not name, and an `integer` is a number with no fraction, `1.0` as well as `1`; a property that is not required may also be null.

`GET /v1/plugin-actions` lists each action of each plugin that is on and running in the project, with the plugin's name, for any operator of the project, so that each surface offers them with no code for a plugin: the web UI makes a form of each input, on the plugin's own place in the project ([web UI design](ui.md#a-plugins-place)) or the flag's page, and shows the answer by its `result`; `iof plugin act <plugin> <action>` takes each property as an option, with help made from the description, or the body as one JSON object; and the MCP server offers each as a tool named `<plugin>__<action>` whose input schema is the action's. Each reads a string's `iof-choices` by calling the named action with `{}` as the caller, once: the web UI as the form opens, showing a picker of the labels that sends the value; `iof plugin act` as it reads the action, listing them in `--help` as it lists an `enum` and refusing another value with the list; and the MCP server as it lists the tools, putting the values as the property's `enum` and the labels in its description, and leaving the keyword, which MCP clients do not know, out of the schema it hands out. A list that can't be read or is empty leaves the string typed, and the plugin decides. A plugin with pages of its own, such as rollout schedules, keeps them, and the web UI gives it no generic place, nor forms on a flag's page.

Each surface needs the names to fit it, so the server refuses to install a plugin otherwise. A plugin's name, whether declared or given at install, and an action's are ASCII letters, digits, `-` and `_`, with no `_` at either end and no `__`, so `<plugin>__<action>` names one action of one plugin. Some MCP clients refuse a tool name longer than 64 characters: the MCP server keeps the first 55 characters of a longer one and adds `-` and eight hex digits of a hash of the pair, the same in every build. Were two actions still one name, as with a server that let other names in, the second gets that mark too, and one that would still clash is left out with a line on the MCP server's standard error naming it. The top object's properties of an input are `iof plugin act`'s options, so each is ASCII letters, digits, `-` and `_`, none starts with `-` or `_`, none is `help`, `project` or `server`, which are `iof`'s own options, and no two are the same once `_` is `-`.

`POST /v1/plugins/{name}/actions/{action}` calls one, in the project the `IoF-Project` header names, with the action's own JSON as the body. It is the one plugin route that is not for system admins alone and works in a project. The server checks that the plugin is on, has not failed and is granted the project, refuses a body that does not match the action's `input` with 400, saying where (IOF-394), then holds the caller to the action's `needs`, and only then calls `act` with `{"action", "plugin", "project", "by", "by_kind", "body"}`, where `plugin` is the name the plugin is installed under, by which it finds its own attachments. The answer is the JSON `act` returns; an answer that is not JSON stops the plugin. A connector's key has no role and is refused.

`act` returning an error is a refusal, answered 400 with its words, and does not stop the plugin. A trap, a limit passed or an answer that is not JSON stops it as any other call does, and the caller gets 409. An action that needs `setting-a-flag` is recorded in the project's change log as `plugin_action` with the plugin, the action, the flag and the group, both null for one with no flag, under the caller's name; what the plugin then changes is its own, logged under its name and put to decision hooks as any plugin's change is.

An action that says it changes nothing may only read while it runs, as a decision hook may (IOF-395): the server refuses `call` with any method but GET, a write to or a removal from storage, `emit` and a timer, and, unlike a decision hook, `fetch` with any method but GET or HEAD, which never leaves the server, and then refuses the action with 400 and a sentence that says it tried, whatever the plugin answered, so the plugin need not check the refusal for the declaration to hold. The plugin goes on, and what it says of itself after the action is not kept. A decision hook may send any method, since asking a service that decides may take a POST; an action that changes nothing runs with no confirmation in the web UI and as a read-only MCP tool, so a request that could change another service would change it unasked. The web UI runs such an action with no confirmation, and the MCP server marks its tool read-only.

The server does one call of a plugin at a time, so an action never reads what an event or a timer is writing: the actions, `start`, events and timers of one plugin take turns.

The plugin must check what its request means, since the server checked only the caller's access to the flag. A plugin that makes a change with an action does so with its own role, which may be less than the caller's, and never more than its grant.

### Attachments

A plugin that needs a value for each flag, such as the schedule template of its rollout, declares it as an **attachment**, and the core keeps it with the flag and learns nothing of what it means (IOF-403, [decision](plugins/decisions/2026-12-18-attachments.md)). `describe`'s `attachments` lists each with a `name`, valid as an action's is, a `title` the web UI heads its section with, and a `schema` of its value: an object in the subset of an action's input, `iof-choices` included, whose choices come from the plugin's reading action as an input's do. The server refuses at install a plugin whose attachment has a bad name, an empty title or a schema outside the subset, or two with one name, saying which.

A flag or a [flag template](templates.md) has at most one value of each attachment of each plugin, kept as it was given. Setting one holds it to the schema, then calls the plugin's `check-attachment` with `{"attachment", "project", "flag", "template", "value"}`, one of `flag` and `template` null; an error is a refusal, answered 400 with the plugin's words, and nothing is stored. The check may only read, as an action that changes nothing may: a change it tries refuses the value. A trap or a limit passed stops the plugin, and the caller gets 409. Only a plugin granted the project can have its attachments set there.

A plugin that is off, has failed or is not granted the project is not asked: its attachments are kept and shown as from a plugin that is off, a value set meanwhile is held to the schema alone, and a flag template still gives a copy to each new flag, so creating a flag never fails because a plugin is off. Removing a plugin removes its attachments from every flag and template.

A flag's attachments are shown with it, each with its plugin's title and `plugin_on`, and left out of a flag with none; a list of flags shows each as it is stored. Setting one needs what setting the flag's field values needs: `flags.create`, and for an editor a flag it owns ([roles design](roles.md#editors-and-owned-flags)). The change log records `set_flag_attachment` and `remove_flag_attachment`, with the flag, the plugin, the attachment and the value, and the webhook event of both is `flag.attachment_set`. Each [decision hook](decision-hooks.md) question about a flag that has attachments carries them, as it carries `template`, and `flag.created` carries those a template gave. An [export](import.md) writes the attachments of each flag and template, and an import takes them back, holding each to its plugin being installed and, while the plugin declares it, to its schema, and asking no plugin; one a flag in the file leaves out stays.

`GET /v1/plugin-attachments` lists what the plugins granted the project declare, with `plugin_on`, for any operator of the project. From it the web UI makes a section of each, under its title, on the flag's page and in a flag template's form, with the form an action's input makes; `iof flag attach <flag> <plugin> <attachment>` and `iof template attach` take the schema's properties as options, as `iof plugin act` does, with `iof flag attachments` listing them and `detach` removing one; and the MCP server offers `<plugin>__<attachment>__flag` and `<plugin>__<attachment>__template`, each taking the flag or the template and the value, whose schema is the attachment's.

### Settings and status

`describe` also lists settings, each with a name, a description and a kind: `text`, `number` or `boolean`. Settings are replaced all at once, each checked against that list. `status` returns lines of a label and a value, which the server keeps and shows. Neither is secret from a system admin; the change log records the names of the settings given and not their values.

### Installing

`POST /v1/plugins` takes a name and the component, and optionally either limit. The server reads the declaration, checks the limits against the maximum, compiles the component and calls `describe` under those limits before it stores anything. The component is held in the database, so a backup holds the plugins.

A `[[plugins]]` entry of the configuration file names a plugin and its file, and optionally either limit and `enabled`. At each start the server installs it, or takes up a new file or new limits, and sets `enabled` if the entry has it. A limit the entry leaves out is the declared one, of a new file too. A new plugin is off without it. Removing an entry leaves the plugin installed. An entry that can't be applied stops the server from starting. Grants and settings are not in the file.

### State

| Table | Holds |
|---|---|
| `plugins` | Name, component, the limits in force and the declared needs, what its calls used, whether on, grant, settings, description, status and failure |
| `plugin_maximum` | The one row of the install's maximum, with a NULL for none |
| `plugin_storage` | Each plugin's keys and values, with the project that holds each or NULL for the install's |
| `flag_attachments` | Each flag's value of each plugin's attachment, which goes with the flag and with the plugin. A flag template keeps its own in its body |
| `plugin_events`, `plugin_timers` | What waits for each plugin, an event with its project |

### Operator API

Each route but the action and attachment routes needs a system admin and ignores the `IoF-Project` header.

| Route | Does |
|---|---|
| `GET /v1/plugins`, `GET /v1/plugins/{name}` | Each plugin's state, failure, grant, limits, declared needs, usage, settings, actions and status |
| `POST /v1/plugins`, `DELETE /v1/plugins/{name}` | Install, remove |
| `PUT /v1/plugins/{name}/enabled` | Turn on or off |
| `PUT /v1/plugins/{name}/grant`, `.../limits`, `.../settings` | Replace each. Limits take either, and one left out is the declared one |
| `POST /v1/plugins/{name}/actions/{action}` | Call an action: any caller the action's `needs` lets in, in a project |
| `GET /v1/plugin-actions` | The actions of the plugins on in the project, with all each describes: any operator of the project |
| `GET /v1/plugin-attachments` | The attachments the plugins granted the project declare: any operator of the project |
| `PUT`, `DELETE /v1/flags/{name}/attachments/{plugin}/{attachment}` | Set or remove a flag's attachment: whoever may set the flag's field values |
| `PUT`, `DELETE /v1/flag-templates/{name}/attachments/{plugin}/{attachment}` | Set or remove a flag template's attachment: whoever manages flag templates |

The install's change log gains `install_plugin`, `upgrade_plugin`, `delete_plugin`, `set_plugin_enabled`, `set_plugin_grant`, `set_plugin_limits`, `set_plugin_settings` and `set_plugin_maximum`. Entries the configuration file made name `configuration`.

`iof plugin` has `list`, `show`, `install`, `remove`, `enable`, `disable`, `grant`, `limit`, `set`, `actions` and `act`; `install` and `limit` take `--memory` and `--call-timeout` and no numbers otherwise. The web UI pages are in the [web UI design](ui.md), and a plugin's page there shows the limits in force, what the plugin asks for and what its calls used; the install form takes the same overrides, left empty for the declared limits.

## Alternatives considered

- **Numbers at install, as version 1.1 had.** The system admin can't know them and a wrong one is no safer than the author's, so the question went to the one who can answer it.
- **IoF choosing the limits, or a default.** The right numbers depend on the plugin, so a fixed value is wrong for most; the install's maximum is the bound IoF offers instead, and sets none.
- **A file beside the component, or a function the component exports.** A second file can be lost or swapped, and a function can only be called in an instance that needs limits to run. A section is in the one file, and is read without running it.
- **The maximum as a setting changed through the API.** Settings of the install, such as enabling a flag, are in the configuration file, and so is this. Its record is written when the server starts.

- **Native libraries or child processes:** neither holds a plugin to a grant without an operating system's help, which differs by platform.
- **One long-lived instance for each plugin:** faster, and keeps state in memory, but a trap leaves it unusable, a hang blocks every later call, and a hook on the plugin's own change would deadlock.
- **`wasi:http`:** the standard way out to the network. One function of our own is smaller to check against the named hosts, and the interface can gain `wasi:http` later.
- **Actions as settings.** Settings are the system admin's, and a schedule is made by whoever may set the flag, a person with no say over the install.
- **A caller's access checked by the plugin.** It can't see roles and ownership, and each plugin would check differently. An action says what it needs and the server checks it once.
- **An API of its own for plugins:** a second way to change IoF, which would drift from the routes that check roles, log and ask hooks.

## Security

A declaration is the plugin's own word, and a malicious component can claim anything. It is only a request: the maximum bounds it, a system admin sees it before turning the plugin on, and a call past it is stopped. The server reads it from the bytes with a bounded scan (nesting is limited, and every length is checked against what is left), and refuses one that is missing, repeated, malformed or has a field it does not know, so nothing in it is read as anything but two numbers. A new file taken up from the configuration changes the declared needs at once, so the maximum is checked again then.

A plugin is untrusted code, and so is what it says: names it gives are checked, and its summary, status, log lines and denial reasons lose control characters and are cut short before they are kept or shown. Pages escape them. The sandbox is Wasmtime's, and a fault in Wasmtime is a fault in the sandbox, so the server's dependency is kept current.

An action's request is the caller's, so a plugin treats `body` as untrusted input, and the server limits its answer to what the plugin's memory holds.

A plugin with a role and a host can send what it reads to that host. That is what granting both means.

A plugin's memory limit bounds one call. Calls of one plugin run beside each other only as decision hooks, one for each change waiting. CPU is bounded for each call and not in total: a plugin with work always queued keeps one core busy.

## Validation

`server/iof-server/tests/plugin_needs.rs` installs each way with no numbers, with an override, with no declaration, over a maximum and over the request timeout as a hook, and reads what calls used and why a plugin was stopped; `src/plugins/needs.rs` tests the scan. `server/iof-server/tests/field_source.rs` runs the probe as a field source: values that decide a first check-in's set, unchanged, a value it can't take and a name given twice, no answer in time, a request's own `timeout-ms`, what `supply` may not change, each failure, concurrent check-ins against a service that counts them, the later of two answers, a device removed or a grant changed while its call is held open, and its grant's refusals, two of them made at once among them. `src/sets.rs` tests that an answer dropped for a removed device stays dropped when a freeze has the set decided again. `server/iof-server/tests/plugins.rs` runs the example plugin, a test plugin that does what its settings say, and a plugin written by hand in WebAssembly text against a server: each grant with and without it, each way of failing with check-ins running, hooks under both rules, and the configuration file; and each action's access, its refusals, a plugin that refuses an action and one that crashes on it, a body that does not match an action's input, and an action that says it changes nothing trying each kind of change; a string whose choices name an action that is missing, needs more than reading, changes something or requires an input, each refused at install, and a value outside the choices that reaches the plugin. `tests/plugin_releases.rs` refuses an update that drops or changes the named action. `server/iof-plugin-actions` tests the subset, the check at install, the reading of choices and that what its types write is the JSON the check takes. `server/iof-server/tests/attachments.rs` installs the probe, whose attachment `note` takes a choice from `places`, and sets it on a flag and a template: a bad declaration refused at install, a value the schema or the plugin refuses, a check that tries to write and one that traps, each role, a template's copy, the plugin off and removed, a decision hook's question, the event, an export and an import. Those tests describe what they need with `text_plugin_describing` of `tests/support/plugins.rs`, the text plugin with the actions a test gives. The test plugin's actions take a field of each kind and have each place, and `tune`'s `place` takes its choices from `places`, and the `iof`, MCP and web UI tests run them with no code for it. The `iof` and web UI tests install and manage a plugin. The [rollout schedules design](rollout-schedules.md) has the tests of the plugin that uses actions.

## Rollout and back-out

Version 0.6.0 of the interface came with migration 0043 (0030 on PostgreSQL), which gave each grant a `level` in place of its `role`, `groups` and `own_flags` ([decision](roles/decisions/2026-12-19-four-access-levels.md)), and version 0.7.0 comes with migration 0045 (0032 on PostgreSQL), which renames it `role` and its `member` `editor` ([decision](roles/decisions/2026-12-22-roles-and-editors.md)). `act`'s request carries the caller's `role`. A plugin built for 0.6.0 is stopped when it is next called, until a version built for 0.7.0 is installed.

Version 0.5.0 of the interface comes with migration 0039 (0026 on PostgreSQL), which adds `flag_attachments`. It adds `attachments` to the description and the `check-attachment` export, and `plugin` to `act`'s request. A plugin built for 0.4.0 is stopped when it is next called, until a version built for 0.5.0 is installed. A template stored before it has no attachments, and needs no migration.

Version 1.2 adds migration 0012: the declared needs and usage columns, and the maximum's table. A plugin installed before it has the limits it was given as its declared needs, and a component that declares nothing still runs, but installing it again is refused; since interface 0.3.0 it does not run either. Components declare with the `export!` macro, which the example and rollout schedules plugins do; one built with it loads on a server without this version, since Wasmtime ignores a custom section, though that server asks for numbers.

Version 0.3.0 of the interface came with migration 0023 (0008 on PostgreSQL), which renames the events in each grant and stops each plugin that is on, since it was built for 0.2.0, until a version built for 0.3.0 is installed ([decision](../requirements/iof/decisions/2026-12-14-disable-and-enable.md)).

Version 0.4.0 of the interface came with migration 0035 (0022 on PostgreSQL), which adds the project of each key and of each waiting event, and adds `guide`, Markdown, to the description `describe` returns (IOF-399), which is kept with the description and needs no migration of its own, and the event `device.first_check_in` (IOF-351), which a plugin hears only when its grant chooses it. The same version adds the `supply` export, a request's `timeout-ms` and the `managing-groups` access, with migration 0036 (0023 on PostgreSQL), which adds the fields a plugin sets and when each device was last supplied. A plugin built for 0.3.0 is stopped when it is next called, until a version built for 0.4.0 is installed. The keys it had become install-wide keys, since there are no users yet and no plugin moves them ([decision](projects/decisions/2026-12-17-renaming-a-project.md)).

The action descriptions of 0.4.0 need no migration of their own: a description stored before it reads as actions that take any object, answer any JSON, go on the plugin's page and change something, and the plugin is stopped as above until a version built for 0.4.0 is installed ([decision](plugins/decisions/2026-12-17-action-descriptions.md)).

Migration 0011 adds the tables above, and lets the change logs and flag owners name a plugin. A new or upgraded install runs no plugin. Backing out is turning plugins off or removing them; an older server needs the database restored from before the upgrade. Version 1.1 changed the interface to 0.2.0, which adds the `act` export and the `actions` of a description, so a component built for 0.1.0 does not load; none was released.

## Open questions

None.

## References

- [WebAssembly Component Model](https://component-model.bytecodealliance.org/)
- [Wasmtime](https://docs.wasmtime.dev/)
