# Import and export a project

IoF reads and writes a project's current state as one JSON file: its flags, groups, settings and custom field values. Use it to set up a fleet from a list you already have, to copy one project into another, or to keep a project's state under version control. The [import design](../design/import.md) says why it works as it does.

## 1. Write the file, or export one

To start from what a project holds:

```sh
iof export > fleet.json
```

To start from nothing, write what you need of this. `version` is the only part that must be there:

```json
{
  "version": 1,
  "fields": [
    {"on": "device", "name": "site"},
    {"on": "device", "name": "modem", "version": true},
    {"on": "device", "name": "battery", "reported": true},
    {"on": "flag", "name": "ticket"}
  ],
  "groups": [
    {"name": "bench", "devices": ["sensor-1", "sensor-2"]},
    {"name": "oslo", "match": {"site": "oslo"}},
    {"name": "new-modems", "conditions": ["modem>=2.1.0", "site not in lab,store"]},
    {"name": "any-store", "conditions": ["site=store", "site=depot"], "any": true}
  ],
  "flags": [
    {
      "name": "dark-mode",
      "description": "A darker screen",
      "state": "active",
      "limits": {"firmware": [{"min": "1.4.0"}], "hardware": ["B"]},
      "settings": {
        "all_devices": "25%",
        "groups": {"bench": "on", "oslo": "50%"},
        "devices": {"sensor-9": "off"}
      },
      "fields": {"ticket": "FW-12"}
    },
    {"name": "fast-join", "state": "made_default", "settings": {"all_devices": "on"}},
    {"name": "old-radio", "state": "deprecated", "killed": true}
  ],
  "devices": [
    {"id": "sensor-1", "fields": {"site": "oslo", "modem": "2.1.3"}},
    {"id": "sensor-9", "fields": {"site": "store"}}
  ]
}
```

## 2. See what it would change

```sh
iof import fleet.json --dry-run
```

This changes nothing. It prints how much of the file is new, changed or already so, each change with its line in the file, and warnings:

```json
{
  "summary": {
    "fields": {"created": 0, "changed": 0, "unchanged": 4},
    "groups": {"created": 0, "changed": 0, "unchanged": 4},
    "flags": {"created": 0, "changed": 1, "unchanged": 2},
    "devices": {"created": 0, "changed": 0, "unchanged": 2}
  },
  "changes": [
    {"line": 22, "action": "set_setting", "flag": "dark-mode", "scope": "all", "from": "10%", "value": "25%"}
  ],
  "warnings": []
}
```

A warning refuses nothing. You get one when the file:

- retires a flag that devices still declare, which turns it off on them. It says how many devices, by firmware version.
- names a flag that is killed without saying so. The flag stays killed.

## 3. Import it

```sh
iof import fleet.json
```

All of the file is applied or none of it. If something in it is wrong, nothing changes and `iof` names the first line at fault:

```text
iof: the server refused the request (400): line 23: no group is named "olso", in the project or in the file
```

The change log has one entry for the import, with every change in it. [Webhooks](webhooks.md) and plugins are told of each change to a flag on its own.

## What the file says

A file **creates** what it names and the project lacks, **changes** what exists to match, and **removes nothing**. What it leaves out stays as it is, from a whole flag to one setting of it.

| Part | Holds |
|---|---|
| `version` | The version of the format, `1` |
| `fields` | Custom field definitions: `on` is `device` or `flag`. `version` marks a device field whose values are versions, and `reported` one that devices report. A field that exists must be defined the same way |
| `groups` | Each group's `name` and how it is made up: `devices`, every device in it; `match`, the value each field equals; or `conditions`, written as `iof group match` takes them or as the API gives them, which a device meets all of, or with `"any": true` one of. What the file gives **replaces** what the group had |
| `flags` | Each flag's `name`, and what to set of its `description`, `state`, `killed`, `limits`, `settings` and `fields` |
| `devices` | Field values by device `id` |

For a flag:

