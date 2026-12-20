# Migrate from Flagsmith

<!-- group: Migrate -->

Turn the features of one Flagsmith environment into an IoF [import file](import.md). `iof convert flagsmith` reads them from its environment document or from Flagsmith's API. It changes nothing in Flagsmith or in IoF, and needs no IoF key. The [converters design](../design/converters.md) says how every converter works.

## Convert

The environment document is what Flagsmith's server-side SDKs read for local evaluation. It holds the environment's features, the project's segments with their overrides and, when the environment's **Use identity overrides in local evaluation** setting is on, every identity override. Turn that setting on first, under the environment's settings in Flagsmith, so the document holds the identity overrides.

From a file, which `flagsmith environment document` of Flagsmith's CLI prints, or `GET /api/v1/environment-document/` answers for the environment's server-side key:

```sh
iof convert flagsmith environment.json > fleet.json
```

A file whose document does not say that it holds the identity overrides is refused: an override that turned a flag off for one device, missing from it, would leave that device on. If you know the file holds them all, pass `--identity-overrides-in-file`.

From the API, with the environment's server-side key (it starts with `ser.`):

```sh
export FLAGSMITH_ENVIRONMENT_KEY=ser....
iof convert flagsmith --url https://api.flagsmith.com > fleet.json
```

`--url` is the address of Flagsmith's API, without `/api/v1`; give your own for a Flagsmith you host. When the environment's setting is off, the converter reads the identity overrides from the Admin API, which needs an organisation's Admin API key in `FLAGSMITH_API_KEY` too. That route exists only for Edge projects; for any other, turn the setting on. Each key is read from its variable, or from the file `--environment-key-file FILE` or `--api-key-file FILE` names, and never from the command line.

Your firmware or its back end gives Flagsmith the device's ID as the identity's identifier, so here it is the device's ID. When a trait holds the device's firmware version, such as `firmware_version`, give `--firmware-version-field firmware_version`, and its semantic version conditions become conditions on IoF's `firmware.version`, which every device reports.

The import file goes to standard output, or to `--out FILE`. The report goes to stderr, and as JSON to `--report FILE` for a script. When your devices have other IDs in IoF than in Flagsmith, give `--device-map map.csv`, a CSV file with the header `source_id,device_id`.

`iof convert` exits 1 when it left something out, after writing the file and the report, so a script or CI that runs it stops at a gap. Read the report, and pass `--accept-gaps` once you accept what it left out.

### What it converts

| In Flagsmith | In IoF |
|---|---|
| A feature's state in the environment | On or off for all devices |
| A segment override | The override's state for a group of the segment's conditions |
| An identity override | The device's own setting, which comes before every group |
| Conditions `EQUAL`, `NOT_EQUAL` and `IN` | Conditions `equals`, `not_equals` and `in` on a field |
| `GREATER_THAN_INCLUSIVE` and `LESS_THAN` with a `:semver` value | Conditions `at_least` and `below` on a field marked as a version, or on `firmware.version` |
| A `NONE` rule over `EQUAL` and `IN` | Conditions `not_equals` and `not_in` |
| An `ANY` rule | One group that takes any of its conditions; nested in an `ALL` rule, a group for each way to meet the segment |
| `EQUAL` or `IN` on `$.identity.identifier` alone | A group that lists the devices |
| A `PERCENTAGE_SPLIT` in a segment whose override is on | That percentage for the group, rounded down to a whole number; for all devices when it is the segment's only condition |
| A segment with no rules, and a split of 0% | Nothing: they match no device |

Flagsmith gives a device the override of the first segment it matches, lowest priority number first, where IoF gives a device in two groups that disagree off. So a device two segments took in may be off in IoF where Flagsmith had it on, never on where Flagsmith had it off, and the converter writes nothing after a segment that matches every device. Each trait a written group tests becomes a [device field](../design/fields.md) that must be known, and the report lists them.

## What it can't carry

The report names each of these, and the setting each takes out with it:

- **Values.** An IoF flag turns new behaviour on or off and carries no other value, so a feature with a value, in the environment, a segment override or an identity override, or with multivariate options, is left out whole: firmware may read the value. Keep the value in your firmware's configuration, and make a flag of each behaviour it turned on.
- **Conditions IoF has no condition for**: `GREATER_THAN`, `LESS_THAN_INCLUSIVE`, the comparisons without `:semver`, `EQUAL` and `NOT_EQUAL` with `:semver`, `CONTAINS`, `NOT_CONTAINS`, `REGEX`, `MODULO`, `IS_SET` and `IS_NOT_SET`, any other condition in a `NONE` rule or a rule nested in one, and a property of the evaluation context, such as `$.environment.name`, other than the identifier, or the identifier beside other conditions. The segment's override is left out. Give the devices a field whose values say the same, such as a `link` of `strong` for devices whose `rssi` is above -60, and add the group by hand.
- **A split whose override is off.** It turns a share of the segment's devices off, which no IoF setting does. It is left out.
- **What comes after an override left out that turned devices off.** Flagsmith gave those devices the override, so later segments and the environment's state never reached them. In IoF they would, so every later setting that turns devices on is left out too.
- **Archived features.** Flagsmith leaves them out of the environment document, so none is converted; the report says so.
- **The same devices for a percentage.** IoF picks the devices for a percentage by a hash of its own, so 25% in IoF are other devices than Flagsmith's 25%. The report names each flag with a percentage, and each split it rounded down. To keep the devices that have the behaviour now, give them a setting of their own before you import; otherwise expect some devices to turn it off and others on, as a new trial, which the agent's confirm-or-revert protects.

## Replace its calls in firmware

Your firmware, or the service it asks, asks a Flagsmith SDK whether a feature is enabled for the device's identity. Replace each call with the agent's, after [declaring the flag](firmware.md#declare-the-flags) under the same name:

```c
/* Before: Flagsmith, through your own client of its API */
if (flagsmith_is_feature_enabled(client, "new-radio", device_id)) { ... }

/* After: the agent's */
if (iof_flag_is_on(IOF_FLAG_NEW_RADIO)) { ... }
```

```rust
// Before: the flagsmith crate
let flags = flagsmith.get_identity_flags(device_id, Some(traits), None)?;
if flags.is_feature_enabled("new-radio")? { ... }

// After: the agent's
if iof_agent::is_on(NEW_RADIO) { ... }
```

`iof_flag_is_on` reads off until a signed flag set turns the flag on, so keep the old behaviour on the path taken when it reads off. Confirm a flag once the new behaviour works, as [the firmware guide](firmware.md#read-confirm-and-fail-a-flag) says. The agent sends no traits: the values a group tests are the fields you supply in IoF. Remove the Flagsmith client, its key and its polling once every device runs firmware with the agent.

## Import

```sh
iof import fleet.json --dry-run
iof import fleet.json
```

The dry run says what the file would change and how many devices each flag turns on and off for. Before the import, give each device its values of the fields the report lists under "Supply each device's values of", with the `devices` of an [import file](import.md#1-write-the-file-or-export-one) or from a [connector](connector.md): until IoF has a device's value, the device is off where a group on that field sets off or a percentage. A device need not have checked in yet: its settings wait for it. The [import guide](import.md) says what an import needs and how to split a large fleet.
