# Custom fields: fields a device reports

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-10 |
| Author | Noah Grant |
| Design | [fields design](../../fields.md) |
| Requirements | IOF-40, IOF-115, IOF-260, IOF-262, IOF-301 |

## Decision

A device field can be marked as reported by devices: the firmware sets its values, a report carries them, only a connector delivers them, no operator sets them, and each value shows its source and time.

## Context

It was written as version 3 of the fields design, a draft awaiting approval when the designs became living documents, so the [fields design](../../fields.md) does not hold it yet. `git show e9ac8f4:design/fields/v3.md` prints its full text. It builds on [Custom fields: richer conditions for groups](2026-12-09-richer-group-conditions.md), which is proposed too.

## Proposed text

Accepting this decision writes the sections below into the design, in place of the sections of the same name, and adds those the design does not have.

### Summary

A project's admins name the **custom fields** its devices and its flags can carry. An operator gives a device or a flag values for them, such as `site` = `oslo`, or, for a field defined as reported by devices, the device reports its own, such as `channel` = `beta`. A group can be **defined by fields** instead of listing its devices: it holds the devices whose values meet its conditions. Everything that takes a group, a setting, a percentage, a caller's limit, takes such a group unchanged. Membership is worked out when it is read and stored nowhere, so a device joins and leaves as its fields change, and its next flag set reflects it. A report carries the reported values, so the protocol and the agent change as [protocol design v2.1](../../protocol/decisions/2026-12-10-reported-field-values.md) says.

### Problem

A group lists device IDs, so an operator who wants "every device in Oslo" keeps that list by hand, and a flag says nothing about itself beyond a description. Many facts about a device, such as its release channel or a module fitted, are known only by the device, and copying them by hand doesn't scale.

### Requirements

#### Goals

- IOF-225: custom fields on devices and flags, set and shown through the API, `iof` and the web UI.
- IOF-226: a flag setting or a percentage for a group defined by its fields.
- IOF-256, IOF-257: equals, not equal, in a list and not in a list, all of them or any.
- IOF-258: version comparisons on the firmware version and on fields marked as versions.
- IOF-259: a device with no value for a field meets no condition on it.
- IOF-260 to IOF-262: a report carries the values of reported fields, which only a connector delivers and no operator sets, and they match like any other.
- IOF-301: a connector's key changes those values and nothing else.
- IOF-295: each of these through the API, `iof`, the web UI and the MCP server.
- IOF-237, IOF-240: a project's admins manage its field definitions, and nobody limited to groups does.
- IOF-238: a caller limited to groups can't set a device's values.
- IOF-42, IOF-187: each change is logged, and fields belong to one project.
- IOF-230: each action is in the web UI.

#### Non-goals

- **Signed reports** (IOF-115): a reported value is as true as the connector and device that send it.
- **A field both set.** Each device field is set by operators or reported by devices, never both.
- **Patterns, and conditions nested in conditions.** A group is one list, all of which hold or any.
- **Typed values.** A value is text, which a version comparison reads as a version.
- **Groups of flags**, or searching by a flag's fields.

### Constraints

| Constraint | Source |
|---|---|
| Flags are on or off; a field is never a flag's value | AGENTS.md, "Flags are on or off" |
| A limited caller can't widen its own reach | IOF-161, IOF-238 |
| IoF sets no maximum on fields, values or devices | AGENTS.md, "The consumer decides" |
| Messages are defined once, in `protocol/iof.cddl` | AGENTS.md |

### Design

#### Definitions and values

A **definition** is a name for devices' values or for flags' values; the two are separate lists. A name is one or more ASCII letters, digits, `-` and `_`, so it reads the same in a URL, a shell and a form. A **value** is text that is not empty and has no control character. A device or a flag has at most one value of each defined field.

Setting a device's or a flag's fields **replaces all of them**, as setting limits or a group's devices does: leaving one out removes it. A device field can be **marked as a version** when it is defined, and not later: its values are still any text. A name with no definition is refused. It can also be **marked as reported by devices**, when it is defined and not later, so the mark says where each of its values came from. A device must have checked in, so values never sit on an ID nobody can see.

