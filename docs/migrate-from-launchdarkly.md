# Migrate from LaunchDarkly

<!-- group: Migrate -->

`iof convert launchdarkly` reads the flags of one LaunchDarkly project in one environment, from LaunchDarkly's REST API or from answers of it you saved, and turns them into an [import file](import.md). It changes nothing in LaunchDarkly or in IoF, and needs no IoF key. The [converters design](../design/converters.md) says how every converter works.

## Convert

From the REST API, with an access token that can read the project's flags and segments, such as a service token with the Reader role. An SDK key can't call the REST API.

```sh
export LD_ACCESS_TOKEN=...
iof convert launchdarkly production device --url https://app.launchdarkly.com --project firmware > fleet.json
```

The first argument is the environment's key, the second the context kind your firmware evaluates flags as: the kind whose key is the device's ID. SDKs older than contexts evaluate as `user`. There is no default, as a wrong one would carry the wrong targets and rules. `--url` is the address of your LaunchDarkly instance, and `--project` the project's key. The token is read from `LD_ACCESS_TOKEN`, or from the file `--token-file FILE` names, and never from the command line.

From saved answers, when the machine that converts can't reach LaunchDarkly:

```sh
curl -H "Authorization: $LD_ACCESS_TOKEN" -H "LD-API-Version: 20240415" \
  "https://app.launchdarkly.com/api/v2/flags/firmware?env=production&summary=0&filter=filterEnv:production&limit=100" > flags.json
curl -H "Authorization: $LD_ACCESS_TOKEN" -H "LD-API-Version: 20240415" \
  "https://app.launchdarkly.com/api/v2/segments/firmware/production?limit=100" > segments.json
iof convert launchdarkly production device flags.json --segments segments.json > fleet.json
```

Without `summary=0` the answer leaves out targets, rules and prerequisites, and without `filterEnv` it leaves out the environment, which the converter then refuses. When a list has more than one page, save each page, by its `_links.next`, and give every file: the converter refuses files that hold fewer items than the list's `totalCount`. Without `--segments`, each rule that uses a segment is left out.

When an attribute of the context holds the device's firmware version, such as `firmwareVersion`, give `--firmware-version-attribute firmwareVersion`, and its `semVerLessThan` clauses become conditions on IoF's `firmware.version`, which every device reports.

The import file goes to standard output, or to `--out FILE`. The report goes to stderr, and as JSON to `--report FILE` for a script. When your devices have other IDs in IoF than their context keys in LaunchDarkly, give `--device-map map.csv`, a CSV file with the header `source_id,device_id`.

`iof convert` exits 1 when it left something out, after writing the file and the report, so a script or CI that runs it stops at a gap. Read the report, and pass `--accept-gaps` once you accept what it left out.

### What it converts

| In LaunchDarkly | In IoF |
|---|---|
| A boolean flag that is off | Its off variation for all devices, which is off when it has none |
| The fallthrough, a variation or a percentage rollout | The setting for all devices |
| Individual targets of the devices' context kind | Each device's own setting; a device in both lists is off |
| A rule | A group of its clauses, all of which must hold, with its variation or its rollout's percentage |
| Clause `in`, with one value or several, and negated | Conditions `equals`, `in`, `not_equals` and `not_in` on a field |
| Clause `in` on `key`, alone in its rule | A group that lists the devices |
| Clause `startsWith` | Condition `starts_with` on a field, with its values |
| Clause `semVerLessThan`, and negated | Conditions `below` and `at_least` the highest of its values, on a field marked as a version or on `firmware.version` |
| Clause `segmentMatch` | A group for each segment it names: the segment's included keys, and each of its rules joined to the rule's other clauses |
| A prerequisite whose flag is off, or on and serving one variation to every context | The flag as LaunchDarkly serves it: every setting kept, or its off variation for all devices |
| A rollout's weights | A percentage: the weight of the `true` variation, rounded down to a whole percentage |

