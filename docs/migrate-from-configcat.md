# Migrate from ConfigCat

<!-- group: Migrate -->

`iof convert configcat` reads one ConfigCat config in one environment, from its config JSON, and turns it into an [import file](import.md). It changes nothing in ConfigCat or in IoF, and needs no IoF key. The [converters design](../design/converters.md) says how every converter works.

## Convert

The config JSON, `config_v6.json`, is the file ConfigCat's SDKs download. It holds every setting of a config in one environment, with its targeting rules, segments and percentage options. From a copy of it:

```sh
iof convert configcat config_v6.json > fleet.json
```

Or download it, as an SDK does, with the SDK key of the config and environment, which the **SDK Key** button of ConfigCat's dashboard shows:

```sh
export CONFIGCAT_SDK_KEY=...
iof convert configcat --download > fleet.json
```

The key is read from `CONFIGCAT_SDK_KEY`, or from the file `--sdk-key-file FILE` names, and never from the command line, and errors hide it. The download starts at ConfigCat's global CDN and follows the config JSON to the CDN its data governance names, as the SDKs do. `--url` starts it elsewhere, such as at a ConfigCat Proxy or `https://cdn-eu.configcat.com`; it then follows only where the config JSON forces it. The converter reads the config JSON alone, not ConfigCat's Public Management API.

ConfigCat's SDKs read the user's `Identifier`, so here it is the device's ID. When a user attribute holds the device's firmware version, such as `AppVersion`, give `--firmware-version-attribute AppVersion`, and its semver `>=` and `<` conditions become conditions on IoF's `firmware.version`, which every device reports.

The import file goes to standard output, or to `--out FILE`. The report goes to stderr, and as JSON to `--report FILE` for a script. When your devices have other IDs in IoF than in ConfigCat, give `--device-map map.csv`, a CSV file with the header `source_id,device_id`.

`iof convert` exits 1 when it left something out, after writing the file and the report, so a script or CI that runs it stops at a gap. Read the report, and pass `--accept-gaps` once you accept what it left out.

### What it converts

| In ConfigCat | In IoF |
|---|---|
| A feature flag (an on/off toggle setting) | A flag, under the setting's key |
| Its default value ("To all other") | The setting for all devices |
| Its percentage options | The share that serves on, for all devices |
| A targeting rule | A group of its conditions, with the value it serves, or the share of its percentage options that serves on |
| `Identifier IS ONE OF` or `EQUALS` alone, in the targeting rules ahead of every other | Each device's own setting |
| `Identifier IS ONE OF` or `EQUALS` alone, in a later rule | A group that lists the devices |
| `IS ONE OF`, `IS NOT ONE OF`, `EQUALS` and `NOT EQUALS` (cleartext) | Conditions `equals`, `in`, `not_equals` and `not_in` on a field |
| `STARTS WITH ANY OF` (cleartext) | Condition `starts_with` on a field, with its values |
| `>= (semver)` and `< (semver)`, and both on one attribute | Conditions `at_least`, `below` and `range` on a field marked as a version, or on `firmware.version` |
| `IS IN SEGMENT` | The segment's conditions, joined to the rule's |
| `IS NOT IN SEGMENT` of a segment whose conditions are each `IS ONE OF`, `IS NOT ONE OF`, `EQUALS` or `NOT EQUALS` | A group for each of the segment's conditions, the opposite of it with the rule's other conditions, each with the rule's setting |
| A prerequisite flag with no targeting rule and no percentage options | Nothing: its value is the same for every device, so the condition is always met, or the rule never is and is passed over |

ConfigCat serves a device what its first matching targeting rule serves. IoF has no order: a device's own setting comes before its groups', and a device in two groups that set the flag differently gets off. So a device that matched an earlier rule that served on and a later one that served off is off in IoF, never on where ConfigCat had it off. Each user attribute a written group tests becomes a [device field](../design/fields.md) that must be known, and the report lists them: until IoF has a device's value, the device is off where a group of that field sets off or a percentage, as ConfigCat passed over a rule whose attribute the user lacked.

## What it can't carry

The report names each of these, and the setting each takes out with it:

- **Text and number settings.** An IoF flag turns new behaviour on or off and carries no other value, so a setting whose type is text, whole number or decimal number is left out whole. Keep its value in your firmware's configuration, and make a flag of each behaviour it turned on.
- **Comparators IoF has no condition for**: `CONTAINS ANY OF`, `NOT STARTS WITH ANY OF`, `ENDS WITH ANY OF`, the number, date and array comparators, `> (semver)`, `<= (semver)` and the semver `IS ONE OF`, any condition on `Identifier` but `IS ONE OF` and `EQUALS`, `Identifier` beside other conditions, and a value with a comma or a space at either end in a list. Give the devices a field whose values say the same, such as a `batch` for serial numbers that end with `-7`, and add the group by hand.
- **Confidential (hashed) comparators.** The config JSON holds their values only as salted SHA-256 hashes, which can't be read back. Copy the values from ConfigCat's dashboard into a group by hand.
- **`IS NOT IN SEGMENT`** of a segment with a condition that has no opposite IoF can test, such as `CONTAINS ANY OF`.
- **A prerequisite flag** whose value differs from device to device, because it has targeting rules or percentage options. Turn the flag on once its prerequisite is on for the devices.

A targeting rule left out that served on takes nothing else with it: its devices fall to the rules after it, which turn on no more than ConfigCat did. One left out that served off or a percentage held its devices back from every later rule and the default, so every later setting that serves more than off, and the default when it does, is left out with it.

**The same devices for a percentage** are not kept: IoF picks the devices for a percentage by a hash of its own, so 25% in IoF are other devices than ConfigCat's 25%. The report names each flag with a percentage, each share that is not a whole number, which is rounded down, and each flag whose percentage options go by an attribute other than `Identifier`. To keep the devices that have the behaviour now, give them a setting of their own before you import; otherwise expect some devices to turn it off and others on, as a new trial, which the agent's confirm-or-revert protects.

## Replace its calls in firmware

Your firmware asks a ConfigCat SDK for a setting's value for its user, or reads a config JSON it downloads itself. Replace each call with the agent's, after [declaring the flag](firmware.md#declare-the-flags) under the setting's key:

```c
/* Before: ConfigCat, through your own reader of its config JSON */
if (configcat_is_on(config, "new-radio", device_id)) { ... }

/* After: the agent's */
if (iof_flag_is_on(IOF_FLAG_NEW_RADIO)) { ... }
```

```rust
// Before: the configcat crate
let user = User::new(device_id);
if client.get_value("new-radio", false, Some(user)).await { ... }

// After: the agent's
if iof_agent::is_on(NEW_RADIO) { ... }
```

`iof_flag_is_on` reads off until a signed flag set turns the flag on, so keep the old behaviour on the path taken when it reads off. Confirm a flag once the new behaviour works, as [the firmware guide](firmware.md#read-confirm-and-fail-a-flag) says. The agent sends no user object: the values a group tests are the fields you supply in IoF. Remove the ConfigCat SDK, its SDK key and its polling once every device runs firmware with the agent.

## Import

```sh
iof import fleet.json --dry-run
iof import fleet.json
```

The dry run says what the file would change and how many devices each flag turns on and off for. Before the import, give each device its values of the fields the report lists under "Supply each device's values of", with the `devices` of an [import file](import.md#1-write-the-file-or-export-one) or from a [connector](connector.md): until IoF has a device's value, the device is off where a group on that field sets off or a percentage. A device need not have checked in yet: its settings wait for it. The [import guide](import.md) says what an import needs and how to split a large fleet.
