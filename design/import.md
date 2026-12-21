# Import and export: a project's state as one file

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all what an import leaves alone and who may make one |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | [`api/import.rs`](../server/iof-server/src/api/import.rs), [`api/import/counts.rs`](../server/iof-server/src/api/import/counts.rs), [`api/import_file.rs`](../server/iof-server/src/api/import_file.rs), [`api/export.rs`](../server/iof-server/src/api/export.rs), [`lined.rs`](../server/iof-server/src/lined.rs) |
| Related | [Server design](server.md); [access levels design](roles.md); [templates design](templates.md); [custom fields design](fields.md); [flag lifecycle design](lifecycle.md); [decision hooks design](decision-hooks.md); [webhooks design](webhooks.md); [MCP server design](mcp.md); [Rust design](rust-client.md); [import guide](../docs/import.md) |

## Summary

`iof export` writes a project's flags, groups, flag templates, settings and custom field values as one JSON file, and `iof import` makes a project match one. An import creates what the file names, changes what exists and removes nothing, in one transaction. A file with anything wrong is refused whole, naming the first line at fault. A dry run answers the same list of changes and makes none, and a count after it says how many devices each flag turns on and off for. The format is IoF's own, with a schema; other tools' files are converted outside the server.

## Problem

A team that moves to IoF has its flags and device lists elsewhere, and a large fleet is not set up one call at a time. A script of many calls can stop half way, and leaves a change log entry for each.

## Requirements

### Goals

- IOF-275: a documented format with a schema.
- IOF-276: an import in one transaction, a dry run, and a refusal that names the line.
- IOF-277: who may import, decision hooks, and one change log entry.
- IOF-278: an export that round-trips.
- IOF-400: a file carries a project's [standing exclusions](server.md#standing-exclusions), which it adds after the groups, and refuses closing as kept a flag one holds a device declaring.
- IOF-361: a new flag in a file starts from a [flag template](templates.md), and a project that requires one refuses a file without. The file carries the templates and the requirement.
- IOF-295: through the API, `iof` and the MCP server.
- IOF-320: how many devices each flag turns on and off for, before anyone confirms.

### Non-goals

- **Reading other flag tools' files** (IOF-300). `iof convert` writes an import file from them, outside the server, as the [converters design](converters.md) says (IOF-378 to IOF-384, [decision](../requirements/iof/decisions/2026-12-16-converters-from-other-tools.md)).
- **History, access and the install:** the change log, keys, people, levels, teams, owners, webhooks, decision hooks and plugins. Keys are secrets and people are one install's, so a file could not carry them to another.
- **A backup.** It restores no device state, so `iof-server backup` stays the way to keep an install.
- **Removing what the file leaves out** (IOF-276).

## Design

### The format

