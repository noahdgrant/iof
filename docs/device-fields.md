# Device fields

<!-- group: Operate a fleet -->

Put your own labels on devices, and make groups from them.

A device field is a name a project admin defines for a fact about devices, such as `site`, `tier` or `channel`. Each device then has at most one value for it. A device reports little of itself, only its ID, firmware version, hardware revision and flags, so device fields carry what you know about it, and [groups](groups.md#make-a-group-by-match) defined by fields hold the devices whose values meet their conditions. "Every device in Oslo" is then one group that keeps itself up to date, not a list kept by hand.

## Who sets the values of a field

When you define a field you say where its values come from:

- **Operators**: a person sets each device's value in the web UI, or an import does.
- **The device**: the firmware reports the value with each report that changes it.
- **The connector**: the gateway or device server that calls IoF knows it, such as a customer's tier, and sends it at each check-in, beside the report.
- **A plugin**: the project's field source looks it up at each check-in, such as in your own database.

A value the device, the connector or a plugin gives is a fact: an operator can't set it, and it is not in History.

## Define a device field

Choose **Device fields** under Fleet. A project admin presses **Create**, types the field's **Name**, letters, digits, `-` and `_`, and chooses:

- **Type**: **Text**, or **Version**, such as a modem's firmware, so a group can take the devices at or above one.
- **Who sets the value**: as above.
- **If a device has no value**: **Optional**, and the device is in none of the field's groups, or **Required**, and it is also kept off what those groups turn off. Say a flag is on for all devices and off for the group `tier=vip`. A device whose tier IoF does not have yet gets the flag when `tier` is optional, and stays off when it is required, in case it is a vip. Whoever supplies a required field then gives every device a value. Leave a field optional when no value means "none of these", such as a tag only testers carry.
- **Groups from its values**, for a field the connector or a plugin sets: see [Make groups from a field](#make-groups-from-a-field).
- **Allowed values**, for a field operators set: see below.

Press **Create**. The page lists each field with its type, who sets it, whether it is required, its allowed values and the groups it makes.

## Allowed values

A field operators set can list the values it may take: type each and press **Add**. With none, any text is allowed. A list keeps a mistyped value from leaving a device out of every group built on the field with nothing to show why. Wherever a device's value is set, the operator then picks from the list, and IoF refuses any other value.

A list that leaves out a value a device has already is refused, naming each such value, so change those devices first. A field the device, the connector or a plugin sets has no list, since IoF does not choose its values.

## Edit a field

Press **Edit** on the field's row. The form is the one that created the field, and every part of it can change:

- **Name**: devices keep their values, and groups and flag templates follow the new name. Groups the field made, such as `tier=gold`, keep the names they have. Change the firmware, connector or plugin that sends the value to send the new name too: IoF ignores the old one, and a device loses its value at its next report or check-in.
- **Type**: a field can't go back to **Text** while a group compares its versions. The refusal names the groups.
- **Who sets the value**: devices keep the values they have until the new source gives others, and a device's page says who gave each. A list of allowed values, or making groups, goes when the new source can't have it, and the form says so first.
- **If a device has no value**: the form counts the devices with no value whose flags turn on or off, flag by flag, before you save. Making a field optional can turn flags on, so the project's [decision hooks](decision-hooks.md) are asked about each such flag, and a denial refuses the edit.

History shows each part that changed, before and after.

## Set the values of a device

Open the device from **Devices** and press **Edit fields** beside **Fields**. Give each field operators set a value, from its list where it has one, and press **Save**. A field left empty has no value. The dialog starts from the device's values, and saving replaces all of them. Its next flag set follows any group it joins or leaves.

The device's page lists every value with who set it and when. Setting values needs the project admin level, since a value can move a device into or out of a group, and letting a device out of a [standing exclusion](groups.md#keep-every-flag-off-for-a-group) this way is put to the decision hooks.

## Make groups from a field

A field the connector or a plugin sets can make one group for each value it brings, such as `site=oslo`, so a new site's devices have their group the moment they first check in. Under **Groups from its values** choose **One for each value**, and give **Most groups**, or leave it empty for no limit. Once it has made that many, a new value makes no group. Turn it on when you create the field or later with **Edit**.

Each group it makes is defined by the one condition that the field equals the value, and says on its page which field made it, so its condition can't change. Choosing **None** with **Edit** leaves the groups it made as ordinary groups whose conditions you can change. See [Groups made from fields](groups.md#groups-made-from-fields).

## Delete a field

Press **Delete** on the field's row. It removes the field's value from every device. A field a group's condition uses can't be deleted, since the group would then hold devices nobody chose.
