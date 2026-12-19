# Migrate from Golioth

<!-- group: Migrate -->

If your devices turn behaviour on and off with Golioth device settings, `iof convert golioth` reads them from Golioth's management API and turns them into an [import file](import.md). It changes nothing in Golioth or in IoF, and needs no IoF key. The [converters design](../design/converters.md) says how every converter works.

## Convert

```sh
export GOLIOTH_API_KEY=...   # a project API key
iof convert golioth acme-sensors > fleet.json
```

The argument is the project's ID, as the console shows it. The API key comes from `GOLIOTH_API_KEY`, or from the file `--api-key-file FILE` names; it is never an argument, so it shows in no process list. Make one in the console under the project's settings, API keys. Golioth has no export of its settings, so the converter always reads the API. `--url` names another address for it.

It reads the project's settings, its blueprints and its devices. A setting whose type is boolean is a flag, named by its key:

- **The project's value** becomes the flag's setting for all devices.
- **A blueprint's value** becomes the setting of a group: the devices whose device field `blueprint` equals the blueprint's name. A device has at most one blueprint, so these groups never overlap. The file gives each device its value of `blueprint`, `none` for a device with no blueprint. Where two blueprints share a name, or one is named `none`, the value is the blueprint's ID instead.
- **A device's value** becomes that device's own setting, which wins over its blueprint's and the project's, as in Golioth.

A device is written by its name, which is what firmware usually authenticates with. When your devices have other IDs in IoF, such as a hardware ID, give `--device-map map.csv`, a CSV file with the header `source_id,device_id`. Disabled devices are converted like any other. Cohorts and tags do not change settings, so they are not read.

The import file goes to standard output, or to `--out FILE`. The report goes to stderr, and as JSON to `--report FILE` for a script. `iof convert` exits 1 when it left something out, after writing the file and the report, so a script or CI that runs it stops at a gap. Read the report, and pass `--accept-gaps` once you accept what it left out.

## What it can't carry

Nothing it leaves out turns a flag on for a device that had it off.

- **Settings that are not booleans.** An integer, a float or a string setting is left out whole, and the report says what its values are. An IoF flag carries no other value, so keep it in Golioth, or in your own configuration. A `1` or `0` integer is not read as on or off: make it a boolean in Golioth first if it is one.
- **New devices' blueprints.** `blueprint` is marked `must_be_known`, so a device IoF has no value for yet is kept off what any blueprint's group turns off, where Golioth would have given it its blueprint's value. The report names the field to supply. Give each new device its value, in an [import](import.md) of `devices` or through a [connector](connector.md).
- **What a device runs today.** Golioth keeps the values it sent, not those each device applied. The report warns for each device that was out of sync with its settings when it last reported, and for each that reported an error for a setting that became a flag: it may run another value today.

## Replace its calls in firmware

Your firmware registers a callback for each boolean setting, which Golioth calls when the device connects and on each change. Replace it with the agent's read, after [declaring each flag](firmware.md#declare-the-flags) under the setting's key:

```c
/* Before: the Golioth Firmware SDK's settings */
static enum golioth_settings_status on_new_radio(bool new_value, void *arg)
{
    new_radio = new_value;
    return GOLIOTH_SETTINGS_SUCCESS;
}

struct golioth_settings *settings = golioth_settings_init(client);
golioth_settings_register_bool(settings, "NEW_RADIO", on_new_radio, NULL);

/* After: the agent's */
if (iof_flag_is_on(IOF_FLAG_NEW_RADIO)) { ... }
```

`iof_flag_is_on` reads off until a signed flag set turns the flag on, so keep the old behaviour on the path taken when it reads off. Confirm a flag once the new behaviour works, as [the firmware guide](firmware.md#read-confirm-and-fail-a-flag) says. Once no setting is left, drop `CONFIG_GOLIOTH_SETTINGS`, or lower `CONFIG_GOLIOTH_MAX_NUM_SETTINGS` by the settings that became flags. Delete each setting in Golioth once every device runs firmware with the agent, so nothing reads both.

## Import

```sh
iof import fleet.json --dry-run
iof import fleet.json
```

The dry run says what the file would change and how many devices each flag turns on and off for. A device need not have checked in yet: its settings and field values wait for it. When a blueprint has a value of its own, the report names `blueprint` as a field to supply: the file gives the value of each device Golioth listed, and each device added later needs one too. The [import guide](import.md) says what an import needs and how to split a large fleet.
