# Custom fields: labels on devices and flags, and groups defined by them

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all who may change which devices a group holds |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | [`api/fields.rs`](../server/iof-server/src/api/fields.rs), [`api/fields/edit.rs`](../server/iof-server/src/api/fields/edit.rs), [`0044_edit_fields.sql`](../server/iof-server/migrations/0044_edit_fields.sql), [`0038_field_choices.sql`](../server/iof-server/migrations/0038_field_choices.sql), [`conditions.rs`](../server/iof-server/src/conditions.rs), [`0010_fields.sql`](../server/iof-server/migrations/0010_fields.sql), [`0013_field_conditions.sql`](../server/iof-server/migrations/0013_field_conditions.sql), [`0015_reported_fields.sql`](../server/iof-server/migrations/0015_reported_fields.sql), [`connector_fields.rs`](../server/iof-server/src/connector_fields.rs), [`0029_connector_fields.sql`](../server/iof-server/migrations/0029_connector_fields.sql), [`made_groups.rs`](../server/iof-server/src/made_groups.rs), [`0031_groups_from_fields.sql`](../server/iof-server/migrations/0031_groups_from_fields.sql), [`web/src/fields`](../web/src/fields) |
| Related | [Server design](server.md); [projects design](projects.md); [access levels design](roles.md); [percentage rollout design](percentage.md); [web UI design](ui.md); [decision hooks design](decision-hooks.md) |

Approved by Noah Grant's decisions of 2026-12-08 to 2026-12-10.

## Summary

A project admin names the **custom fields** its devices and its flags can carry. An operator gives a device or a flag values for them, such as `site` = `oslo`, or, for a field defined as reported by devices, the device reports its own, such as `channel` = `beta`. A group can be **defined by fields** instead of listing its devices: it holds the devices whose values meet its conditions. Everything that takes a group, a setting, a percentage, a standing exclusion, takes such a group unchanged. Membership is worked out when it is read and stored nowhere, so a device joins and leaves as its fields change, and its next flag set reflects it. A report carries the reported values, so the protocol and the agent change as [protocol design v2.1](protocol/decisions/2026-12-10-reported-field-values.md) says.

## Problem

A group lists device IDs, so an operator who wants "every device in Oslo" keeps that list by hand, and a flag says nothing about itself beyond a description. Many facts about a device, such as its release channel or a module fitted, are known only by the device, and copying them by hand doesn't scale.

## Requirements

### Goals

