# Migrate from Azure IoT Hub device twins

<!-- group: Migrate -->

Turn the boolean flags in your device twins into an IoF [import file](import.md), so every device keeps what it runs. Your firmware reads them as booleans under one property of the desired properties, and `iof convert azure-twin` makes each flag an IoF flag, and each device's value its own setting. It changes nothing in IoF or in the hub, and needs no IoF key. The [converters design](../design/converters.md) says how every converter works.

## Convert

Name the property that holds the flags first, with a `.` between nested names. For twins like this one, it is `features`:

```json
{
  "deviceId": "therm-0001",
  "tags": {"site": "oslo", "location": {"region": "eu-north"}},
  "properties": {
    "desired": {"features": {"fast-join": true, "eco-mode": false}},
    "reported": {"features": {"fast-join": true, "eco-mode": false}}
  }
}
```

To read the hub, give the connection string of a shared access policy that can read the registry, such as `registryRead`, in `IOTHUB_CONNECTION_STRING` or a file named by `--connection-string-file`:

```sh
export IOTHUB_CONNECTION_STRING="$(az iot hub connection-string show --hub-name contoso-fleet --policy-name registryRead --query connectionString -o tsv)"
iof convert azure-twin features > fleet.json
```

It queries the hub's device twins, and its module twins to report them, with IoT Hub's query API, signing each call with the policy's key. A device's connection string is refused: it can't read other devices' twins. `--url` names the hub's address when it is not `https://` and the connection string's `HostName`.

Or give a file of twins after it, as `az iot hub query` prints them, with no credential:

```sh
az iot hub query --hub-name contoso-fleet -q "SELECT * FROM devices" > twins.json
iof convert azure-twin features twins.json > fleet.json
```

A flag's name is its key under the property. Each device's setting is its desired value. Where the device reports another value, or none, the desired value is still written, and the report warns of each such device and flag, so you can see which devices have not yet applied what the hub asked of them. Where the device has no desired value and reports one, the reported value is written, with a warning.

To keep the twins' tags, give `--tag` for each tag: its values become each device's value of a [device field](../design/fields.md) named by the tag's last name, so `--tag location.region` gives the field `region`. A tag that holds an object or a list gives no value, with a warning. Groups can then match those fields.

The import file goes to standard output, or to `--out FILE`. The report goes to stderr, and as JSON to `--report FILE` for a script. When your devices have other IDs in IoF than in the hub, give `--device-map map.csv`, a CSV file with the header `source_id,device_id`.

`iof convert` exits 1 when it left something out, after writing the file and the report, so a script or CI that runs it stops at a gap. Read the report, and pass `--accept-gaps` once you accept what it left out.

## What it can't carry

- **A value that is not a boolean.** An IoF flag turns new behaviour on or off and carries no other value, so a flag with a string, a number or an object under the property, on any device, is left out whole, and the report names it. Keep such a value in the twin as configuration.
- **Module twins.** IoF's flags are a device's. The report lists each module twin that holds the property, and its values are not carried. Move the flags to the device twin, or keep them in the module's twin.
- **A device with no such property.** It has no setting of its own, and the report lists it. With no setting it runs each flag off, which is the safe state; give it a setting after the import if it should run one on.
- **What the device reports.** Desired is what the hub asked for, and is what is written. A device that reports another value runs it until it checks in with IoF and is told the desired one, so read the warnings before you import.

## Replace its calls in firmware

Your firmware reads its flags from the twin's desired properties, and reports them back. Replace the read with the agent's, after [declaring each flag](firmware.md#declare-the-flags) under the same name, and stop reporting the flags:

```c
/* Before: the Azure IoT C SDK's twin callback, read with parson */
static void on_twin(DEVICE_TWIN_UPDATE_STATE state, const unsigned char *payload,
                    size_t size, void *context)
{
    JSON_Value *root = json_parse_string((const char *)payload);
    JSON_Object *twin = json_value_get_object(root);
    const char *path = state == DEVICE_TWIN_UPDATE_COMPLETE
        ? "desired.features.fast-join" : "features.fast-join";
    if (json_object_dothas_value_of_type(twin, path, JSONBoolean)) {
        fast_join = json_object_dotget_boolean(twin, path);
    }
    json_value_free(root);
}
IoTHubDeviceClient_LL_SetDeviceTwinCallback(client, on_twin, NULL);

/* After: the agent's */
if (iof_flag_is_on(IOF_FLAG_FAST_JOIN)) { ... }
```

`iof_flag_is_on` reads off until a signed flag set turns the flag on, so keep the old behaviour on the path taken when it reads off. Confirm a flag once the new behaviour works, as [the firmware guide](firmware.md#read-confirm-and-fail-a-flag) says. Once every device runs firmware with the agent, remove the property from the twins' desired properties, by setting it to `null`, so nothing reads both.

### Or keep the twins

A fleet need not move to plain MQTT. The [Azure IoT Hub device twin connector](../connectors/azure-twin/README.md) carries IoF's signed sets and the device's reports inside each device twin, under one key of your choosing, so the devices keep the connection and the credentials they have. On Zephyr, build the agent's MQTT transport in [twin mode](zephyr.md#7-or-connect-it-over-mqtt), and set up IoT Hub as [the connector guide](connector.md#azure-iot-hub-device-twins) says. Use a key other than your old flags' property, and drop the Azure IoT SDK's twin callback from the connection the transport uses: the transport takes every twin answer and desired patch on it.

## Import

```sh
iof import fleet.json --dry-run
iof import fleet.json
```

The dry run says what the file would change and how many devices each flag turns on and off for. A device need not have checked in yet: its settings and field values wait for it. The [import guide](import.md) says what an import needs and how to split a large fleet.
