# Custom fields: any part of a definition can be edited

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-21 |
| Author | Noah Grant |
| Design | [fields design](../../fields.md#edit-a-field) |
| Requirements | IOF-407, IOF-237, IOF-343, IOF-363, IOF-401, IOF-402 |

## Decision

A project's admin can edit every part of a field's definition: its name, whether it holds a version, who sets its values, whether it must be known, whether it makes groups and how many, and its choices. One route takes any of them together, `PATCH /v1/fields/{on}/{name}`, and makes them all or none. It replaces `PUT /v1/fields/{on}/{name}/choices` and `PUT /v1/fields/{on}/{name}/makes-groups`. `POST /v1/fields/{on}/{name}/preview` says what the same edit would change. IOF-407 is new.

This reverses the fields design's "when it is defined, and not later" for the version mark, the source and `must_be_known`, and its rejected alternative "Mark a field as a version at any time".

## Context

A field made with one part wrong had to be deleted and created again. Deleting it took its value off every device, and was refused while a group used it, so the groups had to be taken apart first, which moves devices between flags.

## One route

Some parts depend on each other: a field that comes to be set by the connector must say whether it must be known, and one that stops being set by it can make no groups. With a route for each part, some edits would pass through a state that is refused, or that devices check in under. One transaction has neither.

## A rename

The definition's name is in its values, groups' conditions, flag templates and the mark on the groups it made, and all of them take the new name in the transaction. A taken name is refused.

**The groups it made keep their names.** `tier=gold` stays so named after `tier` becomes `plan`, and is defined by `plan=gold`. Settings, templates and what plugins store name a group by its name, and IoF has no way to rename a group; a schedule that names one would otherwise stop at a group that is gone. A check-in finds a made group by its condition as well as its name, so no second group is made for the value.

**Nothing outside IoF is renamed.** Firmware, a connector or a plugin that gives the old name is ignored as for any unknown name, so the device loses the value at its next report or check-in. Keeping the old name as an alias would hide that, and would keep the name from being used again. The web UI says who must send the new name.

## An edit made from a stale read

An edit may carry `was`, the parts of the field as the caller read them, and is refused with 409 if any has changed since; a `was` holding what no field could, such as two sources or a repeated choice, is refused with 400, since reading again would not mend it. The web UI sends every part it read, so its dialog writes over no one else's change: with no `was`, an edit made from a dialog opened before someone else's would put back what they changed. A version number on each definition was the other way; `was` needs no new column, and a caller that reads only some parts can guard just those. `was` can't tell a field from a new one of the same name and the same parts, made after the first was renamed while the caller's read was open; the edit is then made to the new field, which is as the caller read it, and every check still applies. Telling them apart would put when each field was made in every list of fields, for a case that does no harm.

## The version mark

Taking it off is refused while a group compares versions of the field, naming the groups: their conditions would hold no device. Putting it on is never refused, since a value that is no version meets no comparison.

## A new source

Every value stays until the new source gives its own, so no device changes group because of the edit. A device shows who gave each value it still has, as `given_by`, where that is not the field's source now. Clearing the values instead would let devices out of groups at once.

Choices and the mark for making groups fit only some sources. An edit to a source that can't have one is refused until it also gives `"choices": []` or `"makes_groups": false`, so nothing goes without the caller saying so.

## A field that must be known, or no longer

Marking a field can only turn flags off. Taking the mark off can turn flags on for the devices with no value, which IoF kept off in case they were in a group. It is group membership in neither case: the group holds the same devices. So the project's decision hooks are asked, once for each flag that it turns on for some device, all in one round, with the question `field.may_be_unknown`. One denial refuses the edit. The definition and the counts are read again after the hooks answer, and an edit that no longer does what they were asked is refused with 409.

It needs no permission beyond the project admin's. It moves no device out of a [standing exclusion](../../server.md#standing-exclusions), whose groups hold the devices they held.

Before it is saved, the preview says how many devices and which flags change. It is not a second confirmation the API requires: a script reads the preview when it wants to.

## Alternatives considered

- **Keep deleting and creating again.** No code. It loses the values, and can't be done while a group uses the field.
- **A route for each part.** Smaller requests, and edits that need two of them pass through a state nobody asked for.
- **Rename the groups a field made.** Their names would match the field, and every plugin that stored one would point at nothing.
- **Drop the choices or the mark with the source.** One field fewer to send, and a list someone wrote goes without a word.
- **Ask no hook when a field may be unknown.** It would be the one change to a flag's reach that an operator makes and a hook never sees, though the same mark counts when a setting is removed.
