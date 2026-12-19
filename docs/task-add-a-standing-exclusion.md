# Add a standing exclusion

<!-- group: Operate a fleet -->

Keep every flag of the project off for a group of devices, such as bench rigs that run test firmware. A standing exclusion is a group every flag of the project is off for, the flags made later included. This guide adds one in the web UI, from the Flags page to the Standards page, and reads it on a flag's page. The [server design](../design/server.md#standing-exclusions) says how it decides a device's flags.

You need a role in the project that may manage standing exclusions and is limited to no group, and the group, made on the Groups page.

## 1. Open Standards

Sign in. The web UI opens on the Flags page. Choose Standards in the rail.

## 2. Add the exclusion

Press **Add exclusion**, and choose the group under **Group**. Before anything changes, the dialog says how many devices the group holds and how many flags adding it turns off for them at their next check-in, then what it does to each flag, a flag closed as kept among them. Type **Why** the group is excluded, such as "Bench rigs run test firmware", and press **Add**.

The Standards page lists the exclusion with who added it and how many flags it keeps off. A decision hook can refuse it, and the dialog then says why.

## 3. Read it on a flag

Choose Flags in the rail, and choose a flag the group's devices declare to open its page. Its targeting rules say the project's standing exclusions keep it off for the group's devices.

To end the exclusion, press **Remove** on its row on the Standards page: the dialog lists what it turns back on, flag by flag, before you confirm.
