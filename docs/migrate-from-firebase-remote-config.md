# Migrate from Firebase Remote Config

<!-- group: Migrate -->

Turn the boolean parameters of a Remote Config client template into an IoF [import file](import.md). `iof convert firebase-remote-config` reads the template from its file or from Remote Config's REST API. It changes nothing in Firebase or in IoF, and needs no IoF key. The [converters design](../design/converters.md) says how every converter works.

## Convert

From a template file, which the console's **Download current config file** writes, as does `firebase remoteconfig:get -o remote-config.json`:

```sh
iof convert firebase-remote-config remote-config.json --firmware-version-field app.version > fleet.json
```

From the REST API, with a service account that may read Remote Config, such as one with the Firebase Remote Config Viewer role:

```sh
export GOOGLE_APPLICATION_CREDENTIALS=key.json
iof convert firebase-remote-config --project my-fleet --firmware-version-field app.version > fleet.json
```

`--project` is the Firebase project's ID. The converter reads the service account's key from the file `GOOGLE_APPLICATION_CREDENTIALS` names, or from the file `--service-account-file FILE` names, and never from the command line. It signs a token request with the key, as Google's own libraries do, and reads the project's client template, the one apps fetch. A server template is not read.

When `app.version` or `app.build` holds the device's firmware version, name it with `--firmware-version-field`, and its comparisons become conditions on IoF's `firmware.version`, which every device reports. Without it, both are fields you supply, `app_version` and `app_build`.

The import file goes to standard output, or to `--out FILE`. The report goes to stderr, and as JSON to `--report FILE` for a script. A list of installation IDs is written as the devices' IDs; when your devices have other IDs in IoF, give `--device-map map.csv`, a CSV file with the header `source_id,device_id`.

`iof convert` exits 1 when it left something out, after writing the file and the report, so a script or CI that runs it stops at a gap. Read the report, and pass `--accept-gaps` once you accept what it left out.

### What it converts

| In Remote Config | In IoF |
|---|---|
| A parameter whose value type is Boolean | A flag of the same name and description |
| Its default value | Its setting for all devices |
| A conditional value | A group of the condition's devices, with the value as the flag's setting for it |
| `true`, `t`, `yes`, `y`, `on` and `1`; `false`, `f`, `no`, `n`, `off`, `0` and the empty value, in any case, as an app reads them | On; off |
| A rollout that serves true to a percentage | That percentage, for all devices or for the group |
| `app.version` or `app.build`, the one `--firmware-version-field` names, with `>=` and `<` | `firmware.version` at least and below; both make a range |
| `app.version` and `app.build` otherwise, and `version(app.customSignal['key'])`, with `>=` and `<` | At least and below on a field marked as a version: `app_version`, `app_build` or `key` |
| `app.customSignal['key']` with `.exactlyMatches([...])`, `==` and `!=` | Equals, in and not equal on the field `key` |
| `device.os` with `==` and `!=`, `device.country in [...]`, `device.language in [...]` and `app.id ==` | Equals, not equal and in on the fields `device_os`, `device_country`, `device_language` and `app_id` |
| `app.firebaseInstallationId in [...]` alone | A group that lists the devices |
| `percent <= N` or `percent between 0 and N` beside other elements, serving true | The group at N% |
| `percent <= N` or `percent between 0 and N` alone, serving true, on a parameter whose default is false | All devices at N% |
| Parameter groups | Their parameters, as if ungrouped |

Remote Config gives a parameter the value of the first true condition, in the order the template lists the conditions. IoF has no order: a device in two groups that set a flag differently gets off. So a device that met an earlier condition serving true and a later one serving false is on in Remote Config and off in IoF, never the other way round. The report warns about each flag whose groups set it differently. Each element other than the installation ID becomes a [device field](../design/fields.md) that must be known, and the report lists them. A condition's values are written as the template has them, so supply the fields' values the same way: `device_country` as `de`, not `DE`.

## What it can't carry

The report names each of these, and the setting each takes out with it:

- **Parameters that are not Boolean**: strings, numbers and JSON, and a parameter with no value type, which Remote Config reads as a string. An IoF flag turns new behaviour on or off and carries no other value. Keep such a value in your firmware's configuration, and make a flag of each behaviour it turned on.
- **Elements IoF has no condition for**: `app.userProperty`, `app.audiences`, `app.firstOpenTimestamp`, `device.dateTime`, `app.operatingSystemAndVersion` and `app.browserAndVersion`; `.contains`, `.notContains` and `.matches`; number comparisons other than `==` and `!=`; `>`, `<=`, `==` and `!=` on a version; and an expression joined by `||` or `!`, or one that joins installation IDs to other elements. Give the devices a field whose values say the same, and add the group by hand.
- **Percentages IoF can't carry without inverting a split**: `percent > N`, `percent between A and B` with A above 0, a seed that more than one condition names, a percent condition that serves false, and a percent condition alone that is not the first of a parameter whose default is false.
- **A/B tests, personalizations, and a rollout that serves false.** IoF has none.
- **The in-app default**, and a parameter with no default value: the app's own default is in the firmware, not the template, so it is written as off.
- **A value an app reads as neither true nor false**, such as `maybe`, which is written as off.
- **The same devices for a percentage.** IoF picks the devices for a percentage by a hash of its own, so 20% in IoF are other devices than Remote Config's 20%. A fractional percentage is rounded down. The report names each flag with a percentage. To keep the devices that have the behaviour now, give them a setting of their own before you import; otherwise expect some devices to turn it off and others on, as a new trial, which the agent's confirm-or-revert protects.

A condition left out that served true takes nothing else with it: its devices fall to the later conditions, which give at most on. A condition left out that served anything else kept its devices from the later conditions and the default, so every later setting that turns devices on is left out with it, and the flag stays off for those devices.

## Replace its calls in firmware

Your firmware, or the app beside it, fetches the template's values with a Remote Config SDK and reads each parameter as a boolean. Replace each read with the agent's, after [declaring the flag](firmware.md#declare-the-flags) under the same name. The agent sends no custom signals: IoF decides from the fields you supply and the versions the device reports, and the agent reads the result:

```cpp
// Before: the Remote Config SDK for C++
auto rc = firebase::remote_config::RemoteConfig::GetInstance(app);
if (rc->GetBoolean("new_radio")) { ... }
```

```c
/* After: the agent's */
if (iof_flag_is_on(IOF_FLAG_NEW_RADIO)) { ... }
```

In Rust, the agent's call is `iof_agent::is_on(iof_agent::flags::NEW_RADIO)`, as the [Rust guide](../agent/rust/README.md) shows.

`iof_flag_is_on` reads off until a signed flag set turns the flag on, so keep the old behaviour on the path taken when it reads off, where the in-app default was. Confirm a flag once the new behaviour works, as [the firmware guide](firmware.md#read-confirm-and-fail-a-flag) says. Remove the Remote Config SDK, its fetch and its custom signals once every device runs firmware with the agent.

## Import

```sh
iof import fleet.json --dry-run
iof import fleet.json
```

The dry run says what the file would change and how many devices each flag turns on and off for. Before the import, give each device its values of the fields the report lists under "Supply each device's values of", with the `devices` of an [import file](import.md#1-write-the-file-or-export-one) or from a [connector](connector.md): until IoF has a device's value, the device is off where a group on that field sets off or a percentage. A device need not have checked in yet: its settings wait for it. The [import guide](import.md) says what an import needs and how to split a large fleet.
