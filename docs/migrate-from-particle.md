# Migrate from Particle

<!-- group: Migrate -->

If your product turns behaviour on and off with Particle environment variables, `iof convert particle` reads them from Particle's API and turns them into an [import file](import.md). It changes nothing in Particle or in IoF, and needs no IoF key. The [converters design](../design/converters.md) says how every converter works.

## Convert

```sh
export PARTICLE_ACCESS_TOKEN=...   # an access token that can list the product's devices and environment
iof convert particle acme-sensors > fleet.json
```

Name the product by its ID or its slug, as the console shows it. The access token comes from `PARTICLE_ACCESS_TOKEN`, or from the file `--token-file FILE` names; it is never an argument, so it shows in no process list. It needs the scopes `devices:list` and `env:list` on the product.

A variable is a flag when every value the cloud sets for it is `true` or `false`, the strings `System.getEnv` reads as a boolean. Its name is the flag's. It reads what Particle last rolled out, since that is what devices were sent:

- **The product's value**, its own or the one it inherits from the organization or Sandbox, which becomes the flag's setting for all devices.
- **A device's own value**, which becomes that device's own setting, and wins over the product's, as in Particle. A device is named by its Particle device ID. When your devices have other IDs in IoF, give `--device-map map.csv`, a CSV file with the header `source_id,device_id`.

It reads every device of the product, a page at a time, and each device's environment, so a large product takes one call for each device.

The import file goes to standard output, or to `--out FILE`. The report goes to stderr, and as JSON to `--report FILE` for a script. `iof convert` exits 1 when it left something out, after writing the file and the report, so a script or CI that runs it stops at a gap. Read the report, and pass `--accept-gaps` once you accept what it left out.

## What it can't carry

Nothing it leaves out turns a flag on for a device that had it off.

- **A variable with any other value.** If the product, the organization or any device sets a value other than `true` or `false`, such as an endpoint or `auto`, the whole variable is left out, with each such value in the report. A flag carries no other value, so keep that variable in Particle; to carry it as a flag, set it to `true` or `false` everywhere and convert again.
- **Defaults built into the firmware.** A value from the Firmware layer is set in the firmware's `project.properties`, not in the cloud, and differs between firmware versions. Each that the cloud does not override is in the report and left out, so in IoF the flag is off for those devices until you set it.
- **Changes that are not rolled out.** It reads the last rollout, not the latest values. The report warns for each variable whose latest value differs, so you can roll it out, or set it in IoF after the import.
- **What a device reports.** Particle applies a new value when a device restarts. The report warns for each device that last reported another value than the rollout gives it; IoF gives it the rolled-out value at its next check-in.
- **Ledger.** Particle merges no product and device ledgers, so which value wins is up to your firmware, and the converter can't tell. It does not read ledgers. Make a flag in IoF for each that turns behaviour on and off.
- **The same devices for a percentage.** Particle environment has no percentage rollout, so there is nothing to carry. To roll a flag out to a share of devices in IoF, set a percentage after the import.

## Replace its calls in firmware

Your application reads each flag with `System.getEnv`, which needs Device OS 6.4.0 or later. Replace each read with the agent's, after [declaring the flag](firmware.md#declare-the-flags) under the same name:

```cpp
// Before: the environment Particle rolled out
bool radio = false;
if (System.getEnv("NEW_RADIO", radio) && radio) { ... }

// After: the agent's
if (iof_flag_is_on(IOF_FLAG_NEW_RADIO)) { ... }
```

`iof_flag_is_on` reads off until a signed flag set turns the flag on, so keep the old behaviour on the path taken when it reads off. A new environment value applies when the device restarts; a flag set from IoF applies without one, so read the flag where the behaviour runs, not once at start. Confirm a flag once the new behaviour works, as [the firmware guide](firmware.md#read-confirm-and-fail-a-flag) says, and delete the variable in Particle once every device runs firmware with the agent.

## Import

```sh
iof import fleet.json --dry-run
iof import fleet.json
```

The dry run says what the file would change and how many devices each flag turns on and off for. A device need not have checked in yet: its settings wait for it. A converted Particle product has no rules on device properties, so the report names no fields to supply. The [import guide](import.md) says what an import needs and how to split a large fleet.
