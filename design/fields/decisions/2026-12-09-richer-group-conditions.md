# Custom fields: richer conditions for groups

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-09 |
| Author | Noah Grant |
| Design | [fields design](../../fields.md) |
| Requirements | IOF-76, IOF-98, IOF-256, IOF-257, IOF-258, IOF-259, IOF-295 |

## Decision

A group's conditions can be not equal, in or not in a list, or a semantic version comparison on the firmware version or a field marked as a version; it holds the devices that meet all of them or any, and one with no value meets none on that field.

## Context

It was written as version 2 of the fields design, a draft awaiting approval when the designs became living documents, so the [fields design](../../fields.md) does not hold it yet. `git show e9ac8f4:design/fields/v2.md` prints its full text.

## Proposed text

Accepting this decision writes the sections below into the design, in place of the sections of the same name, and adds those the design does not have.

### Summary

A project's admins name the **custom fields** its devices and its flags can carry. An operator gives a device or a flag values for them, such as `site` = `oslo`. A group can be **defined by fields** instead of listing its devices: it holds the devices whose values meet its conditions. Everything that takes a group, a setting, a percentage, a caller's limit, takes such a group unchanged. Membership is worked out when it is read and stored nowhere, so a device joins and leaves as its fields change, and its next flag set reflects it. The protocol and the agent do not change.

### Requirements

#### Goals

- IOF-225: custom fields on devices and flags, set and shown through the API, `iof` and the web UI.
- IOF-226: a flag setting or a percentage for a group defined by its fields.
- IOF-256, IOF-257: equals, not equal, in a list and not in a list, all of them or any.
- IOF-258: version comparisons on the firmware version and on fields marked as versions.
- IOF-259: a device with no value for a field meets no condition on it.
- IOF-295: each of these through the API, `iof`, the web UI and the MCP server.
- IOF-237, IOF-240: a project's admins manage its field definitions, and nobody limited to groups does.
- IOF-238: a caller limited to groups can't set a device's values.
- IOF-42, IOF-187: each change is logged, and fields belong to one project.
- IOF-230: each action is in the web UI.

#### Non-goals

- **Fields the device reports.** Only operators set values; a report adds none, so no device can move itself into a group.
- **Patterns, and conditions nested in conditions.** A group is one list, all of which hold or any.
- **Typed values.** A value is text, which a version comparison reads as a version.
- **Groups of flags**, or searching by a flag's fields.

### Design

#### Definitions and values

A **definition** is a name for devices' values or for flags' values; the two are separate lists. A name is one or more ASCII letters, digits, `-` and `_`, so it reads the same in a URL, a shell and a form. A **value** is text that is not empty and has no control character. A device or a flag has at most one value of each defined field.

Setting a device's or a flag's fields **replaces all of them**, as setting limits or a group's devices does: leaving one out removes it. A device field can be **marked as a version** when it is defined, and not later: its values are still any text. A name with no definition is refused. A device must have checked in, so values never sit on an ID nobody can see.

Removing a definition removes its values from every device or flag that has one. A device field that a group's condition uses can't be removed: with one condition fewer the group would hold devices nobody chose.

Removing a device removes its values (IOF-95), and deleting a flag removes its values.

#### Groups defined by fields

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
| `at_least` | `modem>=2.0.0` | is a version at or above it |
| `below` | `modem<2.0.0` | is a version below it |
| `range` | `modem range 1.0.0..2.0.0` | is a version from one to the other, both in |

- Text is compared exactly. A listed value holds no comma and has no space at either end, so a list reads back from its line.
- A device with no value for a field **meets no condition on it**, `not_equals` and `not_in` included (IOF-259), so "every site but Oslo" takes in no device with no site.
- Versions are compared by SemVer 2.0.0 precedence: pre-releases come before their release, and build metadata is left out. A value that is not a semantic version, such as `2.3` or `nightly`, meets no comparison.
- Comparisons are only on `firmware.version`, which takes nothing else, and on a field marked as a version. This is separate from a flag's firmware limits (IOF-76, IOF-98), which stay major.minor.patch.

Only devices that have checked in have values, so only they are members.

Membership is a database view, `group_members`: the listed rows, and each device that meets the conditions. It compares versions with a collation the server registers on its connection, `iof_semver`, so another program that opens the data file can read the tables and not that view. Resolution, check-ins, retries, percentages and the limit to groups all read it. Nothing is copied, so nothing can be out of date, and the next check-in after a change builds a new set if the content differs (IOF-19). A device that leaves a group falls back to the levels below it, and one in several groups gets off when any says off (IOF-11), as with listed groups.

A [decision hook](../../decision-hooks.md) is never asked about a device's values or a group's conditions: they are group membership, which is never asked about (IOF-221). What a hook is asked about a setting counts the devices a group holds by its conditions as it counts listed ones.

#### Operator API

