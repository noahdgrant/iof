# Migrate from Unleash

<!-- group: Migrate -->

`iof convert unleash` reads the features of one Unleash environment, from a feature export or from Unleash's Admin API, and turns them into an [import file](import.md). It changes nothing in Unleash or in IoF, and needs no IoF key. The [converters design](../design/converters.md) says how every converter works.

## Convert

From an export file, which Unleash's Admin UI writes for one environment (a project's **Export**) and which `POST /api/admin/features-batch/export` answers:

```sh
iof convert unleash production export.json --segments segments.json > fleet.json
```

An export names the segments a strategy uses but not their constraints. Give them with `--segments`, a file of what `GET /api/admin/segments` answers. Without it, each strategy that uses a segment is left out.

From the Admin API, with a token that can read the features and the segments, such as a service account's:

```sh
export UNLEASH_TOKEN=...
iof convert unleash production --url https://unleash.example.net --project firmware > fleet.json
```

`--url` is the address of the Unleash instance, without `/api`. The token is read from `UNLEASH_TOKEN`, or from the file `--token-file FILE` names, and never from the command line. Without `--project`, every project's features are converted.

Unleash's SDKs read `userId` from the context, so here it is the device's ID. When a context field holds the device's firmware version, such as `appVersion`, give `--firmware-version-field appVersion`, and its semantic version constraints become conditions on IoF's `firmware.version`, which every device reports.

The import file goes to standard output, or to `--out FILE`. The report goes to stderr, and as JSON to `--report FILE` for a script. When your devices have other IDs in IoF than in Unleash, give `--device-map map.csv`, a CSV file with the header `source_id,device_id`.

`iof convert` exits 1 when it left something out, after writing the file and the report, so a script or CI that runs it stops at a gap. Read the report, and pass `--accept-gaps` once you accept what it left out.

### What it converts

| In Unleash | In IoF |
|---|---|
| A feature disabled in the environment | Off for all devices |
| The `default` strategy (standard) | On for all devices, or for a group when it has constraints |
| `flexibleRollout` (gradual rollout) | A percentage for all devices, or for a group when it has constraints |
| `userWithId` | A group that lists the devices |
| Constraints `IN` and `NOT_IN`, and `IN` on `userId` alone | Conditions `equals`, `in`, `not_equals` and `not_in` on a field, or a group that lists the devices |
| Constraint `STR_STARTS_WITH` that is not case-insensitive | Condition `starts_with` on a field, with its values |
| Constraints `SEMVER_EQ`, `SEMVER_GT`, `SEMVER_GTE` and `SEMVER_LT`, and inverted `SEMVER_EQ`, `SEMVER_GTE`, `SEMVER_LT` and `SEMVER_LTE` | Conditions `equals`, `not_equals`, `at_least` and `below` on a field marked as a version; on `firmware.version`, which takes only `at_least` and `below`, those of `SEMVER_GTE` and `SEMVER_LT` |
| A segment | Its constraints, joined to the strategy's, in the strategy's group |
| Disabled and archived features' strategies, and a rollout of 0% | Nothing: they turn on no device |

Unleash turns a feature on where any of its strategies is on, and an IoF flag gives a device in two groups that disagree off. So the converter writes the strategies so that no device is on in IoF where it was off in Unleash: a device two strategies took in may be on for fewer devices than before, never more. Each context field a written group tests becomes a [device field](../design/fields.md) that must be known, and the report lists them.

## What it can't carry

The report names each of these, and the setting each takes out with it:

- **Variants.** An IoF flag turns new behaviour on or off and carries no other value, so a feature with variants, in the environment or in a strategy, is left out whole. Keep a variant's payload in your firmware's configuration, and make a flag of each behaviour it turned on.
- **Constraints IoF has no condition for**: `STR_ENDS_WITH`, `STR_CONTAINS`, `NUM_*`, `DATE_*`, `REGEX` and `IN_CIDR`, an inverted or case-insensitive `STR_STARTS_WITH` and one with a value that has a comma or a space at either end, `SEMVER_LTE` and an inverted `SEMVER_GT`, any constraint on `sessionId`, `remoteAddress` or `currentTime`, and `userId` beside other constraints, as in a `userWithId` strategy with constraints. The strategy that has one is left out. Give the devices a field whose values say the same, such as a `batch` for serial numbers that end with `-7`, and add the group by hand.
- **Custom strategies** and the old built-in ones, such as `remoteAddress` and `applicationHostname`, and a rollout whose percentage is not a whole number. The strategy is left out.
- **A rollout's group ID** other than the feature's name. Unleash gives rollouts with one group ID the same devices across flags; IoF can't, so such a rollout is left out.
- **A dependency on another feature.** An IoF flag depends on none. The feature is off where its parent was off, so every setting of it that turns devices on is left out. Turn it on once its parent is on for the devices.
- **A feature enabled with no strategy.** Unleash's SDKs do not all read it alike, so it is written as off.
- **The same devices for a percentage.** IoF picks the devices for a percentage by a hash of its own, so 25% in IoF are other devices than Unleash's 25%. The report names each flag with a percentage, and a rollout whose stickiness is a field other than the device's ID. To keep the devices that have the behaviour now, give them a setting of their own before you import; otherwise expect some devices to turn it off and others on, as a new trial, which the agent's confirm-or-revert protects.

A strategy left out takes nothing else with it, as Unleash's strategies are alternatives, apart from a rollout left out ahead of one for all devices: that one is left out too, as the converter can't tell which devices the first held.

## Replace its calls in firmware

Your firmware asks an Unleash SDK, or Unleash Edge, whether a feature is enabled for its context. Replace each call with the agent's, after [declaring the flag](firmware.md#declare-the-flags) under the same name:

```c
/* Before: Unleash, through your own client of its API */
if (unleash_is_enabled(client, "new-radio", &context)) { ... }

/* After: the agent's */
if (iof_flag_is_on(IOF_FLAG_NEW_RADIO)) { ... }
```

```rust
// Before: the unleash-api-client crate
if client.is_enabled(Features::NewRadio, Some(&context), false) { ... }

// After: the agent's
if iof_agent::is_on(NEW_RADIO) { ... }
```

`iof_flag_is_on` reads off until a signed flag set turns the flag on, so keep the old behaviour on the path taken when it reads off. Confirm a flag once the new behaviour works, as [the firmware guide](firmware.md#read-confirm-and-fail-a-flag) says. The agent sends no context: the values a group tests are the fields you supply in IoF. Remove the Unleash client, its token and its polling once every device runs firmware with the agent.

## Import

```sh
iof import fleet.json --dry-run
iof import fleet.json
```

The dry run says what the file would change and how many devices each flag turns on and off for. Before the import, give each device its values of the fields the report lists under "Supply each device's values of", with the `devices` of an [import file](import.md#1-write-the-file-or-export-one) or from a [connector](connector.md): until IoF has a device's value, the device is off where a group on that field sets off or a percentage. A device need not have checked in yet: its settings wait for it. The [import guide](import.md) says what an import needs and how to split a large fleet.
