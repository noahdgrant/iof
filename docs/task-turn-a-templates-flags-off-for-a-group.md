# Turn a template's flags off for a group

<!-- group: Get started -->

Turn every flag made from one template off for a group of devices, and have the template give the same to the flags made from it later. A flag template gives each flag made from it its settings: give the template a setting for the group and apply it to its flags in the same step. This guide does it in the web UI, from the Flags page to the Flag templates page and nothing else. The [flag templates design](../design/templates.md#the-web-ui) says what a template gives a flag.

You need a role in the project that may manage templates and set flags for a group, a template whose flags you want off for the group, and the group, made on the Groups page.

## 1. Open the template

Sign in. The web UI opens on the Flags page. Choose Flag templates in the rail. Press the template's name to open it.

## 2. Add the group, off

Press **Add group**, choose the group under **Group**, and choose **Off** under **Serve**. Press **Save**.

## 3. Apply it to the template's flags

The dialog, "Apply to the flags made from" the template, lists what it does before anything changes: the flags it sets the group off on, each flag it skips because it has its own setting for the group, with that setting, and how many devices it turns them off for at their next check-in. A flag that is closed is left alone. Press **Apply**.

The template's row shows its setting for the group, such as "Group vip-devices: off". Each flag it listed is off for the group's devices at their next check-in, and the change log records the template's change and the flags it set.
