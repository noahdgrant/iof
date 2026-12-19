# Freeze a flag from a support case

<!-- group: Get started -->

Stop a flag a support case names from reaching more devices, while the devices that run it keep it. Freezing it keeps it on for the devices that have it and gives it to no other, whatever its settings say, until you unfreeze or disable it. This guide does it in the web UI, from the Flags page to the flag's page and nothing else. The [freezing design](../design/freezing.md) says which devices keep a frozen flag.

You need a role in the project that may freeze flags, and the name of the flag the case names.

## 1. Find the flag

Sign in. The web UI opens on the Flags page. Type the flag's name in **Search**: the list shows only the flags whose name holds it. Choose the flag's name to open its page.

## 2. Read who it is on for

The flag's page opens on its reach: the heading says who the flag is on for, such as "On for 1 group", with the rules that decide it below. Read it before you freeze, so you know which devices keep the flag.

## 3. Freeze it

Press **Freeze**. The dialog says how many devices keep the flag, such as "1 device keeps it", and that no other device gets it while it is frozen. Press **Freeze** in the dialog to confirm.

The flag's page shows it as Frozen beside its name, and its reach says who froze it, such as "Frozen by Ada Admin". The change log records the freeze with how many devices kept the flag.

To give the flag to the devices its settings name again, press **Unfreeze** on its page.
