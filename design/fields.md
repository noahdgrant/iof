# Custom fields: labels on devices and flags, and groups defined by them

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all who may change which devices a group holds |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | [`api/fields.rs`](../server/iof-server/src/api/fields.rs), [`0010_fields.sql`](../server/iof-server/migrations/0010_fields.sql), [`ui/fields.rs`](../server/iof-server/src/ui/fields.rs) |
| Related | [Server design](server.md); [projects design](projects.md); [roles design](roles.md); [percentage rollout design](percentage.md); [web UI design](ui.md); [decision hooks design](decision-hooks.md) |

Approved by Noah Grant's decisions of 2026-12-08.

## Summary

A project's admins name the **custom fields** its devices and its flags can carry. An operator gives a device or a flag values for them, such as `site` = `oslo`. A group can be **defined by fields** instead of listing its devices: it holds the devices whose values match. Everything that takes a group, a setting, a percentage, a caller's limit, takes such a group unchanged. Membership is worked out when it is read and stored nowhere, so a device joins and leaves as its fields change, and its next flag set reflects it. The protocol and the agent do not change.

## Problem

A group lists device IDs, so an operator who wants "every device in Oslo" keeps that list by hand, and a flag says nothing about itself beyond a description.

## Requirements

### Goals

- IOF-225: custom fields on devices and flags, set and shown through the API, `iof` and the web UI.
- IOF-226: a flag setting or a percentage for a group defined by its fields.
- IOF-237, IOF-240: a project's admins manage its field definitions, and nobody limited to groups does.
- IOF-238: a caller limited to groups can't set a device's values.
- IOF-42, IOF-187: each change is logged, and fields belong to one project.
- IOF-230: each action is in the web UI.

### Non-goals

- **Fields the device reports.** Only operators set values; a report adds none, so no device can move itself into a group.
- **Anything but equality:** no ranges, patterns, "or" or "not". Two groups give "or".
- **Typed values.** A value is text.
- **Groups of flags**, or searching by a flag's fields.

## Constraints

| Constraint | Source |
|---|---|
| Flags are on or off; a field is never a flag's value | AGENTS.md, "Flags are on or off" |
| A limited caller can't widen its own reach | IOF-161, IOF-238 |
| IoF sets no maximum on fields, values or devices | AGENTS.md, "The consumer decides" |
| Messages are defined once; fields add nothing to them | AGENTS.md |

## Design

### Definitions and values

A **definition** is a name for devices' values or for flags' values; the two are separate lists. A name is one or more ASCII letters, digits, `-` and `_`, so it reads the same in a URL, a shell and a form. A **value** is text that is not empty and has no control character. A device or a flag has at most one value of each defined field.

Setting a device's or a flag's fields **replaces all of them**, as setting limits or a group's devices does: leaving one out removes it. A name with no definition is refused. These routes refuse a device that has not checked in; an [import](import.md) may bring values before the device, as groups and settings take its ID before it.

Removing a definition removes its values from every device or flag that has one. A device field that defines a group can't be removed: with one term fewer the group would hold more devices than anyone chose.

Removing a device removes its values (IOF-95), and deleting a flag removes its values.

### Groups defined by fields

A group is **listed**, holding the device IDs it was given, or **defined by fields**, holding a **match** of one or more `name = value` terms. It holds every device that has all of them, compared as exact text. It is never both:

- Setting a match on a group that lists devices is refused until the list is empty.
- Setting devices on a group that has a match is refused until the match is removed.
- Setting an empty match removes it, and the group is then a listed group with no devices. An empty match never means every device.

Only devices that have checked in are members, whatever values wait for one that has not.

Membership is a database view, `group_members`: the listed rows, and each device that satisfies a match. Resolution, check-ins, retries, percentages and the limit to groups all read it. Nothing is copied, so nothing can be out of date, and the next check-in after a change builds a new set if the content differs (IOF-19). A device that leaves a group falls back to the levels below it, and one in several groups gets off when any says off (IOF-11), as with listed groups.

A [decision hook](decision-hooks.md) is never asked about a device's values or a group's match: they are group membership, which is never asked about (IOF-221). What a hook is asked about a setting counts the devices a group holds by its match as it counts listed ones.

### Who may do what

What each route needs, and what each limit does there, is in "Each route" of the [roles design](roles.md). The reasons:

