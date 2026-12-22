# Flag templates

<!-- group: Operate a fleet -->

Give new flags what they start with, and roll out a template's flags by a schedule template.

A flag template is what a new flag starts with, set by a project admin: a description, firmware and hardware limits, owners, [flag field](flag-fields.md) values, and settings for all devices and for groups, each on, off or a percentage. Every part is optional, and a template sets nothing for a single device. A flag made from a template gets a copy of what the template gives, and then changes as any flag does: changing the template later changes no flag made from it, except where you choose to [turn its flags off for a group](#turn-the-flags-of-a-template-off-for-a-group).

Templates are how a project ships every flag the same way, such as off for a group of protected devices and owned by a release team, without each creator remembering it. Making, changing and deleting templates needs the project admin level; anyone who may create a flag may create one from a template, with no permission for what the template sets.

## Make a template

Choose **Flag templates** under Release, and press **Create**. Give the template its **Name** and any of its parts:

- **Description**: each new flag's, unless its creator gives one.
- **Settings: who the new flag is on for**: a setting for **All devices**, and **Add group** for each group, each served on, off or a percentage.
- **Firmware the flag works on** and **Hardware revisions it works on**, with **Add firmware** and **Add hardware revision**.
- **Owners, beside whoever creates the flag**: keys, people, teams or plugins.
- **Flag fields**: a value for each flag field the project has, a list of its choices or a box of text.
- A section for each attachment a plugin on in the project declares, such as **Rollout** where the rollout schedules plugin is on.

Press **Create**. The list shows each template with what it gives a new flag. Choose a template's name to edit it or delete it. A template can name only the groups, flag fields and owners the project has; where one it names is removed later, creating a flag from it is refused until the template is set again.

## Create a flag from a template

On **Flags**, press **Create** and choose the template under **Template**. The dialog shows what the template gives the flag and, once you name the flag, how many devices it turns on, and that decision hooks are asked first where the template turns any device on. Limits you give here narrow the template's: the flag may run only where both allow, and limits that would leave it no firmware version or hardware revision are refused. Press **Create**.

The flag's page names the template it came from. A template that turns the flag on for any device is put to the decision hooks before the flag exists, and a refusal makes no flag.

## Require a template

A project admin can require that every new flag comes from a template, an import's included. Open **Project settings**, the last page under Govern, and under **Flag templates** press **Require**. It can't be turned on while the project has no template, and the project's last template can't be deleted while it is on. **Stop requiring** turns it off. The Flag templates page says whether the project requires one, and the new-flag form then offers only the templates.

## Turn the flags of a template off for a group

To turn every flag made from one template off for a group of devices, and have the template give the same to the flags made from it later, give the template a setting for the group and apply it to its flags in the same step. You need the project admin level, the template, and the group, made on Groups.

1. Choose **Flag templates** in the rail, and choose the template's name to open it.
2. Press **Add group**, choose the group under **Group**, and choose **Off** under **Serve**. Press **Save**.
3. The next dialog, "Apply to the flags made from" the template, lists what it does before anything changes: the flags it sets the group off on, each flag it skips because it has its own setting for the group, with that setting, and how many devices it turns off at their next check-in. A closed flag is left alone. Press **Apply**.

The template's row shows its setting for the group, such as "Group vip-devices: off". Each flag it listed is off for the group's devices at their next check-in, and History records the template's change and the flags it set.

The offer is made only when the change you saved only turns flags off: every setting that changed became off, and the limits stayed or still name something, which it applies as a narrowing. A change that could turn devices on, such as a setting turned on or a percentage, is not offered, so those flags are changed one at a time.

## Schedule templates

Where the rollout schedules plugin is on in the project, a **schedule template** is a named set of a schedule's steps, each a percentage and a wait, the share of a step's devices that must confirm the flag before the next step, and an optional revert limit, past which the schedule pauses. A schedule created from it copies them, so editing or removing the schedule template later changes no schedule.

Schedule templates are under **Rollout schedules** › **Schedule templates**, and on **Standards**, which shows each with the flag templates that choose it. Whoever may set any flag for all devices presses **Create** there, gives its **Name**, its **Steps** with **Add step**, the share that **Must confirm before the next step, in percent**, and where wanted when to **Pause when more devices than this revert**, and presses **Create**.

## Roll out the flags of a template by a schedule template

A flag template whose **Rollout** names a schedule template gives each flag made from it that rollout, so each one rolls out step by step the same way. You need the rollout schedules plugin on in the project, a schedule template, and a level that may manage templates, create flags and set any flag for all devices.

1. **Make the flag template.** On **Flag templates**, press **Create**. Type the template's **Name** and a **Description** for the flags made from it. Under **Rollout**, choose the **Schedule template**, and press **Create**. The template's row lists Rollout among what it gives.
2. **Make a flag from it.** On **Flags**, press **Create**. Type the flag's **Name**, the one its firmware declares, and choose the template under **Template**. Press **Create**, then choose the flag's name to open its page. Its rollout names the schedule template, which **Create a schedule** picks.
3. **Create its schedule.** On the flag's bar, press **Create a schedule**. The dialog has the flag chosen and **From a schedule template** picked, with the flag's schedule template first and chosen. It says the choice comes from the flag's rollout, and lists its steps. Press **Create**.

The bar then says which step the schedule is at. It moves on by itself, pauses where the schedule template's revert limit says to or when anyone else changes the flag, and is stopped by disabling or closing the flag. [Flags](flags.md#roll-out-by-a-schedule) says more of a schedule.