- IOF-225: custom fields on devices and flags, set and shown through the API, `iof` and the web UI.
- IOF-226: a flag setting or a percentage for a group defined by its fields.
- IOF-256, IOF-257: equals, not equal, in a list and not in a list, all of them or any.
- IOF-385: a condition that the value starts with one of a list of prefixes.
- IOF-258: version comparisons on the firmware version and on fields marked as versions, by an order that takes dotted numbers of any length.
- IOF-259: a device with no value for a field meets no condition on it.
- IOF-343: a field marked as one that must be known, and a device with no value for it.
- IOF-260 to IOF-262: a report carries the values of reported fields, which only a connector delivers and no operator sets, and they match like any other.
- IOF-348, IOF-349: a connector's check-in carries the values of fields defined as set by the connector, which nothing else sets.
- IOF-301: a connector's key changes those values and nothing else.
- IOF-363 to IOF-366: a field that makes a group of each of its values, with a limit or none, and what an operator may do to such a group.
- IOF-367: removing a group.
- IOF-295: each of these through the API, `iof`, the web UI and the MCP server.
- IOF-401, IOF-402: a field whose values operators set can take only the values its choices list, and a list is refused over values outside it.
- IOF-407: any part of a definition can be [edited](#edit-a-field).
- IOF-237, IOF-240: a project admin manages its field definitions.
- IOF-238: only a project admin sets a device's values.
- IOF-42, IOF-187: each change is logged, and fields belong to one project.
- IOF-230: each action is in the web UI.

### Non-goals

- **Signed reports** (IOF-115): a reported value is as true as the connector and device that send it.
- **A field with two sources.** Each device field is set by operators, reported by devices, set by the connector or set by a plugin, and by nothing else.
- **Patterns beyond a prefix, and conditions nested in conditions.** A group is one list, all of which hold or any.
- **Typed values.** A value is text, which a version comparison reads as a version. [Choices](#choices) say which text a field may take, and make it no type.
- **Groups of flags**, or searching by a flag's fields.

## Constraints

| Constraint | Source |
|---|---|
| Flags are on or off; a field is never a flag's value | AGENTS.md, "Flags are on or off" |
| A member can't change which devices a group holds | IOF-159, IOF-238 |
| IoF sets no maximum on fields, values or devices | AGENTS.md, "The consumer decides" |
| Messages are defined once, in `protocol/iof.cddl` | AGENTS.md |

## Design

### Definitions and values

A **definition** is a name for devices' values or for flags' values; the two are separate lists. A name is one or more ASCII letters, digits, `-` and `_`, so it reads the same in a URL, a shell and a form. A **value** is text that is not empty and has no control character. A device or a flag has at most one value of each defined field.

Setting a device's or a flag's fields **replaces all of them**, as setting limits or a group's devices does: leaving one out removes it. A device field can be **marked as a version**: its values are still any text. A name with no definition is refused. It can also be **marked as reported by devices**, or **as set by the connector**. Each part of a definition is chosen when the field is defined and can be [edited](#edit-a-field) later. A device field can also be [marked as one that must be known](#a-field-that-must-be-known). These routes refuse a device that has not checked in; an [import](import.md) may bring values before the device, as groups and settings take its ID before it.

Removing a definition removes its values from every device or flag that has one. A device field that a group's condition uses can't be removed: with one condition fewer the group would hold devices nobody chose.

Removing a device removes its values (IOF-95), and deleting a flag removes its values.

### Edit a field

A project admin can edit any part of a definition, several at once, in one transaction (IOF-407; [decision](fields/decisions/2026-12-21-edit-a-device-field.md)). What the edit leaves out stays as it is, and an edit that changes nothing is taken and not logged. An edit may carry `was`, the parts as the caller read them, and is then refused with 409 if any has changed since, so it writes over no one else's change; the web UI sends every part of the field but its name, which the path gives, as it read it.

- **Its name.** The values, the groups' conditions, the flag templates and the groups the field made follow, and a name another field has is refused. Each group it made keeps its own name, since settings, templates and plugins name it so, and a check-in finds it by its condition, so its value gets no second group. IoF takes only the new name afterwards: firmware, a connector or a plugin that sends the old one is ignored, and the device loses the value at its next report or check-in.
- **The version mark.** Taking it off is refused while a group compares versions of the field, naming each. Putting it on is not refused: a value that is no version meets no comparison.
- **Who sets its values.** Each device keeps its value until the new source gives one, and shows who gave it, as `given_by` beside the source. A field that operators set or devices report must say whether it must be known when the connector or a plugin comes to set it. Choices and the mark for making groups that the new source can't have are refused until the same edit takes them off.
- **Whether it must be known.** Marking the field can only turn flags off, and [taking the mark off](#a-field-that-must-be-known) can turn them on.
- **[Choices](#choices)** and **[the groups it makes](#groups-a-field-makes)**, as those sections say.

A **preview** of the same edit answers how many devices have no value, how many of them would get a flag turned on or off, and those counts for each flag. It refuses what the edit would, but asks no decision hook. The change log records `edit_field` with the old name and the definition before and after.

### Choices

A flag field, or a device field whose values operators set, can list its **choices**, the values it may take, when it is defined or later (IOF-401; [decision](fields/decisions/2026-12-18-choices-for-a-fields-values.md)). A mistyped value of a field without them leaves a device out of every group built on the field, with nothing to show why.

- **What takes them.** A field devices report, the connector sets or a plugin sets takes none, since IoF does not choose its values: a report or a check-in is not refused for a value, so one outside the list could only be dropped.
- **What a list is.** Each choice is text a value can be, given once, kept in the order given, which is the order they are offered in. An empty list takes the list off, and the field then takes any value.
- **Where it holds.** A value outside the list is refused, naming the choices, wherever an operator sets one: a device's or a flag's values, a flag template's, and an import's.
- **Values outside a new list.** Giving or changing the list is refused while a value of the field that a device, a flag or a flag template has lies outside it, naming each such value (IOF-402). The operator changes those first, so no device leaves a group unasked.
- **Who may.** As any change to a definition: a project admin. The change log records it as any [edit](#edit-a-field), and `create_field` carries the list it was given.

### Groups defined by fields

A group is **listed**, holding the device IDs it was given, or **defined by fields**, holding one or more **conditions** and whether a device must meet **all** of them, the default, or **any**. It is never both:

- Setting conditions on a group that lists devices is refused until the list is empty.
- Setting devices on a group that has conditions is refused until they are removed.
- Setting none removes them, and the group is then a listed group with no devices. No conditions never means every device.

A condition names a device field, or `firmware.version`, which no field can be called, since a name holds no `.`. It is written as an object or as one line:

| `op` | Line | Holds when the value |
|---|---|---|
| `equals` | `site=oslo` | is that text |
| `not_equals` | `site!=oslo` | is other text |
| `in` | `site in oslo,bergen` | is one of these |
| `not_in` | `site not in oslo,bergen` | is none of these |
| `starts_with` | `vin^=1FT,1FM` | starts with one of these |
| `at_least` | `modem>=2.0.0` | is a version at or above it |
| `below` | `modem<2.0.0` | is a version below it |
| `range` | `modem range 1.0.0..2.0.0` | is a version from one to the other, both in |

- Text is compared exactly, case included. A listed value is not empty, holds no comma and has no space at either end, so a list reads back from its line. A prefix is text too: `_` and `%` in it are only themselves, so `database^=ups_` takes in `ups_eu` and not `upsx` (IOF-385).
- A device with no value for a field **meets no condition on it**, `not_equals` and `not_in` included (IOF-259), so "every site but Oslo" takes in no device with no site.
- A **version** is one or more numbers joined by `.`, such as `38.30`, `1.2.3` or `1.2.3.4`, and may then carry a pre-release and build metadata as SemVer 2.0.0 writes them, such as `1.2.3-rc.1+b7`. Versions are compared number by number from the left, as numbers, so `1.10` is after `1.9` and `2024.01` is `2024.1`, and a missing number counts as 0, so `2.3` is `2.3.0` (IOF-258). Then a pre-release comes before its release, and pre-releases are ordered as SemVer orders them. Build metadata is left out. Every semantic version keeps its SemVer order. A value in any other form, such as `nightly` or `v2`, meets no comparison.
- Comparisons are only on `firmware.version`, which takes nothing else, and on a field marked as a version. A flag's firmware limits (IOF-76, IOF-98) compare numbers in the same order and take no pre-release, as the [protocol design](protocol.md#flag-set) says.

Only devices that have checked in are members, whatever values wait for one that has not.

Membership is a database view, `group_members`: the listed rows, and each device that meets the conditions. It compares versions with a collation the server registers on its connection, `iof_version`, so another program that opens the data file can read the tables and not that view. PostgreSQL compares with a function in the database, `iof_version_key`, held to the same order ([decision and measurement](server/decisions/2026-12-14-versions-on-postgresql.md)). Resolution, check-ins, retries, percentages and the limit to groups all read it. Nothing is copied, so nothing can be out of date, and the next check-in after a change builds a new set if the content differs (IOF-19). A device that leaves a group falls back to the levels below it, and one in several groups gets off when any says off (IOF-11), as with listed groups.

A [decision hook](decision-hooks.md) is never asked about a device's values or a group's conditions: they are group membership, which is never asked about (IOF-221). What a hook is asked about a setting counts the devices a group holds by its conditions as it counts listed ones.

### A field that must be known

A device with no value for a field is in no group that uses it, so a flag on for all devices and off for `tier=vip` would be on for a VIP whose tier IoF does not yet have. A device field can be marked with `must_be_known` (IOF-343). It is false when left out, but for a field [the connector sets](#fields-the-connector-sets), which must say either way: either answer is wrong for some fields, and one of them is unsafe. Then step 6a of [resolution](server.md#resolving-a-devices-flags) applies: a device with no value for it gets off a flag that a group using the field sets off, or to a percentage under 100%. With `tier` marked, and that flag:

| Device | Gets |
|---|---|
| `tier=vip` | Off |
| `tier=standard` | On |
| No value for `tier` | Off |

So whoever supplies `tier` gives every device one, `standard` included. A field where no value means "none of these", such as a tag only testers carry, is left unmarked. The device's own setting still decides for it (IOF-9), a flag closed as kept is still on (IOF-265), and a [frozen flag](freezing.md) keeps the devices it stored (IOF-270); a [standing exclusion](server.md#standing-exclusions) that holds the device keeps it off before any of them (IOF-400). The check-in, `flag status`, stale reports, previews and import counts all apply it.

A device's page and `GET /v1/devices/{id}` name each such field the device has no value for, as `missing_fields`, and a flag it keeps off has the `level` `missing_field`.

It holds off devices that no group is known to hold, so what a [decision hook](decision-hooks.md#what-is-asked-about) is asked counts them: removing such a setting, or setting a held device on, can turn a flag on. Changing the group's conditions so that they no longer use the field releases them too, and as group membership it asks no hook.

Taking the mark off a field releases them as well, and no group's membership changes, so the hooks [are asked](decision-hooks.md#what-is-asked-about) about each flag it turns on for some device (IOF-407). The definition and the counts are read again once they answer, and an edit that would now turn a flag on, or on for more devices, than the hooks were asked about is refused with 409. Marking a field asks nothing (IOF-224).

### Fields a device reports

The firmware gives the agent core its values with `iof_set_fields` (`iof_agent::set_fields` in Rust), all of them each time. The core keeps pointers to them and no copy, so it sets no limit on how many or how long, and the firmware calls it again after each start. A report carries every value, under key 8, when they differ, or may differ, from those last delivered, and in a full report that has any; [protocol design v2.1](protocol/decisions/2026-12-10-reported-field-values.md) says when.

IoF applies them with the rest of a report, so a report it ignores as out of order changes none. A report with key 8, and a full report without it, replaces every reported value of the device. From such a report IoF takes only a value of a field marked as reported by devices that is text a field holds. Any other it leaves out, and still takes the rest of the report: refusing the report would lose its flag states, and a connector drops a refused report. It takes values only from the connector's check-in call, which needs a connector key (IOF-40), and that call changes no other custom field.

A device's replacement of its values is not an operator's change, so, like its firmware version, it is not in the change log, and no decision hook is asked.

Each value has a time, that of the check-in or the operator's change that gave the device that value; the same value again keeps it. A value set before this version has none.

### Fields the connector sets

A device commonly knows little of itself, and the gateway or device server that calls IoF often knows more, such as a customer's tier. A device field defined with `"connector": true` takes its values from the connector's check-in alone (IOF-348, IOF-349), as `fields` beside the report:

```
POST /connector/v1/devices/SN-004211/check-ins

{"report": "<base64>", "fields": {"channel": "stable", "tier": "standard"}}
```

- `fields` replaces every value the connector set for the device before. A field it leaves out has no value, so `{}` clears them all.
- With no `fields`, the values stay. A connector that can't find them out leaves `fields` out.
- A name that is not a field the connector sets in the device's project is ignored, so one connector can serve projects that use different fields.
- A `fields` that is not an object, or a value of such a field that is not text a field holds, takes none of them: the device keeps its values, the server logs why, and the check-in succeeds. A 400 would make the connector drop the report.
- The values apply in the check-in's transaction, after its report and whether or not the report is applied as new, so a repeated report still carries them, and before the set is decided, so that check-in's set follows them.
- A value the connector gives again keeps its time.

An operator's value for such a field is refused, as is one from a file or a device's report, and an export leaves them out. A connector's values are not in the change log, and no decision hook is asked about them, as for reported ones. The [connector guide](../docs/connector.md) says when to send what. The [lookup design](lookup.md) has why.

### Fields a plugin sets

A device field defined with `"plugin": true` takes its values from the project's [field source](lookup.md#from-a-plugin) alone (IOF-338), a plugin asked at each check-in, and must say whether it must be known, as a connector's field must. At most one of `reported`, `connector` and `plugin` is true. Its values replace those the plugin set before, as a connector's do, a name that is not such a field is ignored, and a value that is not text a field holds, or a name given twice, takes none of them. An operator's value for it is refused, as is one from a file, a device's report or the connector, and an export leaves them out. A device's page shows `plugin` as the source of each, with its time. They are not in the change log, and no decision hook is asked about them.

### Groups a field makes

A group for each value a connector reports, such as one for each `site`, would otherwise be made by hand as each new site's devices appear. A project admin can mark a device field as one that **makes groups**, when it is defined or later, and take the mark off (IOF-363). Only a field the [connector sets](#fields-the-connector-sets) or [a plugin sets](#fields-a-plugin-sets) carries it: a device can't make groups by reporting values, and an operator makes their own.

- **One group for each value.** When a check-in brings a value of a marked field that no group is named for, IoF makes the group `field=value`, such as `site=oslo`, defined by the one condition that the field equals the value, in the check-in's transaction and before the set is decided, so the device is in it at that check-in (IOF-364). A check-in that brings no `fields` still makes the group of a value the device holds, so a group someone removed comes back.
- **What makes none.** A value with a space at either end can't be a group's name, since a list of groups would not show it. A group IoF did not make that has the name already is left as it is. Neither refuses the check-in: the server writes why to its log.
- **A limit, or none** (IOF-365). With the mark, the project admin may give `max_groups`, 1 or more. With none, there is no limit, and IoF sets no default. Once the field has made that many, a new value makes no group, and the server logs it; the groups made stay. A lower limit removes none. A group holds every device with its value, with no limit, like any group defined by fields.
- **A made group** (IOF-366) shows `made_by`, the field. It takes flag settings, percentages and limits of callers as any group does. Its condition can't be changed, and devices can't be listed in it. When no device has its value any more, it stays with its settings, so a device that comes back gets them again, and it counts toward the limit until someone removes it. A removed one is made again at the next check-in with its value.
- **Taking the mark off** leaves the field's groups as ordinary groups defined by fields, whose conditions an operator can change, and which no longer count toward any limit.
- The change log records each group made as `make_group`, naming the group, field, value and the device whose check-in made it, by the connector's key. Marking and unmarking is an [edit](#edit-a-field) of the field.
- An export carries the mark, its limit and each group's `made_by`, and an import restores them, as the [import design](import.md#groups-a-field-makes) says.

Groups made at check-ins are not put to [decision hooks](decision-hooks.md): a new group has no settings, so it turns nothing on.

**Removing a group** (IOF-367), any group, takes `groups.manage`, as creating one does. It is refused while a flag has a setting or percentage for it, since removing that can turn a flag on and goes to the decision hooks on its own. Its devices stay. The change log records `delete_group`.

### Who may do what

What each route needs is in ["Each route"](roles.md#each-route) of the access levels design. The reasons:

- A device's values and a group's match take `groups.manage`, as a group's devices do: each changes which devices a group holds.
- A flag's values take `flags.create`: whoever may describe a new flag.
- Definitions are for a project admin itself and no permission (IOF-237), since removing one reaches every flag or every group.

A device's values and a group's match are a project admin's, as `groups.manage` is. Values are shown wherever the device or flag is, to whoever may read it there.

### Operator API

| Route | Does |
|---|---|
| `GET /v1/fields` | `{"device": [name], "flag": [name]}`, each sorted, and `versions`, `reported`, `connector` and `must_be_known` with the device fields so marked, when there are any, `makes_groups`, `{name: {"max_groups"}}`, with `max_groups` left out for no limit, and `choices`, `{"device": {name: [value]}, "flag": {name: [value]}}`, with each part left out when no field of it has choices |
| `POST /v1/fields` `{"on", "name", "version", "reported", "connector", "must_be_known", "makes_groups", "max_groups", "choices"}` | Define a field on `device` or `flag`; `version`, `reported`, `connector`, `must_be_known` and `makes_groups`, false when left out, mark a device field. At most one of `reported` and `connector`, `must_be_known` is required with `connector`, and `makes_groups` takes `connector`; `max_groups`, 1 or more, takes `makes_groups`. `choices`, a list, takes a field operators set. 409 when it is defined. The answer gives `must_be_known` for a field the connector sets, and otherwise only when true |
| `DELETE /v1/fields/{on}/{name}` | Remove it and its values. 409 while a group's condition uses it |
| `PATCH /v1/fields/{on}/{name}` `{"name", "version", "reported", "connector", "plugin", "must_be_known", "makes_groups", "max_groups", "choices", "was"}` | [Edit](#edit-a-field) the parts given and leave the others. `was` holds the parts as the caller read them, in the same terms. One of `reported`, `connector` and `plugin` true makes it the source in place of the one before, and the one it has now false leaves the values to operators. `max_groups` `null` is no limit, and `choices` `[]` any value. 400 for parts that do not fit together or a `was` holding what no field could, such as two sources or a repeated choice, 409 for a field changed since the caller read it, as `was` gives it, a taken name, a version mark a group's condition needs, a value outside the choices, each named, and a definition that changed while the hooks were asked, 403 when a decision hook denies it |
| `POST /v1/fields/{on}/{name}/preview`, with the same body | `{"devices_without_value", "devices", "flags": [{"flag", "effect"}]}`: the devices with no value for the field, those the edit turns some flag on or off for, and the effect on each such flag. Changes nothing |
| `DELETE /v1/groups/{group}` | Remove a group. 409 while a flag's setting, or a key's or person's limit, names it |
| `PUT /v1/devices/{id}/fields`, `PUT /v1/flags/{name}/fields` `{"fields": {name: value}}` | Replace the values; of a device, those operators set. 400 for a value outside its field's choices, 404 for a name with no definition, 409 for one devices report or the connector sets. Values that let the device out of a [standing exclusion](server.md#standing-exclusions)'s group also need `standing-exclusions.manage` and are put to the decision hooks; those a device reports or the connector sets move it unasked (IOF-400) |
| `PUT /v1/groups/{group}/match` `{"match": {name: value}}` or `{"conditions": [line or object], "any"}` | Replace the conditions; `match` is one `equals` for each value, and either one empty removes them. 400 for a condition that does not fit, 404 for a field with no definition, 409 for a group a field made |

A device and a flag carry `fields`, left out when empty, and a device carries `field_sources`, each value's `source`, `operator`, `device`, `connector` or `plugin`, and `at`, with `given_by` where another source gave the value before the field's source changed. A group carries `match` when its conditions are that different fields each equal a value and all must hold, so such a group reads as before, and otherwise `conditions`, as objects, with `any` when one is enough. The change log records them the same way. A group's `devices` lists its members whichever way it is defined. A group a field made carries `made_by`. The change log gains `create_field`, `delete_field` (with how many values went), `set_device_fields`, `set_flag_fields`, `set_group_match`, `edit_field`, `make_group` and `delete_group`.

### In `iof-client`, `iof` and the web UI

`iof-client` has a method for each route.

| Command | Does |
|---|---|
| `iof field list`, `iof field create <device\|flag> <name> [--as-version] [--reported \| --connector] [--must-be-known \| --may-be-unknown]`, where `--connector` takes one of the last two, `iof field delete <device\|flag> <name> --yes` | Definitions |
| `iof device fields <id> [name=value]...`, `iof flag fields <name> [name=value]...` | Replace the values; with none and `--yes`, remove them all |
| `iof group match <group> [--any] [condition]...` | Replace the conditions, each a line as above; with none and `--yes`, remove them |
| `iof field create <device\|flag> <name> --choice <value>...`, `iof field create device <name> --connector ... --makes-groups [--max-groups N]` | Define a field with its [choices](#choices), or as one that makes groups; `iof field list` shows both |
| `iof field edit <device\|flag> <name> [--name <new>] [--as-version \| --as-text] [--operators \| --reported \| --connector \| --plugin] [--must-be-known \| --may-be-unknown] [--makes-groups \| --makes-no-groups] [--max-groups N \| --no-max-groups] [--choice <value>... \| --any-value]` | [Edit](#edit-a-field) the parts given. `--dry-run` shows what it would change, and a change to whether the field must be known that turns some flag on or off needs `--yes` |
| `iof group delete <group> --yes` | Remove a group |

The web UI defines device fields on `/device-fields`, under Fleet beside Groups, and flag fields in a section of Project settings, so the two read as the separate things they are ([decision](fields/decisions/2026-12-18-device-fields-under-fleet-flag-fields-as-details.md)). A flag's values are called its **flag fields** there too ([decision](fields/decisions/2026-12-21-flag-fields-by-one-name.md)): its page and a flag template's form list each flag field, with no value for one not set, and say where the fields are defined when the project has none. The web UI shows values on the Flags, Devices and device pages and a group's conditions on the Groups page, and changes each, one `name=value` or condition a line, with a choice of all or any, after a confirmation, as the [web UI design](ui.md) says. A device's page shows each value's source and time, and its form holds only the values operators set. The device fields page lists each field with its type, who sets it, whether it is required, its allowed values and the groups it makes. Create and Edit share one form, which calls a field that must be known **required** and its choices its **allowed values**, and shows only the parts the chosen source can have. Edit says what a new name means for whoever sends the values, and before it saves a change to whether the field is required, the flags that turn on or off and on how many devices. A refusal names the values outside a list. A definition is deleted with Delete, and Remove takes an entry out of a list, such as a choice. The form that creates a flag gives its values too, starting from a chosen template's. A group's condition that a field is, is not, is one of or is none of some values offers the field's allowed values, where it has them. Wherever a device's or a flag's values are set, a field with choices is a list of them, with no value among them, and one without is a box of text. A group's page says which field made it, offers no change to its conditions, and removes a group, naming the flags whose settings hold it.

### Storage

Migration `0010` adds `field_definitions`, `device_fields`, `flag_fields` and the view `group_members`. Migration `0013` replaces its `group_matches` with `group_conditions`, each former term becoming an `equals`, adds the mark to a definition and `match_any` to a group, and adds the view `device_values`. Migration `0015` adds the `reported` mark to a definition and the time to a device's value. Migration `0020` lets a value wait for a device that has not checked in. Migration `0028` adds the `must_be_known` mark to a definition, `0029` the `connector` mark, and `0031` the `makes_groups` mark and `max_groups` to a definition and `made_by` to a group, the name of the field, cleared when the mark is taken off. Migration `0038` adds `choices` to a definition, a JSON array of text or `NULL` for any value, which the database refuses on a field of another source. Migration `0044`, `0031` on PostgreSQL, adds `given_by` to a device's value: who gave it, where the field's source has changed since, and empty otherwise. Each begins its keys with the project. A flag's value references its definition and its flag, and goes with either. A device's value references its definition, and removing the device removes it. A condition's row references its definition, when it names a field, without cascading, so the database too refuses to widen a group.

## Alternatives considered

- **Do nothing: keep lists by hand.** No code. A script must then watch the fleet and rewrite each list.
- **A new kind of target beside groups**, such as a setting for "devices where `site` = `oslo`". Every setting, limit, count and page would need a second path.
- **Store the members of a field group** and update them on each change. Faster to read, and wrong whenever one of the writers forgets.
- **Compare versions in Rust and store each group's members.** Stored members go stale, as above.
- **Store a sort key beside each version**, so the view needs no collation. Every writer of a version, the check-in among them, would have to keep it, and the upgrade would have to fill it in.
- **A text-only language for conditions**, or objects only. Lines make `iof`, the web UI and a script share one parser, the server's; objects hold what a line can't say cleanly.
- **Send only the values that changed.** Fewer bytes, but a lost or repeated report would leave IoF and the device disagreeing with nothing to show it.
- **Ask every device for a full report when a reported field is defined.** The values would arrive without anyone asking, at the cost of a message on every metered link.
- **Free-form fields with no definitions:** less to set up, but a mistyped name makes a new field and an empty group, and IOF-237 asks for definitions.
- **Change one value at a time:** safer for a script that knows one field, at the cost of two routes where the API otherwise replaces lists.
- **Groups made from every value of every field**, with no mark: no setting to choose, and a field of serial numbers makes a group for each device.
- **A default limit on the groups a field makes.** Safer against a mistaken field, and wrong for some fleet, which AGENTS.md leaves to the consumer.
- **Remove a made group when no device has its value**: fewer stale groups, and a device that comes back loses the settings an operator gave its group.
- **New permissions** for setting values: the power is that of `groups.manage`, which only a project admin has.

## Failure modes and risks

| Failure | Effect | Handling |
|---|---|---|
| A field is defined after devices set it | Their values are not held until they change or a full report arrives | An operator asks for a full report |
| A device or connector reports a false value | The device joins a group it should not, and may get its flags | Reported fields are for facts a fleet trusts its devices to state; the value's source shows on the device |
| A field marked as one that must be known is given to only some devices | Every other device is off for the flags its groups turn off for some | Give every device a value; a device's page names what it lacks |
| A flag is set off for a group of such a field | Devices with no value go off too, toward the safe state; removing the setting releases them | Mark only fields whose values every device gets |
| A value is mistyped | The device is not in the group, and its flags follow the levels below | Give the field [choices](#choices); the group's page lists its members |
| A device reports a version in no form IoF compares | It meets no comparison | The device's page shows what it reported |
| A field was defined without the version mark | Comparisons on it are refused | [Edit](#edit-a-field) it |
| A field is renamed while firmware, a connector or a plugin sends the old name | Devices lose the value as they report or check in, and leave its groups | The web UI says who must send the new name; mark the field as one that must be known to keep such devices off |
| A field's new source never gives a device a value | The device keeps the old one | Its page shows who gave the value and when |
| A replace leaves out a field | The device leaves the groups that match it | The confirmation names the whole new value; the change log has it |
| A changed field moves a device out of a group that set a flag off | A lower level may turn it on | As taking it off a listed group does, with no decision hook asked; only `groups.manage` can |
| A device is removed and checks in again | It has no values, so it is in no field group | Set them again, as its settings (IOF-95, IOF-96) |
| Very many devices and field groups | Membership is worked out at each read | Indexed by project and device; storing members is the way out |
| Back out of the upgrade | An older server has no migration `0020` | Restore the backup taken before it, which loses later actions |
| A connector reports many values of a field that makes groups, such as a serial number by mistake | A group for each, until the limit | Set `max_groups`; take the mark off and remove the groups |
| A value has no group because a group IoF did not make has its name, or the limit is reached | Devices with it are in no group of the field | The server logs why at each such check-in; rename or remove that group, or raise the limit |
| An operator removes a made group to stop it | It comes back at the next check-in with its value | Take the mark off first |

## Security

The new inputs are names, values and conditions, checked by the API; a condition's operands are stored as data and bound to the view, never as SQL, and a prefix is compared as text, never as a pattern; names are also checked before they reach a path, and every page escapes what it shows. A device sets only the values of fields marked as reported, through an authenticated connector, so it can move itself into and out of the groups that match those, and no others. A connector's key also sets those of fields marked as set by the connector, so whoever takes it over can move devices between the groups that match those, and so turn on a flag set on for such a group; it can still create no flag, change no setting and set no operator's value (IOF-301). Through a field that makes groups it can also make new groups, up to the field's limit, which hold no setting until an operator gives one. Only a project admin changes a device's value, a condition or a definition, so a member can't change which devices a group holds. Values are in the change log and shown to every reader of a device or flag, so they are no place for secrets or personal data.

## Validation

- API tests of defining, setting, changing and removing, of each condition, all of and any of, a prefix that holds `_` or `%` and one in another case, version order with two, three and four numbers and pre-releases, and the missing value, of a device joining and leaving, of each refusal and each level, and of two projects.
- Server tests of a value from a connector's key, with no key and a wrong one, for an undefined field and an operator's, and of an operator's attempt; agent tests of when a report carries the values.
- Check-in tests that a changed field changes the device's next set.
- Check-in tests of a field that makes groups: a new value, a taken name, a value that can't be a name, the limit, an emptied group's settings, a removed group made again, a condition that can't change, and the mark taken off; and of removing a group that something names.
- API tests of an edit of each part and each refusal, of a rename with values, conditions, templates and made groups, of the preview against what the edit does, and of a hook that denies one.
- `iof-client`, `iof` and web UI tests of each action.
- Schema tests of what the database refuses, and of the upgrade of an earlier match.
- One list of versions, in order, that holds SQLite's collation, PostgreSQL's function and Rust's comparison to one order.
- Browser tests that screenshot a group built with each condition.

## Open questions

None.

## References

- [IoF requirements](../requirements/iof.md)
- [Server design](server.md)
