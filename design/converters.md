# Converters: what another flag tool holds, as an import file

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all what a converter leaves out and how a source plugs in |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | [`iof-cli/src/convert.rs`](../server/iof-cli/src/convert.rs), [`iof-cli/src/convert/`](../server/iof-cli/src/convert), [`iof-cli/build.rs`](../server/iof-cli/build.rs) |
| Related | [Import design](import.md); [custom fields design](fields.md); [percentage design](percentage.md); [import guide](../docs/import.md); [generic migration guide](../docs/migrate-from-generic.md); [decision](../requirements/iof/decisions/2026-12-16-converters-from-other-tools.md) |

## Summary

`iof convert <source>` reads what a source holds, from its export file or its API, and writes an [import file](import.md) and a report. It changes nothing in IoF and needs no key. Each source is a folder of its own under `server/iof-cli/src/convert/sources/`, which the build finds, so a source is added without editing a list. A source only reads: it says what it found in one shape every source shares, and one piece of shared code turns that into the file, under the rules every converter keeps. What can't be carried is left out, never widened, and the report lists it; `iof convert` then exits 1 unless the operator accepts the gaps.

## Problem

A consumer moving to IoF from another flag tool writes their own converter today, and gets the same hard parts wrong as everyone else: values that are not on or off, rules with no equal, and rollouts that pick other devices ([decision](../requirements/iof/decisions/2026-12-16-converters-from-other-tools.md)).

## Requirements

### Goals

- IOF-378: `iof convert <source>` writes an import file and a report, changes nothing, and reads credentials only from the environment or a file.
- IOF-379: only flags that are on or off.
- IOF-380: never wider: a rule with no equal takes the setting that depends on it out with it.
- IOF-381: a percentage is carried, with a warning; per-device state becomes device settings.
- IOF-382: a rule on a device property becomes a field and a group; the report names the fields to supply; a mapping file renames devices.
- IOF-383: the report, on the terminal and as JSON, and exit 1 on a gap without `--accept-gaps`.
- IOF-384: one source at a time, each with its guide, none editing another's files.

### Non-goals

