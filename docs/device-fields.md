# Device fields

<!-- group: Operate a fleet -->

Put your own labels on devices, and make groups from them.

A device field is a name a project admin defines for a fact about devices, such as `site`, `tier` or `channel`. Each device then has at most one value for it. A device reports little of itself, only its ID, firmware version, hardware revision and flags, so device fields carry what you know about it, and [groups](groups.md#make-a-group-by-match) defined by fields hold the devices whose values meet their conditions. "Every device in Oslo" is then one group that keeps itself up to date, not a list kept by hand.

## Who sets the values of a field

When you define a field you say where its values come from, and it can't change later:

- **Operators**: a person sets each device's value in the web UI, or an import does.
- **The device**: the firmware reports the value with each report that changes it.
- **The connector, at each check-in**: the gateway or device server that calls IoF knows it, such as a customer's tier, and sends it beside the report.
- **The project's field source, a plugin, at each check-in**: a plugin looks it up, such as in your own database.

A value the device, the connector or a plugin gives is a fact: an operator can't set it, and it is not in History.

## Define a device field

Choose **Device fields** under Fleet. A project admin presses **Create**, types the field's **Name**, letters, digits, `-` and `_`, and chooses:

- **Holds**: **Text**, or **A version, which groups can compare**, such as a modem's firmware, so a group can take the devices at or above one.
- **Set by**: who gives its values, as above.
- **A device with no value**: whether it **Is left out of the field's groups**, or **Also gets off what those groups turn off: the field must be known**. Mark a field as one that must be known when a device with no value should be treated as one the group turns off. With `tier` marked, a flag on for all devices and off for `tier=vip` stays off for a device whose tier IoF does not have yet. Whoever supplies the field then gives every device a value. A field where no value means "none of these", such as a tag only testers carry, is left unmarked.
- **Choices**, for a field operators set: see below.
- **Groups**, for a field the connector or a plugin sets: see [Make groups from a field](#make-groups-from-a-field).

Press **Create**. The page lists each field with who sets it, its marks, its choices and the groups it makes.

## Choices

A field operators set can list its **Choices**, the values it may take: type each and press **Add choice**. With none, it takes any text. Choices keep a mistyped value from leaving a device out of every group built on the field with nothing to show why. Wherever a device's value is set, a field with choices is then a list of them, and IoF refuses any other value.

To change them, press **Edit** on the field's row. A list that leaves out a value a device has already is refused, naming each such value, so change those devices first. A field the device, the connector or a plugin sets takes no choices, since IoF does not choose its values.

## Set the values of a device

Open the device from **Devices** and press **Edit fields** beside **Fields**. Give each field operators set a value, from its list where it has choices, and press **Save**. A field left empty has no value. The dialog starts from the device's values, and saving replaces all of them. Its next flag set follows any group it joins or leaves.

The device's page lists every value with who set it and when. Setting values needs the project admin level, since a value can move a device into or out of a group, and letting a device out of a [standing exclusion](groups.md#keep-every-flag-off-for-a-group) this way is put to the decision hooks.

## Make groups from a field

A field the connector or a plugin sets can make one group for each value it brings, such as `site=oslo`, so a new site's devices have their group the moment they first check in. Under **Groups** choose **Makes one for each value**, as devices check in, and give **Most groups it makes**, or leave it empty for no limit. Once it has made that many, a new value makes no group. Turn it on when you create the field or later with **Edit**.

Each group it makes is defined by the one condition that the field equals the value, and says on its page which field made it, so its condition can't change. Turning the mark off with **Edit** and **Makes none** leaves the groups it made as ordinary groups whose conditions you can change. See [Groups made from fields](groups.md#groups-made-from-fields).

## Delete a field

Press **Delete** on the field's row. It removes the field's value from every device. A field a group's condition uses can't be deleted, since the group would then hold devices nobody chose.
