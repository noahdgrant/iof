# Custom fields: device fields under Fleet, and a flag's fields as its details

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-18 |
| Author | Noah Grant |
| Design | [fields design](../../fields.md#in-iof-client-iof-and-the-web-ui); [web UI design](../../ui.md#pages) |
| Requirements | IOF-225, IOF-230, IOF-59 |

## Decision

The web UI's Fields page is split by what a field is on. Device fields are defined on `/device-fields`, under Fleet beside Groups, with the same visibility the page had. Flag fields are defined in a section of Project settings, and a flag's values are its **Details**, a section of its page and of a flag template's form. The model and the API stay as they are.

- The Details section lists every flag field the project has, with "No value" for one the flag has not set, and links to Project settings when the project has none.
- A definition is deleted with Delete. Remove is for an entry of a list, such as a choice.
- A dialog that edits something saves with Save.
- A field the device reports has Delete alone: IoF sets nothing about its values. A field the connector or a plugin sets has Edit, for the groups it makes. A field operators set has Edit, for its choices.
- The device fields table puts a field's version and must-be-known marks in one Marks column, so its choices have the room to sit on one line.

## Context

The Fields page held two unrelated things on one table: device fields, which groups are built from and which matter to what a device runs, and flag fields, which label a flag and change nothing on a device. Seen together, with an "On" column to tell them apart, they read as one concept. A person setting a flag's ticket looked for its fields on the flag, and a person building groups looked for device fields in the Fleet.

## Where flag fields are defined

They could have had a page of their own under Release. A project has few of them, and they are set up once and then used on each flag, as the template requirement is, so Project settings holds them and the Details section and the template form link there.

## What the mockup has that this leaves out

The approved mockup shows, for each flag field, how many flags and templates have a value of it, and in a dialog that edits choices, how many devices or flags have each value now. The API does not count them, and this change keeps the API as it is. They can come with an API that counts them.

## Alternatives

- **Keep one page, with a filter by what a field is on.** It keeps the two concepts on one table, the problem itself.
- **Define flag fields from the flag's page.** A definition is the project's, not a flag's: deleting it there would take the value off every flag.
