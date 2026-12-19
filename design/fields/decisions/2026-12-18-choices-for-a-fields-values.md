# Custom fields: choices for a field's values

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-18 |
| Author | Noah Grant |
| Design | [fields design](../../fields.md#choices) |
| Requirements | IOF-401, IOF-402, IOF-225, IOF-237, IOF-240 |

## Decision

A flag field, or a device field whose values operators set, can list its **choices**: the values it may take, in the order they are offered. A project's admin gives the list when the field is defined or later, changes it, and takes it off. A value outside the list is refused wherever an operator sets one: the API, `iof`, the MCP server, the web UI, a flag template and an import. A field devices report, the connector sets or a plugin sets takes no choices.

Giving or changing the list is refused while a value of the field that a device, a flag or a flag template has lies outside it, naming each such value. An import that gives a list over values it leaves as they are is refused at the list's line the same way.

This reverses the fields design's non-goal "Typed values" in part: a value is still text, and a list says which text it may be. IOF-401 and IOF-402 are new.

## Context

A field's value was any text. A flag field such as a ticket's state is free text where it should be one of a few values, and a mistyped value of a device field set by operators, such as `standrd` for `standard`, quietly leaves the device out of every group built on the field. Its flags then follow the levels below the group, with nothing to show why.

## Only fields operators set

IoF does not choose what a device reports, what the connector sends or what a plugin supplies. A report or a check-in that carried a value outside the list could only be refused or dropped: refusing a report loses its flag states, and a connector drops a refused report, while dropping the value alone leaves the device with none, which is the mistake the list is there to stop. A field of those sources is refused a list at its definition and later, and the database's check holds the same.

## A list over values outside it

The list could be given and the values outside it left. Each device with such a value would stay in the groups it is in now, and its value could not be set again but to one in the list, so the next change to it would move it out of those groups, unasked. The list could instead take the values off, which moves the devices out at once. Refusing the list, and naming each value outside it, leaves the operator to change those values first, each a change that the change log records and that says what it does. A flag template's values count as a flag's do, since each flag made from it takes them.

## An empty list

An empty list takes the list off, so `PUT /v1/fields/{on}/{name}/choices` with `[]` and a definition with no `choices` mean the same: any value. A list that holds an empty value, one twice or one with a control character is refused, since no value could match it or two would read the same.

## Storage

The list is a JSON array of text on the definition, `NULL` for none, in migration `0038` for SQLite and `0025` for PostgreSQL. It is read with the definition and checked by the server, as conditions are. A table with a row for each choice would let the database refuse a value outside it by a foreign key, at the cost of a second key on every value of every field that has none, and a value set before this version would need one.

## Alternatives

**Types for values, such as numbers or dates.** A list covers the case that leaves devices out of groups, and a version comparison already reads a field marked as a version. A type would need its own rules for comparison and for each surface.

**Keep the values outside a new list.** As above: the devices leave their groups at the next change, which nobody asked for.

**Drop the values outside a new list.** The devices leave their groups at once, and the change log has one entry for many devices' values.

**Choices on any field, refusing a report's value outside them.** A report or a connector's check-in is not refused for a value, so the value would have to be dropped, and the device would then have none.

**Order the choices.** The admin gives them in the order a person picks from, such as `low`, `medium`, `high`, so they are kept in it.
