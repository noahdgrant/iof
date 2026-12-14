# Freezing a flag: keep the devices whose stored set has it on

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-14 |
| Author | Noah Grant |
| Design | [freezing design](../../freezing.md) |
| Requirements | IOF-269, IOF-270, IOF-271, IOF-272, IOF-273, IOF-274, IOF-295 |

## Decision

A freeze keeps the devices whose last stored flag set lists the flag on, with the firmware each last reported within the limits listed there. They are written as rows, one for each device, when the flag is frozen. A freeze is found and written a part of the fleet at a time and takes effect in one last transaction. A flag set that was decided before that and not stored is decided again.

Enabling a disabled flag ends its freeze where it clears the settings, and keeps it where `restore_on_enable` keeps them. Closing a flag ends its freeze.

## Context

The requirements say that each device whose latest flag set from the server has the flag on keeps it, whether or not it has reported it. They do not say what a disabled flag's freeze becomes when it is enabled, or how a set that is being signed is treated.

## Alternatives

**Read the reports.** A device's flag rows are indexed by flag, so this is quick. It lost because a device that was sent the flag and has not reported would lose it.

**Resolve the flag for every device at that moment.** It lost because it gives the flag to devices whose settings turn it on and that have not checked in since, which are new devices.

**Keep the flags of each set in a table as sets are stored.** Freezing would then be one statement. It lost because every check-in that makes a set would write a row for each flag, for a change that is made seldom.

**Freeze in one transaction.** It lost because every check-in waits while the fleet's sets are read.

**Refuse to enable a frozen flag until it is unfrozen.** It lost because unfreezing a disabled flag and then enabling it ends in the same place with one more step.

## Consequences

A freeze takes as long as reading the fleet's sets, and the caller waits for it. It must finish within the server's `request_timeout_seconds`; one that does not leaves the flag unfrozen. Disabling is still the way to stop a flag at once.

A flag set number is used by each freeze, and a check-in under way when a freeze takes effect may have its set signed twice.