| Part | Holds |
|---|---|
| `state` | `active`, `made_default`, `deprecated` or `retired`. A new flag is `active` when it is left out. A retired flag can't leave that state |
| `killed` | Only `true`, which kills the flag. An import never lifts a kill |
| `limits` | `firmware`, a list of `{"exact": "1.4.0-rc1"}` or `{"min": "1.4.0", "max": "1.9.0"}` with either end left out, and `hardware`, a list of revisions. They replace all the flag's limits |
| `settings` | `all_devices`, `groups` by name and `devices` by ID, each `on`, `off` or, except for a device, a percentage such as `25%` |
| `fields` | Values of the fields defined on flags. Those left out stay |

Devices need not have checked in: their groups, settings and field values wait for them. A device's values for a `reported` field come from the device, so the file can't give them.

A name that is misspelt, given twice or not part of the format is refused, so a typo never passes for "leave it as it is".

The export holds no keys, people, roles, teams, flag owners, webhooks, decision hooks, plugins or history. Whoever imports a new flag owns it.

## What it needs

You need a key or sign-in that isn't limited to groups or to its own flags, with the [permission](../design/roles.md) for each kind of change the file makes:

| Change | Needs |
|---|---|
| Define a field | The `admin` role |
| Make or change a group, or set a device's field values | `groups.manage` |
| Create a flag, or change its description or field values | `flags.create` |
| Limits | `flags.limits` |
| A setting for all devices | `flags.set-all` |
| A setting for a group or a device | `flags.set` |
| Kill a flag | `flags.kill` |
| Change a flag's state | `flags.delete` |

The built-in `operator` role has all but the first. The dry run needs the same as the import. Exporting needs `devices.read` and no limit to groups.

A change that could turn a flag on is put to the project's [decision hooks](decision-hooks.md), and one denial refuses the whole file. The dry run doesn't ask them.

The file travels in one request, so the server's [`max_body_bytes`](install.md) must be at least its size. A larger file is refused with 413. You can also split it: each part is an import of its own.

## Over the API

`POST /v1/import` and `POST /v1/import/preview` take the file as the request body, and `GET /v1/export` answers with one. A refusal names the line as `line` beside `error`:

```json
{"error": "line 23: no group is named \"olso\", in the project or in the file", "line": 23}
```

Over [MCP](mcp.md) the tools are `importProject`, `previewImport` and `exportProject`. An MCP client sends the file as an argument and not as the text you wrote, so a line in an answer is not a line of your file. Use `iof` for a file you want to correct.

## Check a file against the schema

The format's JSON Schema is `ImportFile` in the server's OpenAPI document. To give it to an editor or a validator:

```sh
iof api show | jq '{"$ref": "#/components/schemas/ImportFile", components: {schemas: .components.schemas}}' > iof-import.schema.json
```

The schema checks the shape of a file. Whether a group or field it names exists is for the dry run to say.

## Write a converter

IoF doesn't read the files of other flag tools. Moving from one takes a small program that reads its export and writes this format. A program that writes JSON is enough, in any language:

```python
"""Turns a CSV of flag,percentage into an IoF import file."""
import csv, json, sys

flags = [
    {"name": row["flag"], "settings": {"all_devices": f"{int(row['percentage'])}%"}}
    for row in csv.DictReader(sys.stdin)
]
json.dump({"version": 1, "flags": flags}, sys.stdout, indent=2)
```

```sh
python3 convert.py < flags.csv > fleet.json
iof import fleet.json --dry-run
```

When you write one:

- **Keep the line breaks.** A refusal names a line, so print the file indented and not on one line.
- **An IoF flag is on or off.** Leave out flags that carry text or numbers, and say which you left out.
- **Map rules to groups.** A list of devices becomes `devices`, and a rule on a property becomes a field with `match` or `conditions`. Say so when a rule has no equal here, since leaving it out can turn a flag on for more devices.
- **Leave out what you don't know.** The import keeps what the file doesn't name.

To convert on the server, such as on a schedule, write a [plugin](plugins.md): with its tool's host and a role granted, it fetches from the tool and calls `POST /v1/import` itself. It is held to the same permissions and decision hooks as anyone.
