# Requirements: freezing a flag pauses its schedule

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-13 |
| Author | Noah Grant |
| Design | [rollout schedules design](../../../design/rollout-schedules.md) |
| Requirements | IOF-213, IOF-269, IOF-272 |

## Decision

Freezing a flag pauses its schedule where it used to stop it. A schedule can't be started or resumed while its flag is frozen, and after an unfreeze it takes no step until someone resumes it. IOF-272 changes and keeps its ID.

## Context

A pause holds the percentage, and devices that newly fall within it still get the flag. A freeze gives it to no other device. An operator who freezes to look into a problem, and finds none, wants to carry on where the schedule was. A stopped schedule has to be written and started again.

## Alternatives

**Freezing stops the schedule.** It lost because unfreezing could not carry on, and it protects nothing that a pause does not: a paused schedule takes no step until a resume.

**One control for both.** It lost because they answer different needs. A pause stops the percentage rising, and a freeze also keeps out devices that join later.
