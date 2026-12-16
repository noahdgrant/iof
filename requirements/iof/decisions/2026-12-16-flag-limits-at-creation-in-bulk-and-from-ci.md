# Requirements: limits at creation, narrowing many flags, and flags from a firmware's CI

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-16 |
| Author | Noah Grant |
| Requirements | IOF-368 to IOF-377 |

## Decision

A flag can be given its firmware-version and hardware-revision limits when it is created, with only the permission to create a flag. Given with a template, they narrow the template's limits.

An operator can narrow the limits of many flags in one change, choosing them by every flag, a name pattern, lifecycle state, template, owner or a flag field's value. It is a one-off edit of the flags chosen, and it only narrows. A narrowing that would leave any flag able to run nowhere is refused whole, and so is one by a caller who may not set the limits of every flag it chose.

`iof flag sync` creates the flags a firmware's flag files declare that the project lacks, each off, with its flag file's first comment line as its description, optionally from a template and with a minimum firmware version. It lists the active flags the firmware no longer declares and changes none of them. IoF provides a GitHub Action, a GitLab CI example and a guide that run it from a firmware repository's CI.

IOF-368 to IOF-377 and the user stories S19 and S20 are new.

## Context

Limits keep a flag off firmware or hardware its code does not work on (IOF-76 to IOF-81). Today a flag gets them only after it exists, one flag at a time. A team that wants many flags kept off old firmware edits each, or exports, edits and imports the project. A team that adds a flag to its firmware creates it in IoF by hand: `iof flag check` (IOF-268) fails a firmware's CI on a flag the server lacks, and nothing creates it.

## Narrowing, not adding

A flag's limits are an allow-list: the flag runs on any firmware version or hardware revision they name. Adding a range to a flag's limits widens where it may run, which is rarely what "add a limit to these flags" means. Narrowing keeps each flag's limits and also requires the new ones. It moves devices only toward off, so it needs no decision hook (IOF-224), and a mistake in it turns flags off, never on.

Limits given at creation narrow a template's for the same reason: a project that requires templates (IOF-360) keeps the restrictions its admins chose.

## Creating needs only the permission to create

A new flag has no settings, so it is off for every device, and limits only restrict where it may later run. Asking for the permission to set limits as well would stop a CI key that may only create flags from giving a new flag its minimum firmware, and would protect nothing.

## Sync creates, and never closes

A flag sync creates is off until an operator sets it, so CI can create flags with no person watching. A flag the firmware no longer declares may be kept or dropped (IOF-263), and the choice decides what devices still running older firmware get, so sync lists it and leaves it.

The step for a change request is `iof flag sync --dry-run`, not `iof flag check`: check fails on a flag the server lacks, which a change request that adds a flag always has. The default branch runs sync, then check.

## Alternatives

**Widening or replacing many flags' limits at once.** Widening can turn flags on, so each flag's change would go to decision hooks, and replacing widens some flags while it narrows others. Narrowing covers the case teams have, keeping flags off old firmware, and a flag that needs wider limits is changed on its own.

**A standing project limit**, such as a firmware floor every flag in the project is held to, now and later. It would be a new step in resolving a device's flags and a new thing to show and manage. Templates and limits at creation already give each new flag its limits.

**Letting a narrowing leave a flag able to run nowhere**, off on every device. Off is safe, but a flag that can never run is a mistake an operator should see before it is made, not one found later.

**Narrowing only the chosen flags the caller may change.** A change that quietly does less than asked is worse than one refused with the flags named, as an import is refused whole.

**A minimum firmware version in each flag file.** The firmware developer would write a version into each file by hand and the agent's build would have to accept the line. CI already knows the version it builds, which is the first to declare a new flag.

**Sync closing flags the firmware dropped.** One firmware's folder may not declare every flag of the project, and the outcome of a closed flag changes what older firmware runs. Left to a person.
