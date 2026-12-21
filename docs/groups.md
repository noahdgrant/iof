# Groups

<!-- group: Operate a fleet -->

Make sets of devices, by name or by match, and keep every flag off for one with a standing exclusion.

A group is a set of devices you set a flag for together, such as your testers or the devices at one site. Anything that takes a group takes any kind of group the same: a flag's setting or percentage, a [flag template](flag-templates.md)'s settings, and a standing exclusion. A group is one of two kinds, never both:

- **Listed**: it holds the device IDs you give it. A device can be listed before it has ever checked in, and joins the group once it does.
- **Defined by fields**: it holds the devices whose [device fields](device-fields.md), or firmware version, meet its conditions. A device joins and leaves as its values change, and its next flag set follows.

You need the project admin level to create and change groups, and to see them, a level that may read devices.

## The group list

**Groups**, under Fleet, lists each group with how many devices it holds, its conditions, or its first devices where it has none, and when it was created. Type in **Search** to find a group by name, and choose a group to open its page. A group's page shows how many devices it holds, its conditions where it has them, and its devices, those that have not checked in among them.

## Make a group by list

On **Groups**, press **Create**, type the group's **Name** and press **Create**. The group's page opens, empty.

Press **Add devices** and type the **Device IDs, one a line**, or drop a file: text with one ID a line, or CSV, where you pick the column. The dialog warns of an ID that has a space in it before you add it. Press **Add**: flags set for the group change on these devices at their next check-in.

To take devices out, choose them with the boxes in the group's list and press **Remove**. The dialog lists the settings they lose at their next check-in. **Export IDs** saves the group's device IDs, one a line, as a file.

## Make a group by match

Create the group as above, and on its page press **Set conditions** in place of adding devices. For each condition, choose a **Field**, a device field or Firmware, a test, and the value, picked from a list where the field has choices:

| Test | Holds when the value |
|---|---|
| is | is that text |
| is not | is other text |
| is one of | is one of these |
| is none of | is none of these |
| starts with | starts with one of these |
| is at least | is a version at or above it |
| is below | is a version below it |
| is in the range | is a version from one to the other, both included |

Press **Add condition** for another, and with more than one choose whether a device meets **all of these** or **any of these**. Press **Save**.

Text is compared exactly, case included. The version tests are only for Firmware and for a field marked as a version when it was defined, and compare number by number, so `1.10` comes after `1.9`. A device with no value for a field meets no condition on it, "is not" and "is none of" included, so "every site but Oslo" takes in no device with no site. With no condition the group holds no devices.

## Groups made from fields

A device field the connector or a plugin sets can make groups by itself: one group for each value, such as `site=oslo`, made at the check-in that first brings that value. A project admin turns it on for the field on [Device fields](device-fields.md#make-groups-from-a-field), with a limit on how many it makes or none.

Such a group's page says which field made it, and its condition can't change. It takes flag settings and percentages as any group does. When no device has its value any more it stays, with its settings, so a device that comes back with the value gets them again.

## Delete a group

On the group's page, press **Delete**. A group that any flag has a setting or percentage for can't be deleted: the dialog names those flags, so you clear their settings for the group first. A group that is a standing exclusion can't be deleted either. Its devices stay. A group a field made is made again at the next check-in that brings its value.

## Keep every flag off for a group

A **standing exclusion** is a group every flag of the project is off for, the flags made later included, such as bench rigs that run test firmware. It comes before every rule that can turn a flag on, so only removing it lets its devices have a flag again. Standing exclusions are on **Standards**, the first page under Govern; adding and removing one needs the project admin level, and the group must exist first.

1. Choose **Standards** in the rail. Its first part is **Standing exclusions**.
2. Press **Add exclusion**, and choose the group under **Group**. Before anything changes, the dialog says how many devices the group holds and how many flags it turns off for them at their next check-in, then what it does to each flag, a flag closed as kept among them.
3. Type **Why** the group is excluded, such as "Bench rigs run test firmware", and press **Add**.

The Standards page lists the exclusion with who added it and when, how many devices it holds, why, and how many open flags it keeps from closing as kept. A decision hook can refuse it, and the dialog then says why. A flag's page lists the project's standing exclusions first in its targeting rules, with how many of the devices that declare it each keeps off, and a device's page names the exclusion that holds it.

While an exclusion holds a device that declares a flag, that flag can't be closed as kept, since the next firmware drops the flag's check and IoF could no longer keep those devices off; it can still be closed as dropped. Letting a device out of the group, by removing it from the list, changing the group's conditions or changing the device's values, needs the project admin level too, and is put to the decision hooks for each flag it turns on.

To end an exclusion, press **Remove** on its row on Standards: the dialog lists what it turns back on, flag by flag, before you confirm.
