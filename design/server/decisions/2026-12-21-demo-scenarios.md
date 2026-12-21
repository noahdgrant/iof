# Server: the demo image shows one thing IoF does with each flag, on devices that run it, to people at each access level

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-21 |
| Author | Noah Grant |
| Supersedes | [Server: the demo image, iof-demo, with a fleet of 24 simulated devices](2026-12-19-demo-fleet.md) |
| Design | [server design](../../server.md#configuration), [access levels design](../../roles.md), [rollout schedules design](../../rollout-schedules.md) |
| Requirements | IOF-163, IOF-166 |

## Context

The [demo fleet decision](2026-12-19-demo-fleet.md) gave the image 24 devices that run the Linux sample, whose firmware declares one flag. The other five sample flags never turned on anywhere, so the demo looked broken. It had one person, so it showed neither access levels nor teams, and its plugin was off. This decision keeps what that one chose but the devices' program, the flags, the people, the flag field and the plugin's state, and replaces it.

## Decision

- **What still holds:** the image's name, guide, files and ports; Dex in the image, plain HTTP on loopback, not for production, nothing kept from one start to the next; 24 devices listed once in `samples/demo/devices.txt`, eight in each region, started side by side, with the check-in allowance they need; the device field `region` and the group `eu-west`; set up with the `iof` tool, as an operator would.
- **Each flag shows one thing, and its description says what it shows and what to try.** [The guide](../../../docs/demo.md) lists them. No state is written in: a device that shows a flag confirmed or reverted ran its trial.
- **The devices have a program of their own**, `samples/demo/device`. It is the Linux sample's loop with more flags and its own behaviour in place of the greeting. The sample stays the one-flag program adopters copy; its greeting moved to a file of its own, so that the two share the rest. A flag on the sample alone would not do, and seven more flags in it would bury what it teaches.
- **Two builds of that program.** Firmware 2.1.0 declares `quick-boot` and the rest do not, so a flag that only new firmware has is shown by firmware that has it.
- **A device fails a flag's trial by name, a number of times.** The device list says which, and how many. Three devices on firmware 1.2.0 fail `rapid-sync`: two once, so a retry succeeds, and one always, so a retry fails again.
- **The rollout schedules plugin is on**, with a schedule under way: 25% for 5 minutes, 50% for 30, 75% for 4 hours, then every device. A visitor sees the first step taken within minutes, and one who comes back hours later still finds it part-way.
- **Names that put `new-greeting` first.** The web UI lists flags by name, and the healthy flag should be the first one seen. So the others are named to come after it, and the list's order is left alone.
- **Five people**, listed once in `samples/demo/people.txt`: a system admin, a project admin, a member in each of the teams `firmware` and `radio`, and a viewer, with one password. The start signs each in once, since IoF knows a person only after that, and its log lists them.
- **Each flag is owned by one team alone**, so a member may change their team's flags and is refused the other's. The flag field `owner-team` said the same with no effect, so it is gone, and the flag field is `risk`, low, medium or high.

## Consequences

- A start builds two programs in place of one, signs five people in and waits for the flags to settle on the devices.
- Adding a flag to the demo is a file in `samples/demo/device/flags`, its lines in `start.sh`, a row of the guide and its state in the `demo` check part.
