# Migrate from GrowthBook

<!-- group: Migrate -->

`iof convert growthbook` reads the features of one GrowthBook environment, from GrowthBook's REST API or from a file of what it answered, and turns them into an [import file](import.md). It changes nothing in GrowthBook or in IoF, and needs no IoF key. The [converters design](../design/converters.md) says how every converter works.

## Convert

GrowthBook has no export file, so the file is the REST API's answer, as `GET /api/v2/features` gives it or as the GrowthBook CLI writes it. Save the saved groups too, which the features name but do not hold:

```sh
growthbook features list --all -o json > features.json
growthbook saved-groups list --all -o json > saved-groups.json
iof convert growthbook production features.json --saved-groups saved-groups.json > fleet.json
```

The file may be one answer of the API, a list of features, or the lines the CLI writes with `--all`, each a page or a feature. Without `--saved-groups`, each rule that targets a saved group is left out.

From the REST API, with a secret API key that can read the features and the saved groups:

```sh
export GROWTHBOOK_API_KEY=secret_...
iof convert growthbook production --url https://api.growthbook.io/api > fleet.json
```

`--url` is the API's address, ending `/api`: `https://api.growthbook.io/api` for GrowthBook Cloud, or your own for a self-hosted GrowthBook. The key is read from `GROWTHBOOK_API_KEY`, or from the file `--key-file FILE` names, and never from the command line. `--project ID` converts only that project's features; without it, every project's. Archived features are not converted.

GrowthBook's SDKs pick a rollout's devices by the attribute `id` unless told otherwise, so `id` is the device's ID here. When your devices put their ID in another attribute, such as `deviceId`, give `--device-id-attribute deviceId`. When an attribute holds the device's firmware version, such as `fwVersion`, give `--firmware-version-attribute fwVersion`, and its version conditions become conditions on IoF's `firmware.version`, which every device reports.

The import file goes to standard output, or to `--out FILE`. The report goes to stderr, and as JSON to `--report FILE` for a script. When your devices have other IDs in IoF than in GrowthBook, give `--device-map map.csv`, a CSV file with the header `source_id,device_id`.

`iof convert` exits 1 when it left something out, after writing the file and the report, so a script or CI that runs it stops at a gap. Read the report, and pass `--accept-gaps` once you accept what it left out.

### What it converts

| In GrowthBook | In IoF |
|---|---|
| A boolean feature disabled in the environment | Off for all devices, since GrowthBook's SDKs read it as null |
| A boolean feature's default value in the environment | The setting for all devices |
| A `force` rule | A group of its condition, set on or off; for every device, the setting for all devices |
| A `rollout` rule of `true` | A percentage of its coverage for the group, or for all devices |
| Conditions: a value, `$eq`, `$ne`, `$in`, `$nin`, `$vgte`, `$vlt`, and `$vgte` with `$vlt` on one attribute | Conditions `equals`, `not_equals`, `in`, `not_in`, `at_least`, `below` and `range` on a field |
| `$and` at the top of a condition, and its attributes | All of the group's conditions |
| `$or` at the top of a condition | A group for each branch, each with the rule's setting |
| The device ID attribute tested by a value, `$eq` or `$in` | A group that lists the devices |
| A saved group of type `condition` | Its condition, joined to the rule's |
| A saved group of type `list` | `in` on its attribute, or a group that lists the devices when the attribute is the device's ID; with `none`, `not_in` |
| A prerequisite on a feature that is the same for every device, such as one with no rules | Nothing, when it is met; the flag or rule is off, when it is not |
| Disabled rules, rules of other environments, and a rollout of 0% | Nothing: they turn on no device |

GrowthBook asks the rules in order and the first that takes a device decides; a device a rollout leaves out of its share falls through to the rules after it. In IoF a group's setting comes before the setting for all devices, any group's `off` wins, and a device a group's percentage leaves out gets its other groups' settings, and off when they have none. So a flag may be on for fewer devices in IoF than in GrowthBook, never more: a device a rollout to a group left out, which met no later rule, got GrowthBook's default and is off in IoF. The report warns about each rollout where that default is not off. Each attribute a written group tests becomes a [device field](../design/fields.md) that must be known, and the report lists them.