Removing a definition removes its values from every device or flag that has one. A device field that a group's condition uses can't be removed: with one condition fewer the group would hold devices nobody chose.

Removing a device removes its values (IOF-95), and deleting a flag removes its values.

#### Fields a device reports

The firmware gives the agent core its values with `iof_set_fields` (`iof_agent::set_fields` in Rust), all of them each time. The core keeps pointers to them and no copy, so it sets no limit on how many or how long, and the firmware calls it again after each start. A report carries every value, under key 8, when they differ, or may differ, from those last delivered, and in a full report that has any; [protocol design v2.1](../../protocol/decisions/2026-12-10-reported-field-values.md) says when.

IoF applies them with the rest of a report, so a report it ignores as out of order changes none. A report with key 8, and a full report without it, replaces every reported value of the device. From such a report IoF takes only a value of a field marked as reported by devices that is text a field holds. Any other it leaves out, and still takes the rest of the report: refusing the report would lose its flag states, and a connector drops a refused report. It takes values only from the connector's check-in call, which needs a connector key (IOF-40), and that call changes no other custom field.

A device's replacement of its values is not an operator's change, so, like its firmware version, it is not in the change log, and no decision hook is asked.

Each value has a time, that of the check-in or the operator's change that gave the device that value; the same value again keeps it. A value set before this version has none.

#### Operator API

| Route | Does |
|---|---|
| `GET /v1/fields` | `{"device": [name], "flag": [name]}`, each sorted, and `versions` and `reported` with the device fields so marked, when there are any |
| `POST /v1/fields` `{"on", "name", "version", "reported"}` | Define a field on `device` or `flag`; `version` and `reported`, false when left out, mark a device field. 409 when it is defined |
| `DELETE /v1/fields/{on}/{name}` | Remove it and its values. 409 while a group's condition uses it |
| `PUT /v1/devices/{id}/fields`, `PUT /v1/flags/{name}/fields` `{"fields": {name: value}}` | Replace the values; of a device, those operators set. 404 for a name with no definition, 409 for one devices report |
| `PUT /v1/groups/{group}/match` `{"match": {name: value}}` or `{"conditions": [line or object], "any"}` | Replace the conditions; `match` is one `equals` for each value, and either one empty removes them. 400 for a condition that does not fit, 404 for a field with no definition |

A device and a flag carry `fields`, left out when empty, and a device carries `field_sources`, each value's `source`, `operator` or `device`, and `at`. A group carries `match` when its conditions are that different fields each equal a value and all must hold, so such a group reads as before, and otherwise `conditions`, as objects, with `any` when one is enough. The change log records them the same way. A group's `devices` lists its members whichever way it is defined. The change log gains `create_field`, `delete_field` (with how many values went), `set_device_fields`, `set_flag_fields` and `set_group_match`.

#### In `iof-client`, `iof` and the web UI

`iof-client` has a method for each route.

| Command | Does |
|---|---|
| `iof field list`, `iof field new <device\|flag> <name> [--as-version] [--reported]`, `iof field remove <device\|flag> <name> --yes` | Definitions |
| `iof device fields <id> [name=value]...`, `iof flag fields <name> [name=value]...` | Replace the values; with none and `--yes`, remove them all |
| `iof group match <group> [--any] [condition]...` | Replace the conditions, each a line as above; with none and `--yes`, remove them |

The web UI has `/ui/fields` for the definitions, shows values on the Flags, Devices and device pages and a group's conditions on the Groups page, and changes each, one `name=value` or condition a line, with a choice of all or any, after a confirmation, as the [web UI design](../../ui.md) says. A device's page shows each value's source and time, and its form holds only the values operators set.

#### Storage

Migration `0010` adds `field_definitions`, `device_fields`, `flag_fields` and the view `group_members`. Migration `0013` replaces its `group_matches` with `group_conditions`, each former term becoming an `equals`, adds the mark to a definition and `match_any` to a group, and adds the view `device_values`. Migration `0015` adds the `reported` mark to a definition and the time to a device's value. Each begins its keys with the project. A value's row references its definition and its device or flag, and goes with either. A condition's row references its definition, when it names a field, without cascading, so the database too refuses to widen a group.

