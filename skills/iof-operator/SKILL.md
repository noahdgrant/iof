---
name: iof-operator
description: Turn IoF flags on and off with the `iof` command, as an IoF operator. Use when asked to create, set, limit, disable, enable, freeze, unfreeze, retry, close, reopen or delete a flag, find stale flags, manage groups, devices, custom fields or keys, find out why a device refused a flag set or reverted a flag, read the change log, or connect an AI agent to IoF over MCP.
---

# Operate IoF with `iof`

The words used here (flag set, report, operator, device server, check-in, on trial, reverted, retry) mean what the [Terms of the requirements][requirements/iof.md#terms] say.

## Before you start

`iof` needs the server's URL in `IOF_SERVER` and an operator key in `IOF_KEY`. The [install guide][docs/install.md#7-check-it-with-iof] sets both. Never print, log or commit the key. If either is missing, ask the person for them; do not make a key yourself.

`iof --help` lists every command, and `--help` after any command, such as `iof flag set --help`, gives its flags and an example. Trust the help over this page when they differ. Every command prints JSON on stdout. Exit 1 means the server refused the request, and the JSON says why, including the level, permission or ownership it needed; exit 2 means `iof` could not run.

A key has a level: a viewer reads, a member creates flags and changes only the flags it or its teams own, and a project admin does everything in the project (the [access levels design][design/roles.md]). When a command is refused for a permission, a level or ownership, tell the person; do not look for another key.

A project may have [decision hooks][docs/decision-hooks.md], which can refuse a change that would turn a flag on. When one does, tell the person its reason; do not get the same effect another way, and do not change or remove the hook. A hook can be a [plugin][docs/plugins.md]: do not turn it off or change its grant to get past it.

## Over MCP instead

If your tools already include IoF's [MCP server][docs/mcp.md], use them: each is one route of the operator API, named by its `operationId`, such as `listFlags` or `disableFlag`, with an argument for the project where `iof` has `--project`. Everything on this page about what to ask first holds for them too; the tools have no `--yes`, so ask the person before `deleteFlag`, `setFlagState`, `deleteDevice`, `enableFlag`, `unfreezeFlag`, `importProject` or `revokeKey`. To set the server up, `iof mcp` serves it on stdio:

```sh
iof mcp
```

## Projects

An install can serve several independent products, each a [project][design/projects.md]. Every command here works in one: that of the key, or the one `--project` or `IOF_PROJECT` names. "All devices" and disabling a flag reach only the devices of that project.

```sh
iof project list
iof flag list --project sensor
```

When the person's request could mean more than one project, ask which. A flag name can exist in several.

## Flags

```sh
iof flag create dark-mode --description "A darker screen"
iof flag create radio-v2 --firmware-range 2.1.0.. --hardware B
iof flag create radio-v3 --field ticket=UI-12
iof flag set dark-mode on --group beta
iof flag set dark-mode on --device sensor-17
iof flag set dark-mode unset --device sensor-17
iof flag set dark-mode 10% --group beta
iof flag limit dark-mode --firmware-range 2.1.0.. --hardware B
iof flag limit --narrow --matching 'radio-*' --state active --firmware-range 2.1.0.. --dry-run
iof flag set --all --state active --group vip-devices off --skip-set --dry-run
```

A firmware range's ends are versions of one or more dot-separated numbers, such as `38.30` or `1.2.3.4`, compared number by number with a missing number counting as 0, so `2.3` is `2.3.0`. Give a version in any other form, a pre-release such as `2.1.0-rc.1` included, with `--firmware`, which matches it exactly. A device whose agent predates such ranges gets a range end of more than three numbers as no flag at all, so the flag stays off there until its firmware updates the agent; tell the person so when they give one.

`iof flag limit --narrow` narrows the limits of every flag chosen, by name and by `--all`, `--matching`, `--state`, `--template`, `--owner` or `--field`, which must all hold, in one change: each flag keeps its limits and runs only where these allow too. It never widens. Nothing is narrowed when any chosen flag would be left nowhere to run, and the error names each. Run it with `--dry-run` first and tell the person how many devices each flag turns off for.

`iof flag set` with several flags' names, or with none and `--all`, `--matching`, `--state`, `--template`, `--owner` or `--field`, chosen as `--narrow` chooses them, gives every flag chosen the same setting in one change. A closed flag takes no setting, so add `--state active`. `--skip-set` leaves each flag that has its own setting for the group, device or all devices as it is. A change that can turn devices on goes to the decision hooks flag by flag, and one denial refuses it all. Run it with `--dry-run` first and tell the person how many devices each flag turns on and off for, and which flags it skips.

With neither `--group` nor `--device`, `iof flag set` sets the flag for all devices. How settings, groups, limits and a disabled flag combine on one device is in [Resolving a device's flags][design/server.md#resolving-a-devices-flags]. Suggest a small group before all devices.

A percentage such as `10%` turns the flag on for about that share of all devices, or of a group ([percentage rollout][design/percentage.md]). For all devices the rest get it off. A group's percentage leaves the members it does not take in to their other groups: another group's on turns it on for them, and another group's off turns it off. A member taken in by none of its groups, and that no group turns on, gets it off, whatever all devices say. So `0%` on a group is not the same as `off`: `off` wins over another group's on, and `0%` does not. So rings work: with a group of employees `on` and a beta group at `50%`, every employee's device in the beta group has the flag. The share is approximate: each device's place comes from a hash of its ID, so 10% of 80 devices may be 7. Tell the person the number it picks of the devices there are now, and only the approximate share of those that check in later. For all devices it picks among the remaining devices, those no group or device setting decides for. Raising it keeps every device already in; lowering it turns the flag off on those that drop out. `iof flag show` shows how many it picks, under `rollouts`. Replacing `on` with a percentage turns the flag off on most devices, so say so first.

Before a change to a flag, run it with `--dry-run`: `effect` has how many devices it turns the flag on (`turns_on`) and off (`turns_off`) for at their next check-in, and for a percentage `picked` has how many devices it picks (`in`) of those it decides for (`devices`). Tell the person both counts, not the size of the target.

To see whether a change took effect, `iof flag status dark-mode` counts the devices the flag is on for, those that report it on trial, confirmed and reverted, those it is on for that have not reported it yet, and, under `turning_off`, those it is off for that still run it. `iof flag list --counts` does so for every flag listed. `iof flag show dark-mode` shows that one flag as `iof flag list` does.

## Disable and enable

```sh
iof flag disable dark-mode
iof flag enable dark-mode --yes
```

Disabling a flag turns it off on every device, whatever its settings say. Disable first when a flag misbehaves and the person asks to stop it. By default enabling it clears its settings, so it stays off until someone chooses who gets it. If the server is configured to restore settings on enable, they stay and the devices they turn on get the flag again. Ask before enabling a flag, and say both, unless you know which the server does. A flag closed as kept keeps its settings either way and is on again for every device that declares it, so enabling one takes the permission to set a flag for all devices too.

## Freeze and unfreeze

```sh
iof flag freeze dark-mode
iof flag unfreeze dark-mode --yes
iof flag list --frozen
iof device list --keeps dark-mode
```

Freezing a flag keeps it on for the devices that have it and gives it to no other, whatever its settings say, later members of a group or a percentage included ([freezing design][design/freezing.md]). Use it when a rollout may have a problem and the person wants no new device to get the flag; disable the flag when they want it off everywhere. A device has the flag when the last flag set the server made for it has it on, reported or not. `--dry-run` says how many devices keep it.

A setting changed while a flag is frozen does nothing until it is unfrozen, so say so when asked for one. Disabling a frozen flag turns it off everywhere, enabling it again ends the freeze along with the settings it clears, and closing it ends the freeze. Unfreezing returns the flag to its settings, which can turn it on or off on many devices: run it without `--yes` first, which says how many, and tell the person. A frozen flag's schedule is paused, and unfreezing does not resume it.

## Lifecycle

```sh
iof flag close dark-mode --kept --yes
iof flag reopen dark-mode --yes
iof flag close dark-mode --dropped --yes
iof flag stale --kept-days 30 --on-at-least 100 --not-declared-from 0.3.0
iof flag check flags
iof flag sync flags --dry-run
iof flag delete dark-mode --yes
```

A flag is active until someone closes it ([lifecycle design][design/lifecycle.md]). Closed as kept, the behaviour stays in the firmware and the flag is on for every device that declares it, older firmware included. Closed as dropped, the behaviour comes out and the flag is off on every device. Ask the person which. A closed flag's settings can't be changed; reopening returns the flag to them, which can turn it on or off on many devices.

`iof flag close`, `iof flag reopen` and `iof flag delete` say how many devices they turn on and off, and what firmware declares the flag, and do nothing without `--yes`. Run them without it first, and tell the person what they say. For a flag closed as kept, tell them too that firmware without the flag runs the behaviour with no automatic revert.

To finish with a flag, close it. Deleting is only for one made by mistake: it removes the flag's record, and once a device has declared the flag its name is never used again. It is refused while devices still declare the flag; add `--force`, which turns it off on them, only when the person says so.

IoF sets no default for what is stale, so ask the person what counts before running `iof flag stale`. `iof flag check <folder>` fails when a firmware's flag files declare a flag the server does not have, and warns of each closed one, or fails on those too with `--strict`; it is for the firmware repository's CI.

`iof flag sync <folder>` creates, off and in one change, each flag the folder declares that the project lacks, with its flag file's first `#` line as its description, and changes no other flag; run it with `--dry-run` first. It lists the active flags the folder no longer declares: ask the person whether to close each as kept or dropped, and close none on your own. To run it from a firmware's CI, follow [the CI guide][docs/ci.md], which gives the CI's key the level member.

## Standing exclusions

```sh
iof standing-exclusion list
iof standing-exclusion add regulated --why "never on devices of a regulated kind"
iof standing-exclusion remove regulated
```

A standing exclusion keeps a group's devices off every flag of the project, flags made later included, whatever a setting, a freeze or a closing as kept says. Only removing it turns them on there. While one holds a device that declares a flag, that flag can't be closed as kept: close it as dropped, or ask a project admin to remove the exclusion. A group that is one can't be removed. Only a project admin adds and removes them. `add` and `remove` say flag by flag how many devices they turn off or on, and do nothing without `--yes`: run them without it first and tell the person. Removing one is put to the decision hooks.

## Groups and devices

```sh
iof group create beta
iof group add beta sensor-17 sensor-18
iof group devices beta
iof device list
iof device show sensor-17
iof device report sensor-17
```

`iof group add` and `iof group remove` change only the devices they name, and say how many joined or left; `iof group devices` lists a group's devices, with a null device for one that has not checked in. `iof group set` replaces them all; read them first so you keep the ones that stay. A device appears at its first check-in. `iof device report` asks it for a full report at its next one.

## Custom fields

A device or a flag can carry [custom fields][design/fields/decisions/2026-12-10-fields-devices-report.md], and a group can hold the devices whose fields meet its conditions instead of a list.

```sh
iof field list
iof field create device site
iof field create flag ticket
iof field create device channel --reported
iof field create device tier --must-be-known
iof field create device region --connector --may-be-unknown
iof field create device plan --plugin --must-be-known
iof device fields sensor-17 site=oslo
iof flag fields dark-mode ticket=UI-12
iof group create oslo
iof group match oslo site=oslo
iof field create device modem --as-version
iof group create upgraded
iof group match upgraded --any 'firmware.version>=2.3.0' 'modem range 1.0.0..2.0.0'
```

A condition is `name=value`, `name!=value`, `name in a,b`, `name not in a,b`, `name^=a,b`, `name>=version`, `name<version` or `name range MIN..MAX`; quote one with a space, `<` or `>`. `name^=a,b` holds when the value starts with one of them, compared as text, case included, with no wildcard: `database^=ups_` takes in ups_eu and not upsx. A group holds the devices that meet all of its conditions, or any with `--any`, and a device with no value for a field meets none on it, `!=` and `not in` included. Versions are compared only on `firmware.version` and on a field made with `--as-version`. A version is one or more numbers joined by `.`, such as `38.30`, `1.2.3` or `1.2.3.4`, compared number by number as numbers, so `1.10` is after `1.9`, and a missing number counts as 0, so `2.3` is `2.3.0`. It may end in a pre-release and build metadata as SemVer writes them, such as `1.2.3-rc.1+b7`: a pre-release comes before its release, in SemVer's order, and build metadata is left out. A value in any other form, such as nightly or v2, meets no comparison.

A field made with `--must-be-known` is one no device may lack: a device with no value for it gets off any flag that a group using the field sets off, or to a percentage under 100%, unless its own setting or a closed or frozen flag decides first. `iof device show` names such fields under `missing_fields`, and the flag's `level` reads `missing_field`. Give every device a value, an ordinary one too, before you rely on such a flag being on. Leave unmarked a field where no value means "none of these". `iof field edit device <name> --must-be-known` or `--may-be-unknown` changes the mark; see below.

A field made with `--reported` is set by the devices themselves, through their connector, and `iof device fields` refuses it. `iof device show` gives each value's source and time under `field_sources`. A device reports a value for a field defined after its last report only when its firmware changes the value or IoF asks for a full report (`iof device report <id>`).

A field made with `--connector` is set by the connector with each check-in, from what the device server knows, and `iof device fields` and an import refuse it. It takes `--must-be-known` or `--may-be-unknown`, as no answer is right for every field. Its values show the source `connector`.

A field made with `--plugin` is set by the project's field source, a plugin a system admin grants `field_source` (`iof plugin grant <name> --field-source-timeout 800 --field-source-max-concurrent 8`), which IoF asks at each check-in; `iof device fields` and an import refuse it, and it takes `--must-be-known` or `--may-be-unknown`. Its values show the source `plugin`. When the plugin is off, has failed or gives no answer in time, devices keep the values they have.

Such a field made with `--makes-groups`, or edited later with `iof field edit device <name> --makes-groups`, makes the group `name=value` at the check-in that brings a value no group is named for, defined by the field equal to it. `--max-groups N` limits how many it makes. A made group shows `made_by` and takes settings like any other; its condition can't change, and it keeps its settings when no device has its value. `iof field edit device <name> --makes-no-groups` leaves its groups as ordinary ones. `iof group delete <group> --yes` deletes a group nothing names; a made one comes back at the next check-in with its value.

`iof field edit device <name>`, or `iof field edit flag <name>`, changes any part of a field and leaves the rest: `--name`, `--as-version` or `--as-text`, `--operators`, `--reported`, `--connector` or `--plugin`, `--must-be-known` or `--may-be-unknown`, `--makes-groups` or `--makes-no-groups`, `--max-groups N` or `--no-max-groups`, and `--choice <value>` for each allowed value or `--any-value`. A rename carries values and groups, but firmware, a connector or a plugin that sends the value must send the new name, or devices lose it: say so first. A new source keeps each device's value until it gives one, and `field_sources` shows who gave it as `given_by`. `--dry-run` shows how many devices and which flags a change to whether the field must be known turns on or off. Tell the person before you add `--yes`: `--may-be-unknown` can turn flags on, and the decision hooks are asked.

`iof device fields`, `iof flag fields` and `iof group match` replace every value; read what is there first (`fields` on a device or flag; `match`, or `conditions` and `any`, on a group) and give the ones that stay. With none they remove all, and need `--yes`. Changing a device's values, or a match, moves devices in and out of groups, which can turn a flag on or off, so say which before you do it. Only a project's admin runs `iof field create`, `iof field edit` and `iof field delete`.

A plugin may declare attachments: a typed value each flag or flag template can hold, such as the rollout schedules plugin's Rollout, which names a flag's schedule template. `iof flag attachments` lists what the plugins granted the project declare, with their options; `iof flag attach <flag> <plugin> <attachment> --<option> <value>` sets one, `iof template attach <template> <plugin> <attachment>` gives one to a template, so every flag made from it gets a copy, and `iof flag detach` or `iof template detach` removes one. Setting one needs what setting the flag's field values needs. The plugin may refuse a value: tell the person its reason.

## Import and export

```sh
iof export > fleet.json
iof import fleet.json --dry-run
iof import fleet.json
```

A file in the [import format][docs/import.md] creates what it names, changes what exists to match, and removes nothing. Run the dry run first and tell the person how much it changes, how many devices each flag in `counts` turns on and off for, and every entry of `warnings`; import only when they agree. `counts` is null when the devices could not be counted, and stderr says why: tell them that, and never that none is reached. Over MCP, `countImport` gives the counts of what `previewImport` showed; give `importProject` the preview's `digest` as the expected one, so it does what they saw or nothing. A file with an error is refused whole, naming the line. A group's `devices` in a file replace the ones it has.

## Why a device refused a set or reverted a flag

`iof device show sensor-17` prints one device. Read:

- `refusal`: the last flag set the device refused, and the `reason`.
- In each of `flags`: `state`, what the device last reported; `resolution` and `level`, what IoF wants it to run and which setting decided; `pending`, a change the device has not reported applying; `waiting_for_restart`; and `revert_reason`, why the device reverted the flag.

`iof api show` prints the OpenAPI document, which gives every value of each field and what it means. Retry a reverted flag only after the person agrees the cause is fixed:

```sh
iof flag retry dark-mode --device sensor-17
iof flag retry dark-mode
```

Without `--device`, the retry covers every device that reverted the flag.

## Change log

```sh
iof change-log show
```

It lists every change, oldest first, with who made it and when. Read it to find the change behind a problem.

## Removing things

`iof flag close`, `iof flag reopen`, `iof flag delete`, `iof device delete`, `iof flag enable`, `iof flag unfreeze`, `iof field delete` and `iof key revoke` need `--yes`. Run them only when the person has asked for that action on that flag, device, field or key.

<!-- x-release-please-start-version -->
[design/fields/decisions/2026-12-10-fields-devices-report.md]: https://github.com/noahdgrant/iof/blob/v0.3.1/design/fields/decisions/2026-12-10-fields-devices-report.md
[design/freezing.md]: https://github.com/noahdgrant/iof/blob/v0.3.1/design/freezing.md
[design/lifecycle.md]: https://github.com/noahdgrant/iof/blob/v0.3.1/design/lifecycle.md
[design/percentage.md]: https://github.com/noahdgrant/iof/blob/v0.3.1/design/percentage.md
[design/projects.md]: https://github.com/noahdgrant/iof/blob/v0.3.1/design/projects.md
[design/roles.md]: https://github.com/noahdgrant/iof/blob/v0.3.1/design/roles.md
[design/server.md#resolving-a-devices-flags]: https://github.com/noahdgrant/iof/blob/v0.3.1/design/server.md#resolving-a-devices-flags
[docs/ci.md]: https://github.com/noahdgrant/iof/blob/v0.3.1/docs/ci.md
[docs/decision-hooks.md]: https://github.com/noahdgrant/iof/blob/v0.3.1/docs/decision-hooks.md
[docs/import.md]: https://github.com/noahdgrant/iof/blob/v0.3.1/docs/import.md
[docs/install.md#7-check-it-with-iof]: https://github.com/noahdgrant/iof/blob/v0.3.1/docs/install.md#7-check-it-with-iof
[docs/mcp.md]: https://github.com/noahdgrant/iof/blob/v0.3.1/docs/mcp.md
[docs/plugins.md]: https://github.com/noahdgrant/iof/blob/v0.3.1/docs/plugins.md
[requirements/iof.md#terms]: https://github.com/noahdgrant/iof/blob/v0.3.1/requirements/iof.md#terms
<!-- x-release-please-end -->