## What it can't carry

The report names each of these, and the setting each takes out with it:

- **Features that are not boolean.** An IoF flag turns new behaviour on or off and carries no other value, so a string, number or JSON feature is left out whole. Keep the value in your firmware's configuration, and make a flag of each behaviour it turned on.
- **Experiments**: rules of the types `experiment`, `experiment-ref`, `safe-rollout` and `contextual-bandit-ref`, and a holdout. They serve values by weight to measure them, which IoF does not do. Settings after one that can serve false are left out too, since the devices it held back would meet them. Run the experiment to its end in GrowthBook first, or turn the flag on in IoF by hand once you have a winner.
- **A rollout of `false`.** The devices outside its share fall through to the rules after it, which IoF can't say, so it and the settings after it that turn devices on are left out.
- **Operators IoF has no condition for**: `$veq`, `$vne`, `$vgt`, `$vlte`, the number and text comparisons such as `$gt` and `$lt`, `$regex`, `$exists`, `$type`, `$elemMatch`, `$all`, `$size`, `$not`, `$nor`, an `$and` or `$or` inside another, a condition on a whole object or list, and the device ID attribute tested any other way than by a value or a list, or beside other conditions. The rule that has one is left out. Give the devices a field whose values say the same, such as a `batch` for serial numbers that match a pattern, and add the group by hand.
- **Saved groups IoF can't hold**: a `remote` group, whose members GrowthBook does not keep; a `list` group with no value, which GrowthBook reads as everyone or no one by a setting; `none` over a group of device IDs or over a condition group of more than one equal or list test.
- **Scheduled rules**, and rules scoped to projects. A schedule turns a rule on or off at a time, and a project scope picks the SDKs that see it, neither of which an IoF device has.
- **A prerequisite on a feature whose value depends on the device.** An IoF flag depends on none. The flag or rule is off where its parent was not met, so each setting of it that turns devices on is left out.
- **The same devices for a percentage.** IoF picks the devices for a percentage by a hash of its own, so 25% in IoF are other devices than GrowthBook's 25%, and a coverage such as 33.3% is rounded down to a whole percentage. The report names each flag with a percentage, and a rollout hashed on an attribute other than the device's ID. To keep the devices that have the behaviour now, give them a setting of their own before you import; otherwise expect some devices to turn it off and others on, as a new trial, which the agent's confirm-or-revert protects.

## Replace its calls in firmware

Your firmware asks a GrowthBook SDK whether a feature is on, with the device's attributes, or reads GrowthBook's features endpoint with a client of its own. Replace each call with the agent's, after [declaring the flag](firmware.md#declare-the-flags) under the same name. The agent sends no attributes: IoF decides from the device's fields and versions on the server, and the agent reads the result:

```python
# Before: a GrowthBook SDK
gb = GrowthBook(attributes={"id": device_id, "region": region, "fwVersion": version}, features=features)
if gb.is_on("new-radio"): ...
```

```c
/* After: the agent's */
if (iof_flag_is_on(IOF_FLAG_NEW_RADIO)) { ... }
```

In Rust, the agent's call is `iof_agent::is_on(iof_agent::flags::NEW_RADIO)`, as the [Rust guide](../agent/rust/README.md) shows.

`iof_flag_is_on` reads off until a signed flag set turns the flag on, as GrowthBook's SDKs read an unknown feature as off, so keep the old behaviour on the path taken when it reads off. Confirm a flag once the new behaviour works, as [the firmware guide](firmware.md#read-confirm-and-fail-a-flag) says. Remove the GrowthBook SDK, its client key and its refreshing once every device runs firmware with the agent.

## Import

```sh
iof import fleet.json --dry-run
iof import fleet.json
```

The dry run says what the file would change and how many devices each flag turns on and off for. Before the import, give each device its values of the fields the report lists under "Supply each device's values of", with the `devices` of an [import file](import.md#1-write-the-file-or-export-one) or from a [connector](connector.md): until IoF has a device's value, the device is off where a group on that field sets off or a percentage. A device need not have checked in yet: its settings wait for it. The [import guide](import.md) says what an import needs and how to split a large fleet.
