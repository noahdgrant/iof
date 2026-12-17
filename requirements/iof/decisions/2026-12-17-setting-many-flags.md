# Requirements: giving many flags one setting in one change

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-17 |
| Author | Noah Grant |
| Requirements | IOF-389 to IOF-391 |

## Decision

An operator can give many flags the same setting, for all devices, one group or one device, in one change. The flags are chosen as a narrowing chooses them (IOF-371): every flag, names, a name pattern, lifecycle state, template, owner or a flag field's value. It is one transaction. A chosen flag that is closed refuses the whole change, naming it. An option skips each chosen flag that already has its own setting for the target, and the change names each flag it skipped and that setting.

Each flag's change needs what setting that flag alone needs, and is put to the decision hooks as setting it alone would be, all in one round as an import's changes are. A change that turns no device on asks no hook (IOF-224). One denial refuses the whole change. The change log has one entry that names every flag with its setting before and after, and each flag's webhook event is sent as for a change to it alone.

IOF-389 to IOF-391 and the user story S22 are new.

## Context

Setting one group off on every flag took one `iof flag set` per flag. Narrowing already chooses many flags with one selector, so the same selector is used rather than a new one: an operator who has learnt one learns both.

## Asked flag by flag

Unlike narrowing, a setting can turn devices on: `on` or a raised percentage. Each flag's change is put to the hooks as the `flag.setting_set` question it would be alone, so a hook that holds one flag to a rule holds it here too, and a hook sees nothing it does not already know. A change that only turns devices off asks nothing, which is what most changes to many flags at once are, such as a group set off.

## A closed flag refuses the change

A closed flag takes no setting (IOF-265). Refusing the whole change when one is chosen, naming it, keeps the change from quietly doing less than asked, as narrowing does for a flag that would be left nowhere to run. `"state": "active"` chooses only the flags that take one.

## Skipping a flag with its own setting

The option leaves a flag that already has a setting for the target, whatever its value, as it is. A flag whose team set the group on knowingly keeps it. Without the option every chosen flag gets the setting. Unsetting with the option would change nothing and is refused.

## Alternatives

**Skipping closed flags without a word.** A change that does less than asked is worse than one refused with the flags named.

**Skipping only a flag whose own setting differs from the one given.** A flag with the same setting is unchanged either way, so the option is simpler as it is: any setting of its own is kept.

**A web UI form in the flag list beside narrowing.** Not in this change: the web UI uses it to apply a template change (a later decision), and a form for any setting on any flags is left to the owner to ask for.
