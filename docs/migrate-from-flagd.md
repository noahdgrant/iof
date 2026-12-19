# Migrate from OpenFeature flagd

<!-- group: Migrate -->

Turn the [flagd](https://flagd.dev) flag definition file your devices read their flags from into an IoF [import file](import.md). `iof convert flagd` does it. It changes nothing in IoF and needs no key. The [converters design](../design/converters.md) says how every converter works.

## Convert

flagd serves no API that gives its definitions, so the converter reads the file flagd reads, in JSON:

```sh
iof convert flagd flags.flagd.json --firmware-property appVersion > fleet.json
```

Give `-` to read the file from standard input. A file in YAML converts once it is JSON, such as with `yq -o json flags.yaml`. When flagd merges several files, convert each, or merge them first.

A flag carries over like this:

- **Its variants** must all be `true` or `false`. A flag with string, number or object variants is left out.
- **`defaultVariant`** becomes the setting for all devices. With none, or `null`, there is no such setting, and IoF reads off, as your firmware's own default does in flagd.
- **`state: DISABLED`** becomes off for every device.
- **`targeting`** is read as flagd evaluates it. Each branch of an `if` becomes a group and its setting, in order, as the first branch a device meets decides for it. A branch inside a branch adds its condition to its parent's. A branch that answers `null` gives the `defaultVariant`.
- **Conditions.** `==`, `!=`, `in` with a list, and `!` of them, on a context property, become [field conditions](import.md) on a device field of the property's name. `starts_with` with a text becomes a condition that the value starts with it, compared with its case, as flagd compares it; `!` of it can't be carried. `sem_ver` becomes conditions that compare versions, keeping flagd's order: `=` is a range from the version to itself, and `^` and `~` keep the same major, or major and minor, version, as flagd's own evaluator does. `and` and `or` become a group that holds all, or any, of its conditions.
- **`targetingKey`** is the device's ID: `==` and `in` on it become a group of those devices.
- **`--firmware-property NAME`** names the context property that holds the firmware version. Its conditions go on `firmware.version`, which every device reports, so it needs no field.
- **`fractional`** with two variants becomes a percentage: the share of the weight on the `true` variant, rounded down to a whole percentage.
- **`$evaluators`** are expanded where a `$ref` names them.

The import file goes to standard output, or to `--out FILE`. The report goes to stderr, and as JSON to `--report FILE` for a script. Every other property a group tests becomes a device field, which the report lists under fields to supply. When your devices have other IDs in IoF than flagd's `targetingKey`, give `--device-map map.csv`, a CSV file with the header `source_id,device_id`.

`iof convert` exits 1 when it left something out, after writing the file and the report, so a script or CI that runs it stops at a gap. Read the report, and pass `--accept-gaps` once you accept what it left out.

## What it can't carry

When a branch can't be carried, its setting is left out with it, and so is every later setting that serves more than off, the `defaultVariant` included, when the branch served off or a share: those devices would otherwise meet a setting flagd kept them from. The report names each.

- **A flag whose variants are not booleans.** An IoF flag turns new behaviour on or off and carries no other value. Keep such a value in your firmware's configuration.
- **Any other JsonLogic operator**, such as `ends_with`, `<`, `>`, `in` on text, `cat` or `var` with a default. Where your devices report such a property, give them a field whose values say what the test said, such as a `site-kind` of `lab`, and add the group in IoF.
- **An `or` inside an `and`, or the reverse.** An IoF group holds all its conditions or any of them. Split the branch into several before you convert, one for each part of the `or`.
- **A `fractional` over more than two variants**, even when their values are booleans. Rewrite it over one `true` and one `false` variant with the weights you mean.
- **A variant chosen by an expression**, such as a `var` that names the variant.
- **The same devices for a percentage.** IoF picks the devices for a percentage by a hash of its own, so 20% in IoF are other devices than flagd's 20%. The report names each flag with a percentage. To keep the devices that have the behaviour now, list them in a branch on `targetingKey` before you convert; otherwise expect some devices to turn it off and others on, as a new trial, which the agent's confirm-or-revert protects.
- **Devices that two groups disagree about.** In flagd the first branch decides; in IoF a device in two groups that set the flag differently gets off. The converter drops a last branch that serves off when the default is off, but earlier ones stay, so a device that met both gets off in IoF where flagd turned it on. Read the dry run's counts.

## Replace its calls in firmware

Your firmware evaluates each flag through an OpenFeature client, with flagd as its provider, and an evaluation context that carries the device's properties. Replace each evaluation with the agent's, after [declaring the flag](firmware.md#declare-the-flags) under the same name. The agent needs no context: IoF decides from the device's fields and versions on the server, and the agent reads the result:

```go
// Before: OpenFeature with the flagd provider
on, _ := client.BooleanValue(ctx, "new-modem-driver", false,
    openfeature.NewEvaluationContext(deviceID, map[string]any{"site": site, "appVersion": version}))
if on { ... }
```

```c
/* After: the agent's */
if (iof_flag_is_on(IOF_FLAG_NEW_MODEM_DRIVER)) { ... }
```

In Rust, the agent's call is `iof_agent::is_on(iof_agent::flags::NEW_MODEM_DRIVER)`, as the [Rust guide](../agent/rust/README.md) shows.

`iof_flag_is_on` reads off until a signed flag set turns the flag on, as the code default `false` did when flagd could not be reached, so keep the old behaviour on the path taken when it reads off. Confirm a flag once the new behaviour works, as [the firmware guide](firmware.md#read-confirm-and-fail-a-flag) says. Remove the OpenFeature client, its provider and the connection to flagd once every device runs firmware with the agent.

## Import

```sh
iof import fleet.json --dry-run
iof import fleet.json
```

The dry run says what the file would change and how many devices each flag turns on and off for. Before you import, supply each device's values of the fields the report names, such as with [an import](import.md) of `devices` or a connector: a group on a field a device has no value for gives it off where the group sets off or a percentage. A device need not have checked in yet: its settings wait for it. The [import guide](import.md) says what an import needs and how to split a large fleet.
