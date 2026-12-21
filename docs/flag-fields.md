# Flag fields

<!-- group: Operate a fleet -->

Put your own facts on each flag, such as an owner team or a ticket.

A flag field is a name a project admin defines for a fact about flags that IoF does not keep itself, such as `ticket` or `risk`. Each flag then has at most one value for it, text, or one of the field's choices where it has them. Flag fields describe flags and decide nothing about which devices get them; to label devices, use [device fields](device-fields.md).

Add one when every flag should say the same kind of thing, so a person reading a flag's page finds it in the same place on every flag. A [flag template](flag-templates.md) can give each new flag its values.

## Define a flag field

Flag fields are defined in **Project settings**, the last page under Govern, under **Flag fields**, which anyone with a level in the project can read. A project admin presses **Create** there, types the field's **Name**, letters, digits, `-` and `_`, and presses **Create**.

To give the field **Choices**, the values it may take, type each in the box and press **Add choice**. With none, it takes any text. Each flag and each template then offer the choices as a list, and IoF refuses any other value.

## Change or delete one

On **Project settings**, press **Edit** on the field's row to give it choices, change them or take them off: a choice is taken out with its remove button, and an empty list means any text again. A list that leaves out a value a flag or a flag template has already is refused, naming each such value, so change those first.

**Delete** removes the field and its value from every flag.

## Set the flag fields of a flag

As you create a flag, give each field a value under **Flag fields**; one a template gives a value starts with it. Later, on the flag's page, the **Flag fields** section lists each flag field the project has, with the flag's value or No value. Press **Edit**, give each field a value, from its list where it has choices, and press **Save**. A field left empty has no value. Saving replaces all the flag's values, starting from what it has, so the others are kept as they were.

You need what creating a flag needs: a member sets the fields of the flags they own. A flag's values can still change once it is closed. History records each change.