- A caller limited to groups changes no definition, value or match, since fields decide what its groups hold (IOF-238, IOF-161), and reads no definitions (IOF-240).
- A device's values and a group's match take `groups.manage`, as a group's devices do: each changes which devices a group holds.
- A flag's values take `flags.create`: whoever may describe a new flag.
- Definitions are for the `admin` role itself and no permission (IOF-237), so a custom role never manages them. A caller limited to its own flags is refused too, since removing one reaches every flag or every group.

No role gains or loses a permission. Values are shown wherever the device or flag is, to whoever may read it there.

### Operator API

| Route | Does |
|---|---|
| `GET /v1/fields` | `{"device": [name], "flag": [name]}`, each sorted |
| `POST /v1/fields` `{"on", "name"}` | Define a field on `device` or `flag`. 409 when it is defined |
| `DELETE /v1/fields/{on}/{name}` | Remove it and its values. 409 while a group's match uses it |
| `PUT /v1/devices/{id}/fields`, `PUT /v1/flags/{name}/fields` `{"fields": {name: value}}` | Replace the values. 404 for a name with no definition |
| `PUT /v1/groups/{group}/match` `{"match": {name: value}}` | Replace the match; `{}` removes it |

A device and a flag carry `fields`, and a group carries `match`, each left out when empty, so an install that uses none reads as before. A group's `devices` lists its members whichever way it is defined. The change log gains `create_field`, `delete_field` (with how many values went), `set_device_fields`, `set_flag_fields` and `set_group_match`.

### In `iof-client`, `iof` and the web UI

`iof-client` has a method for each route.

| Command | Does |
|---|---|
| `iof field list`, `iof field new <device\|flag> <name>`, `iof field remove <device\|flag> <name> --yes` | Definitions |
| `iof device fields <id> [name=value]...`, `iof flag fields <name> [name=value]...` | Replace the values; with none and `--yes`, remove them all |
| `iof group match <group> [name=value]...` | Replace the match; with none and `--yes`, remove it |

The web UI has `/ui/fields` for the definitions, shows values on the Flags, Devices and device pages and a match on the Groups page, and changes each, one `name=value` a line, after a confirmation, as the [web UI design](ui.md) says.

### Storage

Migration `0010` adds `field_definitions`, `device_fields`, `flag_fields`, `group_matches` and the view `group_members`. Each begins its keys with the project. A flag's value references its definition and its flag, and goes with either. A device's value references its definition, and removing the device removes it. A match's row references its definition without cascading, so the database too refuses to widen a group.

## Alternatives considered

- **Do nothing: keep lists by hand.** No code. A script must then watch the fleet and rewrite each list.
- **A new kind of target beside groups**, such as a setting for "devices where `site` = `oslo`". Every setting, limit, count and page would need a second path.
- **Store the members of a field group** and update them on each change. Faster to read, and wrong whenever one of the writers forgets.
- **Free-form fields with no definitions:** less to set up, but a mistyped name makes a new field and an empty group, and IOF-237 asks for definitions.
- **Change one value at a time:** safer for a script that knows one field, at the cost of two routes where the API otherwise replaces lists.
- **New permissions** for setting values: a custom role could hold exactly that. The built-in operator role is fixed by IOF-159, and the power is that of `groups.manage`.

## Failure modes and risks

| Failure | Effect | Handling |
|---|---|---|
| A value is mistyped | The device is not in the group, and its flags follow the levels below | The group's page lists its members |
| A replace leaves out a field | The device leaves the groups that match it | The confirmation names the whole new value; the change log has it |
| A changed field moves a device out of a group that set a flag off | A lower level may turn it on | As taking it off a listed group does, with no decision hook asked; only `groups.manage` can |
| A device is removed and checks in again | It has no values, so it is in no field group | Set them again, as its settings (IOF-95, IOF-96) |
| Very many devices and field groups | Membership is worked out at each read | Indexed by project and device; storing members is the way out |
| Back out of the upgrade | An older server has no migration `0010` | Restore the backup taken before it, which loses later actions |

## Security

The new inputs are names and values, checked by the API; names are also checked before they reach a path, and every page escapes what it shows. A device can't set its own values. A caller limited to groups changes no value, match or definition, and can't read the definitions, so it can't widen what it reaches. Values are in the change log and shown to every reader of a device or flag, so they are no place for secrets or personal data.

## Validation

- API tests of defining, setting, changing and removing, of matching on one and two terms, of a device joining and leaving, of each refusal and each role and limit, and of two projects.
- Check-in tests that a changed field changes the device's next set.
- `iof-client`, `iof` and web UI tests of each action.
- Schema tests of what the database refuses.

## Open questions

None.

## References

- [IoF requirements](../requirements/iof.md)
- [Server design](server.md)
