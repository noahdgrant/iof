# Import and export a project

<!-- group: Run the server -->

IoF reads and writes a project's current state as one JSON file: its flags, groups, flag templates, settings and custom field values. Use it to set up a fleet from a list you already have, to copy one project into another, or to keep a project's state under version control. The [import design](../design/import.md) says why it works as it does.

In the [web UI](../design/ui.md#import-and-export), the flag list has **Import** and **Export**. Import shows what a file would change, and applies it only as shown, once you confirm. The steps below use `iof`.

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
    {"on": "device", "name": "modem", "version": true, "must_be_known": true},
    {"on": "device", "name": "battery", "reported": true},
    {"on": "device", "name": "tier", "connector": true, "must_be_known": false, "makes_groups": true, "max_groups": 10},
    {"on": "device", "name": "channel", "plugin": true, "must_be_known": true},
    {"on": "flag", "name": "ticket"}
  ],
  "groups": [
    {"name": "bench", "devices": ["sensor-1", "sensor-2"]},
    {"name": "oslo", "match": {"site": "oslo"}},
    {"name": "new-modems", "conditions": ["modem>=2.1.0", "site not in lab,store"]},
    {"name": "any-store", "conditions": ["site=store", "site=depot"], "any": true},
    {"name": "eu-sites", "conditions": ["site^=eu-,emea-"]},
    {"name": "tier=gold", "match": {"tier": "gold"}, "made_by": "tier"}
  ],
  "standing_exclusions": [
    {"group": "eu-sites", "why": "No new behaviour until the EU review"}
  ],
  "templates": [
    {"name": "starter", "description": "Joins faster"}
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
    {"name": "fast-join", "template": "starter", "state": "kept", "settings": {"all_devices": "on"}},
    {"name": "old-radio", "state": "active", "disabled": true},
    {"name": "new-codec", "state": "active", "frozen": true}
  ],
  "devices": [
    {"id": "sensor-1", "fields": {"site": "oslo", "modem": "2.1.3"}},
    {"id": "sensor-9", "fields": {"site": "store"}}
  ]
}
```

`starter` is a [flag template](../design/templates.md), which the file makes before the flag that starts from it. A file may also name a template the project has. `tier=gold` is a group the field `tier` [makes](../design/fields.md#groups-a-field-makes) of one of its values, as an export writes it.

A project that requires every new flag to come from a template says so beside its templates, as in `{"version": 1, "templates": [{"name": "starter"}], "templates_required": true}`.

## 2. See what it would change

```sh
iof import fleet.json --dry-run
```

This changes nothing. It prints how much of the file is new, changed or already so, each change with its line in the file, warnings, and how many devices each flag turns on and off for. A new flag that starts from a template has `"template"` in its `create_flag` change, and what the template gives it as changes of its own, such as a `set_setting` on the same line as the template:

```json
{
  "summary": {
    "fields": {"created": 0, "changed": 0, "unchanged": 6},
    "groups": {"created": 0, "changed": 0, "unchanged": 6},
    "standing_exclusions": {"created": 0, "changed": 0, "unchanged": 1},
    "templates": {"created": 0, "changed": 0, "unchanged": 1},
    "flags": {"created": 0, "changed": 1, "unchanged": 3},
    "devices": {"created": 0, "changed": 0, "unchanged": 2}
  },
  "changes": [
    {"line": 32, "action": "set_setting", "flag": "dark-mode", "scope": "all", "from": "10%", "value": "25%"}
  ],
  "warnings": [],
  "digest": "70fce88c61166381676d104cb43729fd78615c5a7563ad13e63fd4bac4daf99c",
  "counts": [
    {
      "flag": "dark-mode",
      "effect": {
        "turns_on": 1,
        "turns_off": 0,
        "reverted": 0,
        "on_trial": 0,
        "not_yet_reported": 0,
        "declaring": 2,
        "versions": [{"firmware_version": "1.4.0", "devices": 2}],
        "kept_off_now": [{"by": "all_devices", "devices": 1}],
        "kept_off_after": []
      }
    }
  ]
}
```

Everything up to `counts` is printed at once. The counts follow when the server has read every device, which takes longer the larger the fleet, and are the last member of the same JSON object. They are worked out with all of the file applied, so a flag is there too when the file only changes who is in a group it is set for. `turns_on` and `turns_off` are devices that declare the flag, and change at their next check-in; `versions` is the firmware of every device that declares it. `kept_off_now` says what keeps the devices it turns on off before the change, and `kept_off_after` what keeps those it turns off off after it, as for [a move](../design/lifecycle.md#warnings-before-a-move). A flag that isn't listed stays as it is on every device.

`iof` waits 30 seconds for the counts, whatever the server's `request_timeout_seconds`, and doesn't ask again after that. The [web UI](../design/ui.md#import-and-export) waits as long as the server does.

When the devices can't be counted, `counts` is `null`, stderr says why, and the exit code is still 0: the changes are what the file would do. A script that decides by the numbers checks for `null`. Counting needs `devices.read`.

A warning refuses nothing. You get one when the file:

- closes or reopens a flag that a device has ever declared. `counts` says how many devices that turns the flag on and off for, how many have reverted it, and what firmware they run.
- closes a flag as kept, whether devices declare it or not: firmware without the flag runs the behaviour with no automatic revert, on devices that reverted it too.
- names a flag that is disabled without saying so. The flag stays disabled.
- names a flag that is frozen without saying so. The flag stays frozen, and what the file sets takes effect once it is unfrozen.

## 3. Import it

```sh
iof import fleet.json
```

All of the file is applied or none of it. If something in it is wrong, nothing changes and `iof` names the first line at fault:

```text
iof: the server refused the request (400): line 33: no group is named "olso", in the project or in the file
```

To import only what a dry run showed, and nothing if the project or the file has changed since, give the import the dry run's `digest` [over the API](#over-the-api).

The change log has one entry for the import, with every change in it. [Webhooks](webhooks.md) and plugins are told of each change to a flag on its own.

## What the file says

A file **creates** what it names and the project lacks, **changes** what exists to match, and **removes nothing**. What it leaves out stays as it is, from a whole flag to one setting of it.

| Part | Holds |
|---|---|
| `version` | The version of the format, `1` |
| `fields` | Custom field definitions: `on` is `device` or `flag`. `version` marks a device field whose values are versions, `reported` one that devices report, `connector` one the connector sets, which says `must_be_known` either way, and `must_be_known` one that a device with no value for is kept off what a group of the field turns off for some. `makes_groups` marks a field the connector sets as one that makes a group of each of its values, with `max_groups` the most it may make, or no limit when left out. `choices` lists the values a field operators set may take, and a value in the file outside them is refused at its line, as is a list over values the file leaves outside it. A field that exists must be defined the same way, but for `makes_groups` and `choices`, which the file can add or change and never takes off |
| `groups` | Each group's `name` and how it is made up: `devices`, every device in it; `match`, the value each field equals; or `conditions`, written as `iof group match` takes them or as the API gives them, which a device meets all of, or with `"any": true` one of. What the file gives **replaces** what the group had. `made_by` names the field that made a group of one of its values: a new one is named `field=value` and matches that value, a group that exists keeps whoever made it, and the condition of one a field made can't change |
| `standing_exclusions` | Each group, by `group`, that is a [standing exclusion](../design/server.md#standing-exclusions): every flag is off on its devices. `why` is its note. The group is the project's or the file's. The file adds them and changes a note; one it leaves out stays. While one holds a device that declares a flag, the file can't close that flag as `kept` |
| `templates` | [Flag templates](../design/templates.md), each with its `name` and what it gives a new flag: `description`, `limits`, `owners`, `fields`, `settings` and `attachments`, as `iof template create` and `iof template attach` take them. A template is made, or **replaced** whole. Its owners must be the project's, and each attachment's plugin must be installed |
| `templates_required` | Only `true`: every new flag must come from a template from now on. The file's own flags are made first, so a flag it creates with none is not refused for it. An import never stops requiring one |
| `flags` | Each flag's `name`, and what to set of its `description`, `template`, `state`, `disabled`, `frozen`, `limits`, `settings`, `fields` and `attachments` |
| `devices` | Field values by device `id` |

For a flag:

| Part | Holds |
|---|---|
| `template` | The flag template a new flag starts from. The flag has the template's description, limits, owners, field values and settings, and the file's own values then apply over them in the same import: a description, limits and a field value or a setting the file gives take the place of the template's, and what the file leaves out stays the template's. A project that [requires a template](#what-it-needs) refuses a file that creates a flag with none, whole. A flag that exists keeps the template it was made from: the file may name that one, and is refused for another. The export names each flag's template |
| `state` | `active`, or how it is closed: `kept`, on for every device, or `dropped`, off for every device. A new flag is `active` when it is left out. `active` reopens a closed flag, and one closed as `kept` is reopened before it is closed as `dropped`, or the other way round |
| `disabled` | Only `true`, which disables the flag. An import never enables a flag |
| `frozen` | Only `true`, which [freezes](../design/freezing.md) the flag: the devices that have it on keep it, and no other gets it. A new flag is on nowhere until it is unfrozen. Refused for a flag that is closed or disabled. An import never unfreezes a flag, but one that closes it ends the freeze |
| `limits` | `firmware`, a list of `{"exact": "1.4.0-rc1"}` or `{"min": "1.4.0", "max": "1.9.0"}` with either end left out, and `hardware`, a list of revisions. A range end is one or more dot-separated numbers, such as `38.30` or `1.2.3.4`; a version in any other form, a pre-release included, is given exactly. They replace all the flag's limits |
| `settings` | `all_devices`, `groups` by name and `devices` by ID, each `on`, `off` or, except for a device, a percentage such as `25%`. A closed flag takes no new ones, unless the file reopens it |
| `fields` | Values of the fields defined on flags. Those left out stay |
| `attachments` | What plugins attach to the flag, each `{"plugin", "name", "value"}` as [`iof flag attach`](../design/plugins.md#attachments) sets it. The plugin must be installed, and a value must have the shape the plugin declares for it, or the file is refused at its line; the plugin is not asked, so what was exported comes back as it was. Each one given takes the place of the flag's, and those left out stay |

Devices need not have checked in: their groups, settings and field values wait for them. A device's values for a `reported` field come from the device, and those for a `connector` field from the connector, so the file can't give them, and an export leaves them out.

A name that is misspelt, given twice or not part of the format is refused, so a typo never passes for "leave it as it is".

The export holds no keys, people, roles, teams, flag owners, webhooks, decision hooks, plugins or history. Whoever imports a new flag owns it. A template's owners are the one exception, kept as their kind and ID: a file whose templates name owners imports into a project that has them, or once they are taken out.

## What it needs

You need a key or sign-in that isn't limited to groups or to its own flags, with the [permission](../design/roles.md) for each kind of change the file makes:

| Change | Needs |
|---|---|
| Define a field, or mark one as making groups | The `admin` role |
| Make or replace a flag template, or require one | `flag-templates.manage` |
| Make a group a standing exclusion, or change its note | `standing-exclusions.manage` |
| Make or change a group, or set a device's field values | `groups.manage` |
| Edit a group, or a device's field values, so that a device leaves a standing exclusion's group | `groups.manage` and `standing-exclusions.manage` |
| Create a flag, from a template or not, or change its description or field values | `flags.create` |
| Limits | `flags.limits` |
| A setting for all devices | `flags.set-all` |
| A setting for a group or a device | `flags.set` |
| Disable or freeze a flag | `flags.disable` |
| Close a flag as `dropped` | `flags.close` |
| Close a flag as `kept`, or reopen one | `flags.close` and `flags.set-all` |

A file that says what a group holds, a field value of a device or a setting for a device also needs `devices.read`, even if the project is already as it says, since the answer tells what the project holds.

The built-in `operator` role has all but the first, the templates and the standing exclusions. The dry run needs the same as the import, and its counts `devices.read` too. Exporting needs `devices.read` and no limit to groups.

A change that could turn a flag on is put to the project's [decision hooks](decision-hooks.md), and one denial refuses the whole file. What a template turns on for a new flag is put to them too, with the template's name. The dry run doesn't ask them.

A file can require a template for every new flag and never stop requiring one: a project's admins do that with `iof template unrequire`.

## A large fleet

Two settings of the [server](install.md) limit a file:

- `max_body_bytes` must be at least its size. A larger file is refused with 413.
- `request_timeout_seconds` is the time to send the file, compare it, put each change to the decision hooks and apply it. An import that takes longer is refused with 408 and changes nothing. With decision hooks this is the first limit you meet, since the server asks about a few changes at a time. Counting the devices for a dry run is a request of its own, with the same time for itself.

Check-ins, and everyone else's requests, wait while the server applies a file, so import a large one when that does no harm, or split it. Each file is an import of its own, applied whole or not at all:

1. Put the fields, groups and flags in the first file, with the flags' settings for all devices and for groups.
2. Put `devices` in as many files as you like, some devices in each. Field values are merged, so no file undoes another.
3. Split a flag's settings for devices the same way. Name the flag in each file and leave out the rest of it.

Don't split a group's `devices` list: each file replaces the whole list, so only the last part would be left. For a group too large for one file, give its devices a field and use `match`.

## Over the API

`POST /v1/import` and `POST /v1/import/preview` take the file as the request body, and `GET /v1/export` answers with one. The dry run's `digest` names what it would change. Give it to the import, as `POST /v1/import?expected=<digest>`, to do exactly that: if the project or the file has changed so that the import would do something else, or the same change would now turn a flag on or off for other devices, it is refused with 409 and changes nothing. `POST /v1/import/preview/counts` takes the file too, and answers the counts as `flags`. With `?expected=<digest>` it is refused with 409 when the import would no longer do what the dry run showed. A refusal names the line as `line` beside `error`:

```json
{"error": "line 33: no group is named \"olso\", in the project or in the file", "line": 33}
```

Over [MCP](mcp.md) the tools are `importProject`, `previewImport`, `countImport` and `exportProject`. An MCP client sends the file as an argument and not as the text you wrote, so a line in an answer is not a line of your file. Use `iof` for a file you want to correct.

## Check a file against the schema

The format's JSON Schema is `ImportFile` in the server's OpenAPI document. To give it to an editor or a validator:

```sh
iof api show | jq '{"$ref": "#/components/schemas/ImportFile", components: {schemas: .components.schemas}}' > iof-import.schema.json
```

The schema checks the shape of a file. Whether a group or field it names exists is for the dry run to say.

## Write a converter

First see whether `iof convert` reads your source. It writes this format from another flag tool's export or API, changes nothing in IoF, and reports what it couldn't carry, such as a flag that is not on or off or a rule with no equal here:

```sh
iof convert generic flags.csv > fleet.json
```

`iof convert --help` lists the sources, and each has a guide, such as [Migrate from your own file or table](migrate-from-generic.md) for flags in a CSV or JSON file of your own. The [converters design](../design/converters.md) says what every converter leaves out and why.

For a source it doesn't read, write a small program that reads its export and writes this format. A program that writes JSON is enough, in any language:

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