### Alternatives considered

- **Do nothing: keep lists by hand.** No code. A script must then watch the fleet and rewrite each list.
- **A new kind of target beside groups**, such as a setting for "devices where `site` = `oslo`". Every setting, limit, count and page would need a second path.
- **Store the members of a field group** and update them on each change. Faster to read, and wrong whenever one of the writers forgets.
- **Compare versions in Rust and store each group's members.** Stored members go stale, as above.
- **Store a sort key beside each version**, so the view needs no collation. Every writer of a version, the check-in among them, would have to keep it, and the upgrade would have to fill it in.
- **A text-only language for conditions**, or objects only. Lines make `iof`, the web UI and a script share one parser, the server's; objects hold what a line can't say cleanly.
- **Mark a field as a version at any time.** One more route, for something chosen when the field is made.
- **Send only the values that changed.** Fewer bytes, but a lost or repeated report would leave IoF and the device disagreeing with nothing to show it.
- **Ask every device for a full report when a reported field is defined.** The values would arrive without anyone asking, at the cost of a message on every metered link.
- **Free-form fields with no definitions:** less to set up, but a mistyped name makes a new field and an empty group, and IOF-237 asks for definitions.
- **Change one value at a time:** safer for a script that knows one field, at the cost of two routes where the API otherwise replaces lists.
- **New permissions** for setting values: a custom role could hold exactly that. The built-in operator role is fixed by IOF-159, and the power is that of `groups.manage`.

### Failure modes and risks

| Failure | Effect | Handling |
|---|---|---|
| A field is defined after devices set it | Their values are not held until they change or a full report arrives | An operator asks for a full report |
| A device or connector reports a false value | The device joins a group it should not, and may get its flags | Reported fields are for facts a fleet trusts its devices to state; the value's source shows on the device |
| A device is moved into a caller's limit by what it reports | That caller reads and changes it | Limit callers by groups that list devices, or match fields operators set |
| A value is mistyped | The device is not in the group, and its flags follow the levels below | The group's page lists its members |
| A device reports a version that is not semantic | It meets no comparison | The device's page shows what it reported |
| A field was defined without the mark | Comparisons on it are refused | Remove it and define it again, which removes its values |
| A replace leaves out a field | The device leaves the groups that match it | The confirmation names the whole new value; the change log has it |
| A changed field moves a device out of a group that set a flag off | A lower level may turn it on | As taking it off a listed group does, with no decision hook asked; only `groups.manage` can |
| A device is removed and checks in again | It has no values, so it is in no field group | Set them again, as its settings (IOF-95, IOF-96) |
| Very many devices and field groups | Membership is worked out at each read | Indexed by project and device; storing members is the way out |
| Back out of the upgrade | An older server has no migration `0015` | Restore the backup taken before it, which loses later actions |

### Security

The new inputs are names, values and conditions, checked by the API; a condition's operands are stored as data and bound to the view, never as SQL; names are also checked before they reach a path, and every page escapes what it shows. A device sets only the values of fields marked as reported, through an authenticated connector, so it can move itself into and out of the groups that match those, and no others. A caller limited to groups changes no value, condition or definition, and can't read the definitions, so it can't widen what it reaches. Values are in the change log and shown to every reader of a device or flag, so they are no place for secrets or personal data.

### Validation

- API tests of defining, setting, changing and removing, of each condition, all of and any of, version order and the missing value, of a device joining and leaving, of each refusal and each role and limit, and of two projects.
- Server tests of a value from a connector's key, with no key and a wrong one, for an undefined field and an operator's, and of an operator's attempt; agent tests of when a report carries the values.
- Check-in tests that a changed field changes the device's next set.
- `iof-client`, `iof` and web UI tests of each action.
- Schema tests of what the database refuses, and of the upgrade of an earlier match.
- Browser tests that screenshot a group built with each condition.