LaunchDarkly takes a flag's first matching rule, and IoF gives a device in two groups that disagree off. So a device that matched an earlier rule serving true and a later one serving false is off in IoF: a device two rules took in may be on for fewer devices than before, never more. Each attribute a written group tests becomes a [device field](../design/fields.md) that must be known, and the report lists them.

## What it can't carry

The report names each of these, and the setting each takes out with it:

- **Flags that are not boolean**, migration flags among them. An IoF flag turns new behaviour on or off and carries no other value, so the flag is left out whole. Keep a variation's value in your firmware's configuration, and make a flag of each behaviour it turned on.
- **Clauses IoF has no condition for**: `endsWith`, `contains`, `matches`, the number and date operators, `semVerEqual`, `semVerGreaterThan` and its negation, a negated `startsWith`, a clause on `key` beside other clauses, and a value that is not text. Give the devices a field whose values say the same, such as a `batch` for serial numbers that end with `-7`, and add the group by hand.
- **Clauses and rollouts on another context kind.** A device evaluates as one context kind, the one you named; a multi-context could match a clause on another, which IoF can't hold. Targets of another kind never match the device's context, so they are left out with a warning.
- **Segments IoF can't hold**: one that excludes keys, a big segment, whose members the API does not answer, a segment rule that takes a share of its contexts, a segment inside a segment, and a negated `segmentMatch` or more than one in a rule.
- **Experiments.** A rule or fallthrough whose rollout is an experiment's allocation is left out.
- **A prerequisite whose flag serves devices differently.** IoF flags depend on none. A device that failed the prerequisite got the off variation, so every setting of the flag that turns devices on is left out. Turn it on once its prerequisite is on for the devices.
- **Archived flags.** They are not converted, and the report names them as a warning.
- **The stages of a progressive or guarded rollout.** Its current weights are carried as a percentage, and the report warns that its stages are not. Move the percentage in IoF yourself.
- **The same devices for a percentage.** IoF picks the devices for a percentage by a hash of its own, so 25% in IoF are other devices than LaunchDarkly's 25%. The report names each flag with a percentage, a weight it rounded down, and a rollout that buckets by an attribute other than `key`. To keep the devices that have the behaviour now, give them a setting of their own before you import; otherwise expect some devices to turn it off and others on, as a new trial, which the agent's confirm-or-revert protects.

A rule left out that served true takes nothing else with it: its devices fall to later rules, which give at most on. A rule left out that served false or a percentage held its devices back from every later rule and the fallthrough, so each of those that turns devices on is left out too.

## Replace its calls in firmware

Your firmware, or the gateway or service that speaks for it, asks a LaunchDarkly SDK for a flag's variation for a context. Replace each call with the agent's, after [declaring the flag](firmware.md#declare-the-flags) under the same key:

```c
/* Before: LaunchDarkly's C client SDK */
if (LDBoolVariation(client, "new-radio", false)) { ... }

/* After: the agent's */
if (iof_flag_is_on(IOF_FLAG_NEW_RADIO)) { ... }
```

```rust
// Before: LaunchDarkly's Rust server SDK
if client.bool_variation(&context, "new-radio", false) { ... }

// After: the agent's
if iof_agent::is_on(NEW_RADIO) { ... }
```

`iof_flag_is_on` reads off until a signed flag set turns the flag on, so keep the old behaviour on the path taken when it reads off. Confirm a flag once the new behaviour works, as [the firmware guide](firmware.md#read-confirm-and-fail-a-flag) says. The agent sends no context: the values a group tests are the fields you supply in IoF. Remove the SDK, its key and its streaming connection once every device runs firmware with the agent.

## Import

```sh
iof import fleet.json --dry-run
iof import fleet.json
```

The dry run says what the file would change and how many devices each flag turns on and off for. Before the import, give each device its values of the fields the report lists under "Supply each device's values of", with the `devices` of an [import file](import.md#1-write-the-file-or-export-one) or from a [connector](connector.md): until IoF has a device's value, the device is off where a group on that field sets off or a percentage. A device need not have checked in yet: its settings wait for it. The [import guide](import.md) says what an import needs and how to split a large fleet.
