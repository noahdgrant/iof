# Migrate from your own file or table

<!-- group: Migrate -->

Turn flags that live in a file or a database table of your own into an IoF [import file](import.md). Write them out as CSV or JSON in the format below, and `iof convert generic` turns them into the import file. It changes nothing in IoF and needs no key. The [converters design](../design/converters.md) says how every converter works.

## The format

Each flag has a **state** for every device, `on` or `off`, and may have a **percentage**, which with the state `on` turns it on for that share of the devices. A device can have a state of its own, which wins over the flag's. `true` and `false` are read as `on` and `off`. Any other state, such as `blue` or `3`, is not a flag IoF can hold: the flag is left out and the report says so.

As CSV, with a header naming the columns, in any order. `flag` and `state` are needed. A row with no `device` is the flag's state for every device; a row with one is that device's own state:

```csv
flag,state,percentage,device,description
dark-mode,on,25%,,A darker screen
new-radio,off,,,
new-radio,on,,sensor-1,
new-radio,off,,sensor-2,
fast-join,on,,,"Joins faster, with fewer retries"
```

As JSON, the same, with each device's own state under `devices`:

```json
{
  "flags": [
    {"flag": "dark-mode", "description": "A darker screen", "state": "on", "percentage": 25},
    {"flag": "new-radio", "state": "off", "devices": {"sensor-1": "on", "sensor-2": "off"}},
    {"flag": "fast-join", "state": true}
  ]
}
```

A percentage is a whole number from 0 to 100, with or without `%`, and needs the state `on`. A flag has one row with no device at most, and a device one row for each flag. A column or a member the format lacks is refused, so a typo never passes.

## Convert

```sh
iof convert generic flags.csv > fleet.json
```

The format comes from the file's extension, `.csv` or `.json`; for another name, or `-` for standard input, give `--format csv` or `--format json`.

The import file goes to standard output, or to `--out FILE`. The report goes to stderr, and as JSON to `--report FILE` for a script. When your devices have other IDs in IoF than in your file, give `--device-map map.csv`, a CSV file with the header `source_id,device_id`.

`iof convert` exits 1 when it left something out, after writing the file and the report, so a script or CI that runs it stops at a gap. Read the report, and pass `--accept-gaps` once you accept what it left out.

## What it can't carry

- **A flag with a state that is not on or off.** An IoF flag turns new behaviour on or off and carries no other value. Keep such a value in your firmware's configuration.
- **The same devices for a percentage.** IoF picks the devices for a percentage by a hash of its own, so 25% in IoF are other devices than the 25% your file chose. The report names each flag with a percentage. To keep the devices that have the behaviour now, list them as devices with a state of their own before you convert; otherwise expect some devices to turn it off and others on, as a new trial, which the agent's confirm-or-revert protects.

## Replace its calls in firmware

Your firmware reads its flags from wherever your file or table reached it, such as a configuration download. Replace each read with the agent's, after [declaring the flag](firmware.md#declare-the-flags) under the same name:

```c
/* Before: your own lookup */
if (config_flag_enabled("dark-mode")) { ... }

/* After: the agent's */
if (iof_flag_is_on(IOF_FLAG_DARK_MODE)) { ... }
```

`iof_flag_is_on` reads off until a signed flag set turns the flag on, so keep the old behaviour on the path taken when it reads off. Confirm a flag once the new behaviour works, as [the firmware guide](firmware.md#read-confirm-and-fail-a-flag) says, and remove your own lookup and the download that fed it once every device runs firmware with the agent.

## Import

```sh
iof import fleet.json --dry-run
iof import fleet.json
```

The dry run says what the file would change and how many devices each flag turns on and off for. A device need not have checked in yet: its settings wait for it. The [import guide](import.md) says what an import needs and how to split a large fleet.