- **Importing.** `iof import` does that, held to IOF-276 and IOF-277, after its dry run.
- **Keeping the same devices in a rollout** ([decision](../requirements/iof/decisions/2026-12-16-converters-from-other-tools.md#alternatives)).
- **Converting on the server.** A [plugin](plugins.md) may, as the [import guide](../docs/import.md#write-a-converter) says.

## Design

### The command

```sh
iof convert <source> <its own arguments> [--out FILE] [--report FILE] [--device-map FILE] [--accept-gaps]
```

- **The file** goes to stdout, or to `--out`. It is indented, a value to a line, so that a refusal's line number is one a person can find.
- **The report** goes to stderr as text, always, and as JSON to `--report` when given. Both say the same, from one value.
- **Exit codes.** 0 when nothing was left out, warnings or not. 1 when something was left out and `--accept-gaps` was not given: the file and both reports are still written, so the operator reads them, but CI that runs it stops. 2 when it could not run, as for every other command.
- **No server and no key.** It reads neither `IOF_SERVER` nor `IOF_KEY`, and calls no IoF server.

### What a source is

A source is a folder, `server/iof-cli/src/convert/sources/<name>/`, holding `mod.rs`, its tests and its `samples/`. `build.rs` lists the folders and writes the module declarations and the list of sources into the build's output, so two units that add two sources each add a folder and nothing else ([architecture](#alternatives-considered)). The command's name is the folder's.

`mod.rs` declares `pub(super) static SOURCE: &dyn Source`, and the trait, in `convert/source.rs`, asks three things:

- `name`, the folder's name.
- `command`, a `clap::Command` with its summary, an example and its own arguments: a file, an API's URL, a project or environment in the source. The shared options are added to it.
- `read`, given what the operator passed, which reads the file or calls the API and answers `Holdings`. It is async, for the API.

A source does not write the file and does not decide what to leave out. It says what it found, in the shape of `convert/model.rs`:

- **A flag**, with its name, description and kind: on or off, or something else, said in words such as "its values are strings".
- **Its rules, in the source's order**, first match wins, each with a name the report can give, what it selects and what it serves. What it selects is a list of devices, conditions on device properties (the [field conditions](fields.md) IoF has: equals, not equal, in, not in, at least, below and a range, on a property or on `firmware.version`), all or any of them, or something IoF has no equal for, said in words.
- **What it serves**: on, off or a percentage.
- **The default**, what a device no rule selects gets.
- **Each device's own state**, for a source that keeps one.
- **Gaps and warnings of its own,** for what only it knows about, such as a feature of the source no flag uses.
- **Devices' field values,** for a source that keeps values the operator asks to carry, such as a thing's attributes. The file defines each such field on devices, unmarked unless a written group names it, and gives the values under `devices`. A name that can't be a field's, or a value that is empty or holds a control character, is left out with a warning: it serves no setting, so nothing is wider without it.

A source whose rules are not first-match, such as one where any matching strategy turns a flag on, orders them so that first-match says the same.

### Credentials

A source names each credential with a `Credential`: the environment variable, and the option that names a file instead, such as `UNLEASH_TOKEN` or `--token-file`. There is no option that takes the value. A file given wins, and with neither the command stops before it calls anything. The value is a `Secret`, which prints as `[hidden]` and is not serialised, so neither output can hold it.

### Calling an API

`convert/api.rs` is the one client every source calls its API with. It takes the base URL from the source's `--url` option, so a test points it at a stand-in, sends the source's headers, and repeats a call that failed for a reason that can pass: no connection, a 5xx or a 429, `iof_client::ATTEMPTS` times, waiting longer each time and saying each failure on stderr. Any other failure stops at once, and `find` answers none for a 404, for a thing that need not be there. `post_paged` also answers the response's headers, for an API that pages with one, such as IoT Hub's continuation token. A source that signs each call, such as with AWS Signature Version 4, gives a signer, which signs each attempt just before it is sent. The wait is set by the caller, so a test sets it to zero. Its errors name the URL and the status, never a header, and a source whose credential is in the URL, such as ConfigCat's SDK key in the CDN's path, has them hide it.

### The shared rules

`convert/rules.rs` turns `Holdings` into the file and the report. Every source goes through it.

- **On or off (IOF-379).** A flag of another kind is left out whole, and the report says what its values were.
- **A rule with an equal** becomes a group and the flag's setting for it. A list of devices becomes the group's `devices`, conditions its `conditions`, with `"any": true` when the rule takes any of them. Two rules that select the same devices share one group. A group is named `<source>-<flag>-<n>`, with each character a name can't hold turned into `-`, so it does not take the name of a group the operator made; the dry run shows a group that exists being changed.
- **A rule with no equal (IOF-380)** is left out with its setting, both named in the report. A property whose name can't be a field's name, which holds only letters, digits, `-` and `_`, makes the rule one with no equal.
- **What comes after it.** With first-match rules, a rule that served off or a percentage kept its devices from every later rule and from the default. In IoF those devices now meet the later settings, so every later setting that serves more than off, and the default when it does, is left out too, and the report says which rule it depended on. A setting that serves off narrows, and is kept. A rule left out that served on held nothing back, so what comes after it stays.
- **Groups that overlap.** IoF gives a device in two groups that disagree off (IOF-11), where first-match gave the first rule's. That is never wider, so it is not a gap.
- **A percentage (IOF-381)** becomes `N%` for all devices or for the group, and the report warns, for each such flag, that IoF picks other devices for it. 0% is written as off and 100% as on, with no warning.
- **Each device's own state (IOF-381)** becomes the flag's setting for that device, which takes precedence over every group and the default (IOF-9).
- **The default** becomes the setting for all devices.
- **Fields (IOF-382).** Each property a written group names becomes a device field, marked as a version when a rule compares it as one, and marked `must_be_known`, so a device IoF has no value for yet gets off where a group of the field sets off or a percentage, instead of the default ([fields design](fields.md#a-field-that-must-be-known)). The report names each, since devices report only their ID and versions and the consumer supplies the values, such as with [an import](../docs/import.md) of `devices` or a connector. `firmware.version` needs no field.
- **Device IDs (IOF-382).** Written as the source gives them, or through `--device-map`: a CSV file with the header `source_id,device_id`. An ID the map lacks is written as it is, with a warning, since a setting for a device that never checks in turns nothing on.

### The report

One value, `convert/report.rs`, printed two ways. As JSON:

```json
{
  "source": "generic",
  "converted": {"flags": ["dark-mode"], "groups": ["generic-dark-mode-1"], "fields": ["site"], "devices": 2},
  "left_out": [
    {"flag": "theme", "why": "not_on_or_off", "detail": "its state is \"blue\""},
    {"flag": "beta", "rule": "segment vip", "setting": {"target": "group", "value": "20%"}, "why": "no_equal", "detail": "membership of a segment"},
    {"flag": "beta", "setting": {"target": "all_devices", "value": "on"}, "why": "after_left_out_rule", "detail": "rule \"segment vip\""}
  ],
  "warnings": [{"flag": "dark-mode", "why": "percentage", "detail": "IoF picks other devices for 25% than the source did"}],
  "fields_to_supply": ["site"]
}
```

`why` is a word a script can test: `not_on_or_off`, `no_equal` and `after_left_out_rule`, `source` for a gap the source found; and for a warning `percentage`, `unmapped_device` or `source`. The terminal form lists the same in sentences, and ends by saying how many were left out and that `--accept-gaps` accepts them.

### Testing a source

`convert/testing.rs` is the helper every source's tests use. `check_samples(SOURCE, &samples("<name>"))` takes each folder under the source's `samples/` as a case:

- `args`, the arguments after `iof convert <name>`, one to a line, a relative path read from the case's folder; `env`, `NAME=value` lines for credentials; and the source's input.
- `file.json`, `report.json` and `report.txt`, the golden files: what the file and the two reports must be.

It converts the case with no environment but the case's, compares the three, and imports the file with a dry run on a server of its own, a test database on a local port, which must accept it. A source with an API starts its stand-in and calls `check_sample` with its `--url`. `IOF_BLESS=1` writes the golden files instead, for an author to read and commit. No test reaches the internet: an API's tests use a stand-in on a local port.

The shared rules have samples of their own, `convert/samples/`, converted through a test source that reads `Holdings` from JSON, so each rule is tested with the same helper and a dry run: a flag with a string value, a rule with no equal under a percentage, a rule with no equal that served off before a default that served on, a percentage, per-device state, rules on a property and a version, and a mapping file.

### The guide

Each source has a guide, `docs/migrate-from-<name>.md`, and a test fails for a source without one, or one without these sections:

1. **Convert**: how to run it, with the credentials it reads.
2. **What it can't carry**: what the source has that IoF leaves out, and what the operator does about it.
3. **Replace its calls in firmware**: the source's calls beside the agent's.
4. **Import**: `iof import --dry-run`, the report's fields to supply, and then the import.

### The generic source

For flags kept in a file or table of the consumer's own, `iof convert generic <file>` reads CSV or JSON of flag, state, percentage and devices, as its [guide](../docs/migrate-from-generic.md) describes. `--format` names the format, which is otherwise the file's extension.

## Alternatives considered

- **A list of sources in the code.** Five units adding sources at once would each edit it, and conflict. A registry built at link time, such as the `inventory` crate, still needs each module declared in a shared file; the build script needs neither.
- **One crate for each source.** Each would edit the workspace's members.
- **A source that writes the file itself.** Each would keep the rules its own way, which is what IOF-300 left to consumers and the decision undid.
- **Drop only the rule with no equal.** It widens the flag ([decision](../requirements/iof/decisions/2026-12-16-converters-from-other-tools.md#never-wider)).
- **Leave fields unmarked.** A device with no value yet would meet none of a group's conditions and get the default, which can be on where the source had it off.
- **Fail without writing the file when something is left out.** The operator then has nothing to read the gaps against. The exit code stops CI all the same.
- **The report on stdout.** stdout is the file, so `iof convert ... > fleet.json` works.

## Failure modes and risks

| Failure | Effect | Handling |
|---|---|---|
| A source's rule is read wrongly | A flag is wider in IoF than in the source | The source's golden samples; the dry run's counts before the import |
| A source's API is down or slow | No file | A call that can pass is repeated; the command exits 2 and says why |
| A credential is passed on the command line | It shows in a process list | There is no option that takes one |
| A group's generated name is the operator's | The import changes that group | The name starts with the source's; the dry run shows the change |
| Values for a field are never supplied | Devices get off where a group of the field sets off or a percentage | The report names the field; a device's page names what it lacks |

## Security

A converter reads an export the operator trusts, or an API with a credential that reads. The credential stays in memory, out of both outputs, out of every error and out of the process list. The file it writes is held to every permission and hook when imported.

## Validation

- `convert/samples/`: each shared rule, golden and dry-run.
- `convert/sources/generic/samples/`: the generic format, CSV and JSON.
- `convert/api.rs`: a call repeated after a 503, and one that stops at a 404, against a stand-in; a signer that signs each attempt, `find` answering none for a 404, and an error that hides a credential in the path.
- `tests/convert.rs`: the built `iof`, with and without `--accept-gaps`, with `--out` and `--report`.
- `convert/source.rs`: a credential from its file before its variable, and none named; a `Secret` that never prints. The helper fails a case whose outputs hold a value of its `env`.
- The guide test: every source has its guide with the sections above.

## Open questions

None.
