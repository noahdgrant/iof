# Migrate from AWS IoT Device Shadow

<!-- group: Migrate -->

Turn the boolean flags in each thing's [device shadow](https://docs.aws.amazon.com/iot/latest/developerguide/iot-device-shadows.html) into an IoF [import file](import.md), so every device keeps what it runs. `iof convert aws-iot-shadow` reads every thing's shadow, and each thing's flags become its own device settings. It changes nothing in AWS or in IoF and needs no IoF key. The [converters design](../design/converters.md) says how every converter works.

## Convert

Name the shadow that holds the flags with `--shadow NAME`, or leave it out for the classic shadow, and the keys under the shadow's state that hold them with `--path`, joined by dots. With this shadow, `--path flags`:

```json
{
  "state": {
    "desired": {"flags": {"fast-ota": true, "low-power-idle": false}, "telemetry_interval_s": 60},
    "reported": {"flags": {"fast-ota": true, "low-power-idle": false}, "telemetry_interval_s": 60}
  }
}
```

Each key under the path is a flag of the same name. Without `--path`, every key of the state is one, which suits a named shadow kept for flags alone.

### From AWS IoT's API

```sh
export AWS_ACCESS_KEY_ID=... AWS_SECRET_ACCESS_KEY=... AWS_REGION=eu-west-1
iof convert aws-iot-shadow --shadow flags > fleet.json
```

It lists your things with ListThings, finds your account's data endpoint with DescribeEndpoint, and reads each thing's shadow with GetThingShadow, signing each call with AWS Signature Version 4. The credentials come from `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` and, for temporary credentials, `AWS_SESSION_TOKEN`, or from the files `--access-key-id-file`, `--secret-access-key-file` and `--session-token-file` name, never from an argument. The region comes from `--region` or `AWS_REGION`. The credentials need `iot:ListThings`, `iot:DescribeEndpoint` and `iot:GetThingShadow`, and nothing that writes.

`--thing-type TYPE` reads only the things of that type. `--url` and `--data-url` name other endpoints than `https://iot.REGION.amazonaws.com` and the one DescribeEndpoint gives, such as a VPC endpoint.

### From files

Without access to the API from where you convert, write the things and their shadows with the AWS CLI where you have it, and convert the files:

```sh
aws iot list-things > things.json
data=https://$(aws iot describe-endpoint --endpoint-type iot:Data-ATS --query endpointAddress --output text)
mkdir shadows
for thing in $(jq -r '.things[].thingName' things.json); do
  aws iot-data get-thing-shadow --endpoint-url "$data" --thing-name "$thing" --shadow-name flags \
    "shadows/$thing.json" ||
    rm -f "shadows/$thing.json"
done
iof convert aws-iot-shadow --things things.json --shadows shadows --shadow flags > fleet.json
```

Leave out `--shadow-name` for the classic shadow. A thing with no file in `shadows` is a thing with no such shadow. A `things.json` with a `nextToken` holds only its first page and is refused.

### What it writes

- **Desired, then reported.** A thing's state for a flag is its desired value, or its reported value when it desires none. Where they differ, the file gives the desired value, and the report warns for each such thing and flag, since the thing has not applied it yet.
- **Attributes as fields.** `--attribute NAME`, given once for each attribute, gives each device the thing's attribute as the value of a device field of the same name, which the file defines.

The import file goes to standard output, or to `--out FILE`. The report goes to stderr, and as JSON to `--report FILE` for a script. Each device is named by its thing name; when your devices have other IDs in IoF, give `--device-map map.csv`, a CSV file with the header `source_id,device_id`.

`iof convert` exits 1 when it left something out, after writing the file and the report, so a script or CI that runs it stops at a gap. Read the report, and pass `--accept-gaps` once you accept what it left out.

## What it can't carry

- **A value that is not true or false.** An IoF flag turns new behaviour on or off and carries no other value. That thing's setting for the flag is left out, so the device gets off, and the report names the thing, the flag and the value. Keep such a value in the shadow, as configuration.
- **A thing with no such shadow,** or one whose shadow holds something other than an object at the path. The thing gets no settings, so every flag is off for it, and the report names it. A shadow that holds nothing at the path is a warning, since nothing is left out.
- **An attribute value IoF can't hold.** A field's name is ASCII letters, digits, `-` and `_`, and a value is text that is not empty, so an attribute such as `serial.no`, or an empty value, is left out with a warning.
- **The shadow's other state.** Only the keys under the path are read; the rest of the shadow stays in AWS.

## Replace its calls in firmware

Your firmware learns its flags from the shadow's delta topic and reports them back on its update topic, with the AWS IoT Device Shadow library or your own MQTT code. Replace each read with the agent's, after [declaring the flag](firmware.md#declare-the-flags) under the same name as its key in the shadow:

```c
/* Before: a flag from the shadow's delta, kept by your own code */
if (Shadow_MatchTopicString(topic, topic_length, &type, &thing, &thing_length,
                            &shadow, &shadow_length) == SHADOW_SUCCESS &&
    type == ShadowMessageTypeUpdateDelta) {
    char *value;
    size_t value_length;
    if (JSON_Search(payload, payload_length, "state.flags.fast-ota",
                    sizeof("state.flags.fast-ota") - 1, &value, &value_length) == JSONSuccess) {
        fast_ota = value_length == 4 && memcmp(value, "true", 4) == 0;
        report_flags_to_shadow();
    }
}
if (fast_ota) { ... }

/* After: the agent's */
if (iof_flag_is_on(IOF_FLAG_FAST_OTA)) { ... }
```

`iof_flag_is_on` reads off until a signed flag set turns the flag on, so keep the old behaviour on the path taken when it reads off. The agent reports what the device runs, so the reported state no longer needs writing back. Confirm a flag once the new behaviour works, as [the firmware guide](firmware.md#read-confirm-and-fail-a-flag) says. Once every device runs firmware with the agent, remove the delta handling and the flags from the shadow, or delete the named shadow kept for them.

### Or keep the shadow

A fleet need not move to plain MQTT. The [AWS IoT Device Shadow connector](../connectors/aws-shadow/README.md) carries IoF's signed sets and the device's reports inside each thing's shadow, under one key in a named shadow of your choosing, so the devices keep the connection, the certificates and the policies they have. On Zephyr, build the agent's MQTT transport in [shadow mode](zephyr.md#7-or-connect-it-over-mqtt), and set up AWS IoT as [the connector guide](connector.md#aws-iot-device-shadow) says. Keep the flags out of that shadow: the transport takes every message on its topics.

## Import

```sh
iof import fleet.json --dry-run
iof import fleet.json
```

The dry run says what the file would change and how many devices each flag turns on and off for. A device need not have checked in yet: its settings and field values wait for it. Flags come only from settings of single devices, so the report has no fields to supply, and the fields `--attribute` made have their values in the file. The [import guide](import.md) says what an import needs and how to split a large fleet.
