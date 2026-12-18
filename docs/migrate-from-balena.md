# Migrate from balena

<!-- group: Migrate -->

If your fleet turns behaviour on and off with balena environment variables, `iof convert balena` reads them from balena's API and turns them into an [import file](import.md). It changes nothing in balena or in IoF, and needs no IoF key. The [converters design](../design/converters.md) says how every converter works.

## Convert

```sh
export BALENA_API_KEY=...   # an API key that can read the fleet
iof convert balena --fleet acme/sensors --prefix FEATURE_ --on 1,true --off 0,false > fleet.json
```

`--fleet` names the fleet by its slug, as the dashboard shows it, or by its ID. The API key comes from `BALENA_API_KEY`, or from the file `--token-file FILE` names; it is never an argument, so it shows in no process list. Make one under Preferences, Access tokens, in the dashboard. `--url` names an openBalena of your own instead of balena's.

Variables are text, so you say which are flags and what their values mean:

- **Which variables are flags.** `--flags FEATURE_NEW_RADIO,FEATURE_FAST_JOIN` names them, and each flag takes the variable's name. `--prefix FEATURE_` takes every variable whose name starts with it, and names each flag without it: `FEATURE_NEW_RADIO` becomes `NEW_RADIO`.
- **Which values mean on and off.** `--on 1,true` and `--off 0,false`. A value is compared as it is written, so `True` is neither unless you list it.

It reads:

- **The fleet's variable**, which becomes the flag's setting for all devices.
- **A device's variable**, which becomes that device's own setting, and wins over the fleet's, as in balena. A device is named by its UUID. When your devices have other IDs in IoF, give `--device-map map.csv`, a CSV file with the header `source_id,device_id`.
- **Service variables and configuration variables**, only to list them in the report, as the next section says.

The import file goes to standard output, or to `--out FILE`. The report goes to stderr, and as JSON to `--report FILE` for a script. `iof convert` exits 1 when it left something out, after writing the file and the report, so a script or CI that runs it stops at a gap. Read the report, and pass `--accept-gaps` once you accept what it left out.

## What it can't carry

Nothing it leaves out turns a flag on for a device that had it off.

- **A value that is neither on nor off.** The setting it is the value of is left out. For the fleet's variable, the devices with no variable of their own get no setting, so the flag is off for them. For a device's variable, the device is written off, so the fleet's value does not reach it. Add the value to `--on` or `--off` if it means one of them, or keep it in your configuration: an IoF flag carries no other value.
- **Service variables.** One sets a single service's containers, and an IoF flag is a device's. Each that a flag names is in the report. A fleet's service variable whose value is not on keeps that service off on every device without a variable of its own, so the fleet's setting is left out unless it is off. A device's service variable whose value is not on writes that device off. Move the behaviour behind one flag for the device, or keep the service variable.
- **Configuration variables.** Names that start with `BALENA_` or `RESIN_` set up the host OS and the supervisor, not your application. One that the flags name is in the report and left out; keep it in balena.
- **The same devices for a percentage.** balena has no percentage rollout, so there is nothing to carry. To roll a flag out to a share of devices in IoF, set a percentage after the import.

## Replace its calls in firmware

Your application reads each flag from its environment, which the supervisor fills from the variables when it starts the container. Replace each read with the agent's, after [declaring the flag](firmware.md#declare-the-flags) under the same name:

```c
/* Before: the variable the supervisor set */
const char *radio = getenv("FEATURE_NEW_RADIO");
if (radio != NULL && strcmp(radio, "1") == 0) { ... }

/* After: the agent's */
if (iof_flag_is_on(IOF_FLAG_NEW_RADIO)) { ... }
```

A container that is not C reads the flag through the agent the same way, in its own language. `iof_flag_is_on` reads off until a signed flag set turns the flag on, so keep the old behaviour on the path taken when it reads off. A change to a balena variable restarts the container; a flag set from IoF does not, so read the flag where the behaviour runs, not once at start. Confirm a flag once the new behaviour works, as [the firmware guide](firmware.md#read-confirm-and-fail-a-flag) says, and delete the variable in balena once every device runs firmware with the agent.

## Import

```sh
iof import fleet.json --dry-run
iof import fleet.json
```

The dry run says what the file would change and how many devices each flag turns on and off for. A device need not have checked in yet: its settings wait for it. A converted balena fleet has no rules on device properties, so the report names no fields to supply. The [import guide](import.md) says what an import needs and how to split a large fleet.