| Route | Does |
|---|---|
| `GET /v1/fields` | `{"device": [name], "flag": [name]}`, each sorted, and `versions` with the device fields marked, when there are any |
| `POST /v1/fields` `{"on", "name", "version"}` | Define a field on `device` or `flag`; `version`, false when left out, marks a device field. 409 when it is defined |
| `DELETE /v1/fields/{on}/{name}` | Remove it and its values. 409 while a group's condition uses it |
| `PUT /v1/devices/{id}/fields`, `PUT /v1/flags/{name}/fields` `{"fields": {name: value}}` | Replace the values. 404 for a name with no definition |
| `PUT /v1/groups/{group}/match` `{"match": {name: value}}` or `{"conditions": [line or object], "any"}` | Replace the conditions; `match` is one `equals` for each value, and either one empty removes them. 400 for a condition that does not fit, 404 for a field with no definition |

A device and a flag carry `fields`, left out when empty. A group carries `match` when its conditions are that different fields each equal a value and all must hold, so such a group reads as before, and otherwise `conditions`, as objects, with `any` when one is enough. The change log records them the same way. A group's `devices` lists its members whichever way it is defined. The change log gains `create_field`, `delete_field` (with how many values went), `set_device_fields`, `set_flag_fields` and `set_group_match`.

#### In `iof-client`, `iof` and the web UI

`iof-client` has a method for each route.

| Command | Does |
|---|---|
| `iof field list`, `iof field new <device\|flag> <name> [--as-version]`, `iof field remove <device\|flag> <name> --yes` | Definitions |
| `iof device fields <id> [name=value]...`, `iof flag fields <name> [name=value]...` | Replace the values; with none and `--yes`, remove them all |
| `iof group match <group> [--any] [condition]...` | Replace the conditions, each a line as above; with none and `--yes`, remove them |

The web UI has `/ui/fields` for the definitions, shows values on the Flags, Devices and device pages and a group's conditions on the Groups page, and changes each, one `name=value` or condition a line, with a choice of all or any, after a confirmation, as the [web UI design](../../ui.md) says.

#### Storage

Migration `0010` adds `field_definitions`, `device_fields`, `flag_fields` and the view `group_members`. Migration `0013` replaces its `group_matches` with `group_conditions`, each former term becoming an `equals`, adds the mark to a definition and `match_any` to a group, and adds the view `device_values`. Each begins its keys with the project. A value's row references its definition and its device or flag, and goes with either. A condition's row references its definition, when it names a field, without cascading, so the database too refuses to widen a group.

### Alternatives considered

- **Do nothing: keep lists by hand.** No code. A script must then watch the fleet and rewrite each list.
- **A new kind of target beside groups**, such as a setting for "devices where `site` = `oslo`". Every setting, limit, count and page would need a second path.
- **Store the members of a field group** and update them on each change. Faster to read, and wrong whenever one of the writers forgets.
- **Compare versions in Rust and store each group's members.** Stored members go stale, as above.
- **Store a sort key beside each version**, so the view needs no collation. Every writer of a version, the check-in among them, would have to keep it, and the upgrade would have to fill it in.
- **A text-only language for conditions**, or objects only. Lines make `iof`, the web UI and a script share one parser, the server's; objects hold what a line can't say cleanly.
- **Mark a field as a version at any time.** One more route, for something chosen when the field is made.
- **Free-form fields with no definitions:** less to set up, but a mistyped name makes a new field and an empty group, and IOF-237 asks for definitions.
- **Change one value at a time:** safer for a script that knows one field, at the cost of two routes where the API otherwise replaces lists.
- **New permissions** for setting values: a custom role could hold exactly that. The built-in operator role is fixed by IOF-159, and the power is that of `groups.manage`.

### Failure modes and risks

| Failure | Effect | Handling |
|---|---|---|
| A value is mistyped | The device is not in the group, and its flags follow the levels below | The group's page lists its members |
| A device reports a version that is not semantic | It meets no comparison | The device's page shows what it reported |
| A field was defined without the mark | Comparisons on it are refused | Remove it and define it again, which removes its values |
| A replace leaves out a field | The device leaves the groups that match it | The confirmation names the whole new value; the change log has it |
| A changed field moves a device out of a group that set a flag off | A lower level may turn it on | As taking it off a listed group does, with no decision hook asked; only `groups.manage` can |
| A device is removed and checks in again | It has no values, so it is in no field group | Set them again, as its settings (IOF-95, IOF-96) |
| Very many devices and field groups | Membership is worked out at each read | Indexed by project and device; storing members is the way out |
| Back out of the upgrade | An older server has no migration `0013` | Restore the backup taken before it, which loses later actions |

### Security

The new inputs are names, values and conditions, checked by the API; a condition's operands are stored as data and bound to the view, never as SQL; names are also checked before they reach a path, and every page escapes what it shows. A device can't set its own values. A caller limited to groups changes no value, condition or definition, and can't read the definitions, so it can't widen what it reaches. Values are in the change log and shown to every reader of a device or flag, so they are no place for secrets or personal data.

### Validation

- API tests of defining, setting, changing and removing, of each condition, all of and any of, version order and the missing value, of a device joining and leaving, of each refusal and each role and limit, and of two projects.
- Check-in tests that a changed field changes the device's next set.
- `iof-client`, `iof` and web UI tests of each action.
- Schema tests of what the database refuses, and of the upgrade of an earlier match.
- Browser tests that screenshot a group built with each condition.

### References

- [IoF requirements](../../../requirements/iof.md)
- [Server design](../../server.md)