The [guide](../docs/import.md#what-the-file-says) describes each part and holds the sample file the tests import. The schema is `ImportFile` in the [OpenAPI document](../server/iof-server/openapi.json), so the API, the MCP tools and the web application read one definition.

- **What is left out stays.** Every member but `version` and a thing's name is optional. An empty file is valid and changes nothing.
- **A value that is one thing is replaced whole:** a flag's limits, a group's list of devices and its match or conditions, a flag template, and a field's group mark with its limit, as the routes for each replace them. Settings and field values are many things, each with a name, and are merged.
- **Nothing is undone.** `unset`, `"disabled": false` and `"templates_required": false` are refused, since the file says what is so and not what to remove. A flag that is disabled and in the file without `disabled` stays disabled, with a warning: an import must never turn on a flag someone turned off in an emergency. A [frozen](freezing.md) flag stays frozen in the same way.
- **A typo is refused.** A member the format lacks, a member given twice and a thing named twice are errors.
- **A lifecycle state is a word** of the list `FlagState` has, so a state the [lifecycle design](lifecycle.md) adds is added there and nowhere else in the format.
- `version` is 1. A change that an older server would read wrongly raises it.

### A flag in a file

A flag in a file may name a `template`: one the file makes, or one the project has.

- **A new flag starts from it.** The flag has the template's description, limits, owners, field values and settings, and then the file's own values, as one import (IOF-361). The comparison does it by making the template's parts changes of their own, in order, before the file's: `create_flag` with the template's name and owners, then `set_limits`, `set_flag_fields` and a `set_setting` for each setting the template gives, all on the line that names the template. What the file says of the same thing is compared with what the template gave, so a value the file gives takes its place and a value it leaves out stays the template's. A setting the file gives for the same target is written once, not twice, since the settings are written in one statement.
- **Why changes, and not a copy inside the creation.** The dry run shows what the template does, the counts of [how many devices a flag turns on](#the-counts) include it, the decision hooks are asked by the same code that asks about a file's own settings, and the change log's entry holds all of it. Each of them already reads a file as a list of changes.
- **Who may.** The permission to create a flag and no other (IOF-358): the template's parts are written with `flags.create`, and a file's own parts need what they need. An import that does more than create flags is a project admin's in any case.
- **Hooks.** What a template turns on goes to the [decision hooks](decision-hooks.md) as the file's own settings do, and each question about the flag has the template's name, as one about a flag made from a template has (IOF-356). A template that turns nothing on asks nothing (IOF-224).
- **What the template names can be gone.** A group or a flag field the template names that the project and the file lack refuses the file at the line that names the template, as using it would be refused with 409. The owners are checked as the flag is made.
- **A flag that exists.** A flag keeps the template it was made from. A file may name that one, which is how an export imports into the project it came from, and is refused for another, or for one when the flag was made from none, at the line of `template`. Nothing is changed by it.
- **Required.** In a project that requires a template, a file that creates a flag with none is refused whole, at the line of the flag's name (IOF-360).

The export names each flag's template as the flag records it, which stays after the template changes or goes (IOF-356).

### Templates and the requirement

The file carries the project's templates, so that it imports into a new project and exports the same (IOF-278, IOF-361), and the requirement, which the file only turns on ([decision](../requirements/iof/decisions/2026-12-15-templates-and-made-groups-in-an-export.md)).

- **`templates`.** Each is made, or replaces the project's of its name whole, as `PUT /v1/flag-templates/{name}` does, after the groups and fields and before the flags, so a flag of the file starts from the file's template. The flags made from one before keep what they were given. A group or flag field it names that the project and the file lack refuses it at its name's line. Its owners are a key's, person's, team's or plugin's ID, which are one install's, and are checked as it is written: a file whose templates name owners another project lacks is refused there with 409.
- **`templates_required`.** Only `true`, and it is turned on after the file's flags, so an export of a project that required templates only after making some flags with none imports. A file that turns it on with no template in the project or the file is refused at its line. A file never turns it off: that undoes a decision of the project admins, who make it with `iof template unrequire`.
- **Who may.** Both need `flag-templates.manage`, as their routes do. They change what every later flag starts with, and turn nothing on themselves, so no hook is asked of them.

### Choices

A field's definition in the file carries `choices` ([fields design](fields.md#choices)), and an export writes them.

- **The list.** A field that exists may be given a list or another one, which the import names `set_field_choices`, and a file that leaves `choices` out takes none off, as with the group mark.
- **The values.** A device's, a flag's or a flag template's value in the file is held to the list the file gives the field, or else to the project's, and one outside it is refused at its line.
- **Values the file leaves.** A list the file gives is refused at its line while a value the file does not replace lies outside it, a device's, a flag's or a template's, naming each (IOF-402). A file that gives the list and changes those values together is taken.

### Groups a field makes

A field's definition in the file carries `makes_groups` and `max_groups`, and a group `made_by`, the field that made it ([fields design](fields.md#groups-a-field-makes)).

- **The mark.** A field that exists is defined the same way but for the mark, which the file can add or change, as `set_field_groups`, and never takes off. Its groups are made at the check-ins that follow, not by the import.
- **A made group.** A new group with `made_by` matches one value of that field alone, and is commonly named `field=value`, or by the field's earlier name once the field was [renamed](fields.md#edit-a-field), and the field makes groups in the project or the file. It is made as one the field made, whatever the field's limit, since an export of a project whose limit was lowered holds more. A check-in looks for the group a value makes by its name `field=value`, then by its condition, so a second group the field made for the same value, the project's or the file's, is refused: no check-in would find it. A new group named `field=value` must have that value in its condition, since a check-in takes the group of that name as the value's ([decision](import/decisions/2026-12-21-one-made-group-per-value.md)). A group that exists keeps whoever made it, so `made_by` that differs is refused, and the file can't change the condition of one a field made or list devices in it, as its routes can't.

Devices are never created: they appear by checking in (IOF-12). A file may hold values for a device that has not, as a group may list one and a setting name one, so a fleet can be described before it is switched on. Values devices report are theirs to give (IOF-261), so the export leaves them out and an import refuses them.

### An import

1. **Read.** The whole file is read and each part keeps its line. Every error is collected, not only the first met. A definition that is refused is kept by name, as far as it could be read, so the lines that use it are not blamed for it.
2. **Compare.** The project is [read beside check-ins](server.md#reads-beside-check-ins), so nobody waits while a large file is compared. The comparison gives the changes in the order they are made: field definitions, groups, templates, flags, the requirement, then device values, reopening a flag before its other changes and closing it after them, since a closed flag takes no setting. What does not fit the project, such as a group nobody made, a setting of a flag that stays closed or a flag moved between kept and dropped, joins the errors.
3. **Refuse or go on.** The error with the lowest line is the answer, 400. With none, the first change by line that the caller may not make is refused with 403. An import given the `digest` of a [dry run](#the-dry-run) is refused with 409 when it would do anything else.
4. **Ask.** The changes that can turn a flag on go to the decision hooks, each as its own question, as the [decision hooks design](decision-hooks.md) has it. A denial refuses the file and names the line of the change. Closing a flag as kept and reopening one closed as dropped are among them. A flag the file closes as dropped is off afterwards, so nothing of it is asked. A file that changes who a group holds, by its members, its conditions or devices' values, is also judged by what it leaves, where the project has a hook: the devices whose groups or values it changes are read as for [the counts](#the-counts), or every device when it changes a group's conditions, and a setting that the file brings to turn a flag on for a device that had it off is asked about too, at the line of the setting, or of the change of the group or the device ([decision](decision-hooks/decisions/2026-12-17-an-import-is-judged-by-what-it-leaves.md)). A project with no hook reads no device for this. A few questions are out at a time, in the order of the lines, and the first denial ends the asking. The hooks have what the request timeout leaves after twice what reading and comparing took, which is kept for comparing again and writing. If some change is undecided by then the import is refused with 408, whatever the hooks' rules: a question never sent is not one without an answer.
5. **Write.** The project was free until now, so in the transaction that writes, the file is compared again with what the project then holds, always: a check-in can change what a setting does, or that a device declares a flag, and no log entry tells of it. The import is refused with 409 when this comparison's digest is not the first one's. Where the fleet was read to ask the hooks, it is read again in this transaction, and the import is refused with 409 when a setting turns a flag on for a device there that no hook was asked about: a check-in can bring a device into a group's new condition meanwhile. So what is written is what the hooks were asked about and the person saw. Then each change is made as its own route makes it, but that a group's devices, the settings and the devices' values are each written in one statement, not one for each row. Webhooks and plugins are told of each change to a flag, since whoever listens for a flag being disabled must hear of it however that was done.
6. **Log.** One entry, `import`, holds every change as its own entry's detail would, with what it replaced, and the names of the `flags` it changed. The log filtered by a flag finds the entry and shows that flag's changes only. An import that changes nothing is not logged.

The line is in the sentence and beside it: `{"error": "line 12: ...", "line": 12}`.

### The dry run

`POST /v1/import/preview` does the first three steps and answers what the import would: `summary`, how many fields, groups, templates, flags and devices of the file are created, changed and unchanged; `changes`, each with its `line`, its `action` as the change log names it, and what it sets and replaces; and `warnings`. It counts no devices: [the counts](#the-counts) follow it. It is a route of its own, and not a parameter, so that a client can know it only reads: `iof` makes it again after a failure, and an MCP client need not ask before it. No hook is asked, as for the [preview of a change to a flag](server.md#operator-api), so a file it accepts may still be denied.

Its `digest` is a hash of everything the answer tells: the changes with what they replace, the counts and the warnings, such as that a flag stays disabled. It also has, for each setting, what its devices have now from the settings beneath it: without that, a setting that changed nothing in the dry run could come to turn a flag on. The import takes it as `expected`, so that what a person confirmed is what is done, or nothing: the project and the file can both change between the two. The file's lines and order are not in it, nor how many devices a flag reaches, which moves with every check-in; whether any device ever declared a flag that the file closes or reopens is, for a caller who may know it. It is optional, since a script that imports a file from version control has nobody to confirm it.

Warnings refuse nothing. Closing or reopening a flag that a device has ever declared is one, and so is closing any flag as kept. A caller without `devices.read` is told that the move can reach devices whether or not any declared the flag, and that how many takes that permission.

### The counts

`POST /v1/import/preview/counts` takes the same file and answers, for each flag the import can turn on or off for a device, how many it does that for, with what [the lifecycle design](lifecycle.md#warnings-before-a-move) counts before a move: `{"flags": [{"flag": "dark-mode", "effect": {...}}]}`. `iof` and the import dialog ask for it as soon as they have shown the changes, so the changes never wait for it and nobody has to ask ([decision and measurement](import/decisions/2026-12-14-counts-after-the-changes.md)).

- **With all of the file's changes applied.** Each device's answer is worked out twice, with the project as it is and as the file leaves it: every flag's state, limits and settings, who each group lists, its conditions, and the field values that meet them. So a flag is counted too when the file names only a group it is set for, or a value that puts devices in one. A flag that is not in the answer stays as it is on every device.
- **One way of counting.** The same code counts for the [preview of a change to a flag](server.md#operator-api), which is a file of one change.
- **Beside check-ins.** The fleet is read in parts on [the connection that only reads](server.md#reads-beside-check-ins), each part in one moment, so no check-in waits, and neither does another read for longer than a part. Nothing is held for writing. A count whose caller has gone stops.
- **Of one project.** When the change log gains an entry of the project between two parts the count starts over, so it is never half of one state and half of another. A check-in makes no entry: it changes one device, which is counted as it was before or after.
- **Held to the dry run.** Given the dry run's `digest` as `expected`, it is refused with 409 when the import would no longer do what that showed. Without it, it counts what the file would do now.
- **Not in the digest.** The counts move with every check-in, so a fleet that is in use would refuse every import.
- **No hidden guess.** When counting fails, or takes longer than `request_timeout_seconds`, the changes are still true and can still be imported. The dialog says that the devices were not counted and why, and `iof` prints `counts` as `null`.

It needs what the import needs, and `devices.read`, whatever the file holds. Like the import it is a project admin's.

### Who may

An import may change anything, so one that does more than create flags needs a project admin, and a member makes none, whatever the file holds (IOF-277). Each change needs the permission its own route needs, which the [access levels design](roles.md#each-route) lists, a field definition or its group mark a project admin (IOF-237), a template or the requirement `flag-templates.manage`, and a standing exclusion `standing-exclusions.manage`. The [counts](#the-counts) also need `devices.read`. A caller that holds none of those permissions is refused before the file is read, so an interface can offer an import to whoever could use one.

An answer shows what the project holds now, such as the devices that leave a group, and even which lines are changes tells what it holds. So a file that says what a group holds, a value of a device or a device's setting also needs `devices.read`, whether or not the line changes anything. That is checked before the file is compared.

An export reads the settings and values of every device, so it needs `devices.read`.

### An export

The export is the state in the order it reads best, names sorted, indented with a value to a line. The same state gives the same bytes, so a file under version control changes only where the project did, and a round trip can be compared as text (IOF-278). Conditions that only name equal values are written as `match`.

### Size

The operator sets what limits a file: `max_body_bytes` its size, and `request_timeout_seconds` the time to send it, compare it, ask the hooks and write it. A file that takes longer changes nothing. The file is held in memory.

The last comparison and the writing hold the database, so check-ins and every other change wait for them, as for any transaction. The first comparison and the hooks hold nothing. Where the hooks were asked about what a file's changes of who groups hold turn on, the last comparison reads those devices too: the ones the file lists in a group, before or after, and gives values, or every device when it changes a group's conditions. On a fleet of 100,000 devices that held the database for up to three seconds ([decision and measurement](decision-hooks/decisions/2026-12-17-an-import-is-judged-by-what-it-leaves.md#measurement)). A first import of two field values for each of 100,000 devices held it for two seconds on SQLite and eleven on PostgreSQL, where checking foreign keys and writing indexes are most of it, on a development machine. The [guide](../docs/import.md#a-large-fleet) says how to split a fleet over several files, each an import.

### Storage

A device's values no longer reference its row: a migration drops that, and removing a device removes its values itself (IOF-95). A value for a device that has not checked in puts it in no group, since `group_members` starts from devices.

## Alternatives considered

- **YAML or TOML.** Easier to write by hand. A device list of a fleet is written by a program, which has JSON, and YAML reads some names as other types. One format is one parser to bound.
- **CSV for device lists.** The [guide](../docs/import.md#write-a-converter) turns one into the format in a few lines.
- **`iof` makes the calls one by one,** with no route. It can't be one transaction or one log entry, and the web UI and MCP would each need it again.
- **Make the project equal to the file,** removing the rest. IOF-276 rules it out, and a file that lists half the fleet would turn flags off for the other half.
- **A `dry_run` parameter on the import.** The caller that forgets it changes a fleet, and the API document could not mark the read as one.
- **Compare again only when the change log has a new entry.** It holds the database for less. It lost because check-ins are not logged, and one can change what a setting turns on.
- **Counting in the dry run itself.** Nobody would read the changes before a large fleet is read ([decision](import/decisions/2026-12-14-counts-after-the-changes.md)).
- **A lock on the project from the dry run to the import.** It would need no digest, but a person who leaves the dialog open would hold up everyone.
- **All of a file's questions to the hooks at once.** The wait is the shortest, but a large file runs the server out of connections, and a question that could not be sent looks like a hook that gave no answer. With the rule `allow` that let changes through that no hook had seen.
- **One log entry for each change.** An import of a fleet would bury every other entry.

## Failure modes and risks

| Failure | Effect | Handling |
|---|---|---|
| The server stops during an import | Nothing is changed | One transaction |
| The connection breaks before the answer | The caller does not know whether it was applied | Importing the same file again changes nothing the second time |
| The server has no socket left to ask a hook with | Nothing is changed | 503, whatever the hook's rule |
| A file makes more changes than the hooks can decide in one request | Nothing is changed | 408 says how many were decided; split the file or raise the timeout |
| The devices can't be counted, or not in time | The person does not know how many a flag reaches | The changes are shown all the same, and it is said that they are not counted |
| A file is imported into the wrong project | Flags and groups are made there | The dry run; the log entry holds what each change replaced |
| A file names a template the project and the file lack, or one that has since changed | The file is refused naming the line, or what the template gave is what it is when the file is imported, which the digest of a dry run tells | Put the template in the file, or make it first |
| A file's templates name owners the project lacks | The file is refused with 409 and changes nothing | Take the owners out of the file's templates, or add them after |
| A device's ID is mistyped | Its values and settings wait for a device that never comes | Remove it by its ID, as for a setting (IOF-95) |
| An older server reads a newer file | It would miss what it does not know | It refuses the version, or the member |

## Security

The file is input from an operator with power over the whole project. Its size is bounded before it is read, and its text goes to the database as parameters. An export holds device IDs and field values, so it is as private as they are; it holds no key or secret.

## Validation

- `iof-server/tests/import.rs`: the guide's sample imported and checked against the schema, the guide's answers, each error at its line, the dry run, the round trip, of a project with templates, the requirement and groups a connector's field made too, each permission and limit, hooks that allow and deny, hooks asked about what a file's changes of who groups hold turn on and about nothing else, files of thousands of settings and devices, the digest, the one log entry and the events.
- `iof-server/tests/import_counts.rs`: random files imported into random fleets, where each count is what the devices' own check-ins then show; a flag the file reaches only through a group; who is refused; a project that changes before and while it is counted.
- The level table in `tests/api.rs`, each MCP tool in `tests/mcp.rs`, and the methods and commands in the tests of `iof-client` and `iof-cli`.

## Open questions

None.
