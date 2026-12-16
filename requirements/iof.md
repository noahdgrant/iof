# IoF requirements

| | |
|---|---|
| Kind | Standalone |
| Scope | The MVP, and the transports, ready-made ones included, platforms, Rust support, operator access, distribution, rollout, projects, extension points, fleet scale, plugin sources, looked-up field values, flag limits at creation and in bulk, flags from CI, and converters from other tools that follow it |
| Key | IOF |
| Owner | Noah Grant |
| Google Doc | None yet |
| Related | [Roadmap](../research/2026-11-18-iot-feature-flags-roadmap.md); research [1] [2] |

Approved by Noah Grant from the interviews of 2026-12-01 and 2026-12-04 the decisions of 2026-12-07 to 2026-12-09, and those of 2026-12-12 to 2026-12-14.

## Summary

IoF (Internet of Flags) lets an operator turn new firmware behaviour on and off on IoT devices, through the device server the fleet already uses. The MVP is targeting, signed flag sets, confirm-or-revert on the device, disabling a flag on every device, a change log, an API, a CLI and a Zephyr agent with an LwM2M transport, self-hosted under Apache-2.0. After it come MQTT, BLE, cloud device services and a protocol of the consumer's own; ready-made transports for the cases most adopters have; agents for FreeRTOS, ThreadX, bare metal, ESP-IDF, Linux and NuttX on the same C core; Rust bindings to that core and a Rust client for the API; roles, single sign-on and a web UI for operators; agent skills and a Maven Central release for the people who build with IoF; percentage rollout; projects, so one install serves independent products; ways to extend IoF: sandboxed plugins (rollout schedules among them), webhooks, decision hooks, custom fields and an MCP server; flag templates, from which a project's new flags start; plugin sources: plugins installed from a URL, a repository's release or an index, each signed by a publisher the install admin trusts; and what a large fleet needs to run IoF in production: a server that runs as several copies on PostgreSQL, measured performance, compact flag sets, richer targeting, flag lifecycle and freezing, bulk import, proof on poor links, a stable protocol and published costs on every platform; and limits given to a flag when it is created, the limits of many flags narrowed in one change, the flags a firmware adds created from its repository's CI; and converters from the tools consumers keep their flags in today. Some requirements replace earlier ones, whose rows stay: IOF-188 replaces IOF-119, IOF-233 replaces IOF-68, IOF-241 replaces IOF-201, IOF-291 replaces IOF-23, IOF-288 replaces IOF-100, and IOF-301 replaces IOF-120.

IoF stays feature flags for firmware (Noah Grant, 2026-12-09). Flags for backend services and web apps, flag variants, a flag that never goes on trial and never reverts, and an inverted flag whose on means "disable" are out (IOF-296 to IOF-298).

Everything in this scope is a Must (Noah Grant, 2026-12-01). Automatic health gates, a hosted service and regulated-industry compliance are still planned for later.

## Terms

- **Flag**: an on/off switch for one new behaviour in firmware.
- **Flag set**: the flag states IoF issues to one device.
- **Operator**: the person who creates flags and chooses which devices get them.
- **Firmware developer**: the person who adds the agent to firmware and puts behaviour behind flags.
- **Device server**: the system a fleet's devices already connect to, such as a gateway or an LwM2M server.
- **Integrator**: the person who connects IoF to a fleet's device server.
- **Agent**: the IoF code in the device firmware.
- **Connector**: the code that joins a fleet's device server to IoF.
- **Check-in**: a device making contact with its device server.
- **Server contact**: a successful check-in.
- **On trial**: on, and not yet confirmed by the firmware.
- **Reverted**: turned off by the device itself, from on trial.
- **Live flag**: a flag whose changes take effect at once.
- **Restart flag**: a flag whose changes take effect at the next restart.
- **Report**: what a device sends back to IoF about its firmware and flags.
- **Lookup service**: a service the consumer runs that IoF's lookup plugin asks for a device's field values.
- **Field source**: a plugin that IoF calls during a check-in for a device's field values.
- **Retry**: an operator's instruction to try a reverted flag again.
- **Disabled flag**: a flag an operator has turned off on every device, whatever its settings say. Enabling it ends that, which is not turning it on: the flag's settings, if it has any left, decide who gets it.
- **Closed flag**: a flag whose outcome is recorded: kept or dropped.
- **Flag template**: what a new flag starts with, set by a project's admins.

## User stories

1. S1. As an operator, I want to turn a new behaviour on for the devices I choose, so that I can try it before every device gets it.
2. S2. As an operator, I want to turn a misbehaving behaviour off on every device at once, so that I can limit the damage without a firmware update.
3. S3. As an operator, I want a device to switch off a new behaviour that breaks it, without my help, so that a bad flag doesn't strand a device I can't reach.
4. S4. As an operator, I want to see what each device is actually running, so that I know whether a change took effect.
5. S5. As an operator, I want my devices to accept only my flag changes, so that nobody else can change how they behave.
6. S6. As an operator, I want to know who changed what and when, so that I can trace a problem to a change.
7. S7. As a firmware developer, I want to ship new behaviour switched off and say whether it worked, so that unproven code can go into the field safely.
8. S8. As an integrator, I want to connect IoF to the device server my devices already use, whatever protocol they speak, so that they don't need a second connection.
9. S9. As an operator, I want to run IoF myself with its source open to me, so that my fleet doesn't depend on someone else's service.
10. S10. As an operator, I want one install to serve products that are independent of each other, so that work on one can't reach another.
11. S11. As an operator, I want to extend IoF for a need it doesn't cover, so that I don't have to change IoF itself.
12. S12. As an operator of a large fleet, I want IoF to keep serving when a server copy stops, and to know how much it can serve, so that I can run it in production.
13. S13. As a firmware developer, I want to know what IoF costs on my platform and to see which flags should leave my firmware, so that the flags I ship don't pile up.
14. S14. As an operator moving from another flag tool, I want to bring my flags, groups and settings with me, so that I don't recreate them by hand or roll every flag out again.
15. S15. As an install admin, I want to find a plugin and install it from where it is published, knowing who made it, so that I don't download files by hand or run one that somebody else altered.
16. S16. As a firmware developer, I want the transport my product uses to come with IoF, so that I don't write one before my first flag reaches a device.
17. S17. As an operator, I want IoF to get what I know about a device from where I already keep it, so that I target devices by my own records without copying them.
18. S18. As a project's admin, I want each new flag to start with the restrictions and first settings my product needs, so that no flag is made without them.
19. S19. As a firmware developer, I want a flag I add to my firmware to be created in IoF when my change merges, so that no flag reaches devices unknown to the server and nobody creates it by hand.
20. S20. As an operator, I want to keep many flags off firmware that can't run them in one change, so that I don't edit each flag and miss one.
21. S21. As an operator moving from another flag tool, or from flags kept in my cloud device service, I want IoF to convert what that tool holds and tell me what it couldn't carry, so that I don't write a converter myself or turn a flag on for devices that had it off.

## Must have

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-1 | An operator can create a flag whose only values are on and off. | S1, S7. Noah Grant, 2026-11-30 | API and CLI tests: a flag is created, and any other value is refused |
| IOF-118 | A firmware developer refers to a flag by the name the operator gave it in IoF. | S1, S7. Noah Grant, 2026-12-01 | End-to-end test with matching and mismatched names |
| IOF-119 | Replaced by IOF-188: a flag name is unique within its project, not across the install. | S1, S10. Noah Grant, 2026-12-08 | The checks of IOF-188 |
| IOF-2 | A flag reads off on a device that hasn't applied a valid flag set turning it on. | S3, S7. Noah Grant, 2026-12-01 | Agent tests: a new device, and one given only invalid flag sets, read every flag off |
| IOF-3 | Firmware can read whether each flag it declares is on, with no server contact. | S7 | Agent test with the server disconnected |
| IOF-85 | A firmware developer can make each flag a live flag or a restart flag. | S7. Noah Grant, 2026-12-01: firmware differs, so each consumer decides | Agent tests of both kinds |
| IOF-86 | The agent never restarts a device by itself. | S7. Noah Grant, 2026-12-01: restarting is the consumer's decision | Agent tests that leave a restart flag change waiting |
| IOF-87 | The agent tells firmware when a flag changes, including a change waiting for a restart. | S7. Noah Grant, 2026-12-01 | Agent test of both kinds of flag |
| IOF-106 | A firmware build with a restart flag fails unless it includes a handler for changes waiting on a restart. | S3, S7. Noah Grant, 2026-12-01 | Build tests with and without the handler |
| IOF-107 | The agent gives that handler the reason a change is waiting: change, disable or revert. | S7. Noah Grant, 2026-12-01 | Agent test of each reason |
| IOF-101 | A firmware developer decides when a device sends its reports. | S7. Noah Grant, 2026-12-01: the consumer's decision | Agent test: a ready report is sent only when the firmware's chosen policy sends it |
| IOF-4 | Neither IoF nor its agent sets a fixed maximum number of flags. | S1. Noah Grant, 2026-12-01 | Code review, and the test for IOF-18 |
| IOF-5 | An operator can turn a flag on or off for all devices. | S1. Noah Grant, 2026-12-01 | API and CLI tests |
| IOF-6 | An operator can create a named group and choose the devices in it. | S1. Noah Grant, 2026-12-01 | API and CLI tests |
| IOF-7 | An operator can turn a flag on or off for a group. | S1. Noah Grant, 2026-12-01 | API and CLI tests |
| IOF-8 | An operator can turn a flag on or off for a single device. | S1. Noah Grant, 2026-11-30 | API and CLI tests |
| IOF-94 | An operator can delete a flag made by mistake, which turns it off on each device that receives the next flag set. The web UI and the `iof` tool say first that closing is the way to finish with a flag, and ask for the flag's name before deleting it. Deleting a flag that devices declare now is refused, saying how many and on which firmware versions, until the operator forces it. The name of a flag that any device has ever declared is never used again in its project. | S1. Noah Grant, 2026-12-01. A device may come back with old firmware at any time, and deleting is for mistakes only: Noah Grant, 2026-12-13 | Delete a flag that is on, then let a device check in; delete a declared flag, refused and then forced; create the name of one a device once declared, refused, and of one no device declared, accepted |
| IOF-95 | An operator can remove a device, which deletes its settings and group membership. | S1. Noah Grant, 2026-12-01 | API and CLI tests |
| IOF-96 | A removed device that checks in again appears as a new device. | S1. Noah Grant, 2026-12-01 | Remove a device, then let it check in |
| IOF-97 | A removed device that returns accepts the flag sets IoF issues to it. | S1. Noah Grant, 2026-12-01 | Remove a device holding a flag set, let it return, and change a flag |
| IOF-9 | A device's own setting for a flag overrides its groups' settings and the all-devices setting. | S1. Noah Grant, 2026-12-01 | Resolution tests over every combination |
| IOF-10 | A group's setting for a flag overrides the all-devices setting. | S1 | Resolution tests over every combination |
| IOF-11 | When a device's groups set one flag differently, the device gets off. | S1. Noah Grant, 2026-12-01 | Resolution test with two conflicting groups |
| IOF-12 | A device appears in IoF at its first check-in, with no manual registration. | S1, S8. Noah Grant, 2026-12-01 | End-to-end test with a device IoF has never seen |
| IOF-13 | A flag set carries only flags the device's firmware declares. | S4, S7. Noah Grant, 2026-12-01 | End-to-end test with a flag the firmware lacks |
| IOF-14 | IoF shows a flag the device's firmware doesn't declare as unsupported on that device, never as on. | S4. Noah Grant, 2026-12-01 | Same test as IOF-13, read through the API and CLI |
| IOF-74 | IoF records the firmware version each device reports. | S1, S4. Noah Grant, 2026-12-01 | Read the version through the API and CLI, before and after a firmware update |
| IOF-75 | IoF records the hardware revision each device reports. | S1, S4. Noah Grant, 2026-12-01 | Read the revision through the API and CLI |
| IOF-76 | An operator can limit a flag to chosen firmware versions, given singly or as ranges. | S1. Flags may behave differently across versions in the field (Noah Grant, 2026-12-01) | API and CLI tests with single versions and ranges |
| IOF-77 | An operator can limit a flag to chosen hardware revisions. | S1. Noah Grant, 2026-12-01 | API and CLI tests |
| IOF-98 | Version ranges compare firmware versions of one or more dot-separated numbers, such as `38.30`, `1.2.3` or `1.2.3.4`, number by number from the left, a missing number counting as 0. | S1. Noah Grant, 2026-12-01; versions that are not major.minor.patch, Noah Grant, 2026-12-16 | Resolution and agent tests at and around each end of a range, with versions and ends of two, three and four numbers |
| IOF-99 | A firmware version in any other form can be listed exactly in a flag's limits. | S1. Noah Grant, 2026-12-01 | Resolution test with a free-form version |
| IOF-78 | A flag stays off on a device outside the flag's limits, whatever its all-devices and group settings say. | S1, S3. Noah Grant, 2026-12-01 | Resolution tests inside and outside each limit |
| IOF-79 | A flag stays off on a device outside the flag's limits, even with a single-device setting of on. | S1, S3. Noah Grant, 2026-12-01: the limit says where the code works | Resolution test with a single-device setting outside a limit |
| IOF-80 | A device keeps a flag off when its running firmware version is outside the flag's limits, with no server contact. | S3. An offline device can change firmware before its next check-in | Update and roll back a board's firmware with the server disconnected |
| IOF-81 | IoF shows when a flag is off on a device because the device is outside the flag's limits. | S4 | End-to-end test, read through the API and CLI |
| IOF-15 | After missing one or more changes while offline or asleep, a device applies the current flag set at its next check-in. | S1, S4. Noah Grant, 2026-11-30 | Change a flag three times with the device disconnected; after one check-in it holds the last state |
| IOF-113 | IoF offers a device its latest flag set at each check-in until the device reports holding it or refusing it. | S1, S4. Noah Grant, 2026-12-01 | Drop deliveries and reports for several check-ins |
| IOF-114 | A device that receives the flag set it already holds reports its state again. | S4. Noah Grant, 2026-12-01 | Deliver the same set twice |
| IOF-16 | A device keeps each flag's state across a power cycle, with no server contact. | S3. Last-known-good values [1] | Power cycle with the server disconnected, from each flag state |
| IOF-17 | A device applies a flag set whole or not at all, even if power is lost during delivery. | S3. Noah Grant, 2026-12-01 | Cut power at points through delivery and apply: the device holds the old set or the new one |
| IOF-18 | A device applies a flag set too large for one message. | S1. Follows from IOF-4 | End-to-end test with a set spanning several messages |
| IOF-19 | When nothing about a device's flags has changed, IoF adds no message to its link, apart from subscribing to reports at each registration on LwM2M 1.0. | S8. Metered links (Noah Grant, 2026-11-30); the LwM2M 1.0 exception (Noah Grant, 2026-12-01) | Packet captures over the same idle period, with and without IoF, differ only by that subscription on 1.0, and not at all on 1.1 |
| IOF-20 | For each device and flag, IoF shows the state the device last reported: off, on trial, confirmed or reverted. | S4 | End-to-end test through each state, read through the API and CLI |
| IOF-21 | IoF shows a change as pending on a device until that device reports applying it. | S4 | Change a flag with the device disconnected, then let it check in |
| IOF-126 | An operator can ask a device for a full report. | S4. Noah Grant, 2026-12-01 | Ask for a report from a device with no pending change, then let it check in |
| IOF-111 | A device that refuses a flag set reports why. | S4. Noah Grant, 2026-12-01 | Deliver a badly signed set and one too large to store |
| IOF-112 | IoF shows why a device refused a flag set. | S4. Noah Grant, 2026-12-01 | Same tests as IOF-111, read through the API and CLI |
| IOF-88 | IoF shows a change that is waiting for a device to restart as waiting for a restart. | S4. Noah Grant, 2026-12-01 | End-to-end test with a restart flag, before and after the restart |
| IOF-22 | IoF shows why a device reverted a flag: reset, firmware failure or lost contact. | S4 | End-to-end test of each cause |
| IOF-23 | Replaced by IOF-291: a flag stays on trial until the firmware confirms it, a condition the firmware developer set for it holds, or it turns off. | S3, S7. Noah Grant, 2026-12-09 | The checks of IOF-291 |
| IOF-24 | Firmware can confirm a flag that is on trial, which ends the trial. | S7. Noah Grant, 2026-12-01 | Agent test |
| IOF-25 | After a crash or watchdog reset, every flag on trial that the firmware read as on during the boot that ended in that reset is reverted. | S3. Noah Grant, 2026-12-01 | Force each reset on `native_sim` and a real board, with the record of reads intact: flags read as on revert, others don't |
| IOF-133 | If a device can't tell which flags on trial were read before a crash or watchdog reset, it reverts every flag on trial. | S3. Off is the safe state (Noah Grant, 2026-12-01) | Damage the record of reads, then force each reset |
| IOF-26 | A power loss on its own reverts no flag. | S3. Noah Grant, 2026-12-01 | Cut a board's power with a read flag on trial |
| IOF-27 | A confirmed flag stays on through a crash or watchdog reset. | S3, S7. Noah Grant, 2026-12-01 | Force each reset with a confirmed flag |
| IOF-28 | Firmware can report that a flag on trial failed, which reverts it. | S3, S7. Noah Grant, 2026-12-01: a confirmed flag is turned off by disabling it | Agent test on a flag on trial and on a confirmed flag, which stays on |
| IOF-29 | A firmware update returns every confirmed flag to trial. | S3. Noah Grant, 2026-12-01: new code is unproven | Update a board's firmware with a confirmed flag |
| IOF-30 | A reverted flag stays off on that device until an operator retries it. | S3. Noah Grant, 2026-12-01 | After a revert, change settings and groups, redeliver flag sets, power cycle and update firmware: the flag stays off |
| IOF-116 | An operator can retry a reverted flag on one device. | S1, S3. Noah Grant, 2026-12-01 | Revert a flag, retry it, and the device puts it on trial |
| IOF-117 | An operator can retry a flag, in one action, on every device that reverted it. | S1, S3. Noah Grant, 2026-12-01 | Revert a flag on several devices and retry them together |
| IOF-31 | A firmware build that includes the agent fails unless it states a limit on time without server contact, or states "never". IoF supplies no default. | S3. Noah Grant, 2026-12-01 | Build tests with a limit, with "never" and with neither |
| IOF-32 | When a device goes longer than its limit without server contact, every flag on trial that the firmware has read since it turned on is reverted. | S3. Noah Grant, 2026-12-01 | Agent test with the server disconnected, on read and unread flags |
| IOF-92 | Time a device spends powered off doesn't count toward its limit on time without server contact. | S3. Noah Grant, 2026-12-01 | Power a device off for longer than its limit, then start it |
| IOF-93 | A device's powered-on time without server contact adds up across restarts. | S3. Noah Grant, 2026-12-01 | Restart repeatedly with the server disconnected until the limit passes |
| IOF-33 | A device reverts a flag with no server contact. | S3 | Run the IOF-25 and IOF-28 tests with the server disconnected |
| IOF-34 | An operator can disable a flag in one action, turning it off for every device whatever its group and device settings say. | S2. Noah Grant, 2026-12-01 | Disable a flag that is on through all three kinds of setting |
| IOF-35 | A disabled live flag is off on each device once that device has completed its next check-in. | S2. Noah Grant, 2026-12-01 | End-to-end test with awake and sleeping devices |
| IOF-89 | A disabled restart flag is off from the device's first restart after the check-in that tells it. | S2. Noah Grant, 2026-12-01 | Disable a restart flag, let the device check in, then restart it |
| IOF-105 | A reverted restart flag is off from the device's next restart. | S3. Noah Grant, 2026-12-01 | Revert a restart flag by each cause, then restart |
| IOF-70 | An operator can enable a disabled flag. | S2. Noah Grant, 2026-12-01 | API and CLI tests |
| IOF-71 | By default, an active flag stays off after it is enabled until the operator sets it again. A closed flag keeps its settings. | S2. Noah Grant, 2026-12-01, 2026-12-13 | Enable a flag on a default install: no device turns an active flag on; enable one closed as kept, then reopen it: its settings are as before it was disabled |
| IOF-72 | An operator can configure IoF so that enabling a flag restores the earlier settings. | S2. Noah Grant, 2026-12-01 | With the option set, enable a flag: devices return to their earlier settings |
| IOF-36 | A device applies a flag set only if it was signed with the operator's signing key and hasn't been altered. | S5. Signed flag configuration [1]; Noah Grant, 2026-11-30 | Agent tests with an unsigned set, a wrong key and an altered set |
| IOF-37 | A device refuses a flag set issued for another device. | S5. Noah Grant, 2026-12-01 | Deliver one device's flag set to another |
| IOF-38 | A device refuses a flag set older than the one it has applied. | S5. Downgrade protection [1] | Redeliver an earlier flag set |
| IOF-39 | IoF signs flag sets with a key file the operator supplies. | S5. Noah Grant, 2026-12-01 | Install test with an operator's own key file |
| IOF-134 | IoF can have flag sets signed by a signing service the operator runs, so the key never reaches IoF. | S5. Operators who keep keys in a key service shouldn't have to hand one to IoF (Noah Grant, 2026-12-01) | Install test with a service that holds the key |
| IOF-135 | IoF signs each flag set with the newest key that its signer offers and the device has reported holding. | S5. Noah Grant, 2026-12-01 | A device holding only the older key receives sets signed with it, while a device holding both receives the newer key |
| IOF-136 | A device reports the IDs of the keys its firmware holds, in a full report and when it refuses a signature. | S5. Noah Grant, 2026-12-01 | Agent tests of both reports |
| IOF-90 | A device accepts a flag set signed with either of two signing keys held in its firmware. | S5. Key rotation by firmware update (Noah Grant, 2026-12-01) | Agent tests with each key and a third key |
| IOF-40 | IoF refuses any request without a valid API key, from an operator or a connector. | S5 | API tests with a missing and a wrong key |
| IOF-120 | Replaced by IOF-301: a connector's API key can't change flags, groups, devices, settings or keys, except the device-reported fields of IOF-260. | S5. Noah Grant, 2026-12-09 | The checks of IOF-301 |
| IOF-41 | Each operator has their own API key. | S6. Noah Grant, 2026-12-01 | Two operators' changes are logged under different names |
| IOF-73 | An operator can revoke an API key, after which IoF refuses requests that use it. | S5. Noah Grant, 2026-12-01 | Revoke a key, then call the API with it |
| IOF-42 | IoF records every change to a flag, group or setting, disabling a flag included, with who made it and when. | S6. Noah Grant, 2026-12-01 | Perform each operator action and read its log entry |
| IOF-43 | Every operator action in this doc is available through an API. | S1, S8. Noah Grant, 2026-11-30 | API tests cover each action |
| IOF-44 | Every operator action in this doc is available through a CLI. | S1. Noah Grant, 2026-11-30 | CLI tests cover each action |
| IOF-45 | A device gets its flags through its existing device server, with no added connection or server registration. | S8. Noah Grant, 2026-11-30 | Compare the device's server accounts and a packet capture with and without IoF |
| IOF-46 | An integrator can connect a device server by writing a connector against a published interface, with no change to IoF. | S8. Noah Grant, 2026-12-01 | A second test connector, written from the documentation alone, passes the connector tests |
| IOF-47 | IoF includes a working connector for an open-source LwM2M server. | S8. Without one, the MVP reaches no device | End-to-end test: a flag change reaches a device through that server |
| IOF-82 | Connecting devices over a protocol other than LwM2M needs no change to the IoF server or the connector interface. | S8. Noah Grant, 2026-12-01 | A test connector for a non-LwM2M protocol passes the connector tests against an unchanged server |
| IOF-83 | Using the agent over a protocol other than LwM2M needs no change to the agent's core. | S7, S8. Noah Grant, 2026-12-01 | The agent's tests pass over a test transport, in a build without LwM2M |
| IOF-84 | The agent includes an LwM2M transport that uses the application's existing LwM2M client. | S7, S8. LwM2M comes first (Noah Grant, 2026-11-30) | End-to-end test on `native_sim` |
| IOF-121 | The IoF platform, its server and CLI, is written in Rust. | Noah Grant, 2026-12-01 | Code review |
| IOF-122 | The Zephyr agent, its LwM2M transport included, is written in C. | S7. Noah Grant, 2026-12-01 | Code review, and a C application on `native_sim` uses every agent function |
| IOF-127 | The agent core builds and passes its tests without Zephyr. | S7. Ports to other platforms reuse the core, with no coupling to Zephyr (Noah Grant, 2026-12-01) | CI builds and tests the core on a Linux computer with no Zephyr present, and fails if the core's source uses a Zephyr header, symbol or build option |
| IOF-128 | A firmware developer can replace the test that decides whether a restart was a crash. | S7. Chips and products differ (Noah Grant, 2026-12-01) | Agent test with a replacement test |
| IOF-129 | A firmware developer sets how often powered-on time without server contact is saved. | S7. The flash wear is the consumer's to weigh (Noah Grant, 2026-12-01) | Build with two intervals and compare flash writes |
| IOF-130 | A firmware build fails if its save interval isn't shorter than its limit on time without server contact. | S3. Noah Grant, 2026-12-01 | Build tests either side of the limit |
| IOF-131 | A firmware build fails if code refers to a flag it hasn't declared. | S7. Noah Grant, 2026-12-01 | Build test with a mistyped flag |
| IOF-132 | A flag reads off before the firmware has started the agent. | S3, S7. Noah Grant, 2026-12-01 | Agent test reading a flag that is on, before startup |
| IOF-123 | The LwM2M transport works with an application built for LwM2M 1.0 or 1.1. | S7, S8. The version is the consumer's choice (Noah Grant, 2026-12-01) | End-to-end test on each version |
| IOF-102 | A firmware developer chooses the LwM2M object ID the agent uses. | S7, S8. Noah Grant, 2026-12-01 | Build and test with two different IDs |
| IOF-103 | The included LwM2M connector can be configured with the object ID a device uses. | S8. Follows from IOF-102 | End-to-end test with two different IDs |
| IOF-108 | The IoF server works with devices on every released protocol version. | S7. Noah Grant, 2026-12-01: devices run old agent code for years | Run each earlier release's agent against the current server |
| IOF-109 | An agent applies a flag set that carries additions it doesn't know. | S7. Noah Grant, 2026-12-01 | Deliver a set with unknown fields |
| IOF-110 | A connector written for an earlier release of the connector interface works with a newer server. | S8. Noah Grant, 2026-12-01 | Run each earlier release's connector tests against the current server |
| IOF-48 | The agent builds into an application on Zephyr 4.3. | S7. Noah Grant, 2026-12-01 | CI build |
| IOF-49 | The agent's tests pass on Zephyr's `native_sim` in CI. | S7. Noah Grant, 2026-11-30 | CI run |
| IOF-50 | The agent's tests pass on at least one real Zephyr board. | S7. Noah Grant, 2026-12-01 | Test run on the board |
| IOF-51 | A firmware developer sets how much flash the agent uses to store flags. | S7. The budget is the consumer's decision (Noah Grant, 2026-12-01) | Build with two settings and compare flash use |
| IOF-52 | A firmware developer sets how much RAM the agent uses to hold flags. | S7. The budget is the consumer's decision (Noah Grant, 2026-12-01) | Build with two settings and compare RAM use |
| IOF-100 | Replaced by IOF-288: IoF publishes the agent's costs on every platform it supports, not flash and RAM on one. | S7, S13. Noah Grant, 2026-12-09 | The checks of IOF-288 |
| IOF-53 | With 100 devices, a change for all devices reaches each one at its next check-in. | S1. Noah Grant, 2026-11-30 | Load test with 100 simulated devices |
| IOF-54 | IoF sets no maximum number of devices. | S1. Noah Grant, 2026-12-01 | Code review |
| IOF-55 | IoF's server, CLI and agent are licensed under Apache-2.0. | S9. Noah Grant, 2026-12-01 | Licence file, and a licence check over dependencies |
| IOF-56 | An operator can run IoF on their own infrastructure, using no service run by IoF's author. | S9. Noah Grant, 2026-11-30 | Install on a clean machine from the documentation |

### Transports

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-62 | The agent includes an MQTT transport that uses the application's existing Zephyr MQTT client. | S7, S8. Noah Grant, 2026-12-04 | End-to-end test on `native_sim`: a flag change reaches the device through a broker and a connector, and its report returns |
| IOF-137 | The MQTT transport works with an application built for MQTT 3.1.1 or MQTT 5. | S7, S8. The version is the one the application speaks (Noah Grant, 2026-12-04) | End-to-end test on each version |
| IOF-138 | A firmware developer sets the MQTT topic names the agent uses. IoF sets no default topic. | S7, S8. Noah Grant, 2026-12-04 | Build and test with two sets of topic names, and a build test with none |
| IOF-139 | IoF includes a connector for AWS IoT Device Shadow. | S8. Noah Grant, 2026-12-04 | The connector passes the connector tests against a local stand-in for the service |
| IOF-140 | IoF includes a connector for Azure IoT Hub device twins. | S8. Noah Grant, 2026-12-04 | The connector passes the connector tests against a local stand-in for the service |
| IOF-141 | No test of IoF uses a real fleet on a cloud device service. | S8. Noah Grant, 2026-12-04 | Code review of the tests and the CI configuration |
| IOF-142 | A device reaches IoF over BLE through a Linux gateway that uses BlueZ. | S8. Every kind of gateway, to reach as many devices as possible (Noah Grant, 2026-12-04) | End-to-end test: a flag change reaches a BLE device through the gateway, and its report returns |
| IOF-143 | A device reaches IoF over BLE through a gateway running Zephyr. | S8. Noah Grant, 2026-12-04 | End-to-end test as for IOF-142, through the Zephyr gateway |
| IOF-144 | A device reaches IoF over BLE through a phone. | S8. Noah Grant, 2026-12-04 | End-to-end test as for IOF-142, through the phone |
| IOF-145 | IoF includes a guide to carrying flag sets and reports over a protocol of the consumer's own. | S7, S8. Noah Grant, 2026-12-04 | The worked example of IOF-146 follows the guide |
| IOF-146 | IoF includes a worked example of a protocol of the consumer's own over a serial link, with its agent transport and its connector. | S7, S8. Noah Grant, 2026-12-04 | The example's connector passes the connector tests, and an agent on the serial link applies a flag set and reports it |

### Ready-made transports

A "ready-made" transport is one a firmware developer wires to their client or port and does not write.

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-323 | Each ready-made transport of IOF-324 to IOF-332 ships in its platform's port, not only in a sample, and works with IoF's connector for its protocol with no change to the connector, the server or what the agent core does. It sets no default for a value that depends on the product, MQTT topic names included. | S8, S16. Noah Grant, 2026-12-13: the common cases are already done for an adopter | Each transport's tests run against its connector where that can run; a build test with a setting left unset; code review |
| IOF-324 | On ESP-IDF, the agent includes an MQTT transport that uses the application's esp-mqtt client. | S16. Noah Grant, 2026-12-13 | End-to-end test on QEMU: a flag change reaches the device through a broker and the MQTT connector, and its report returns |
| IOF-325 | On FreeRTOS, the agent includes an MQTT transport that takes the application's MQTT client, whatever library it is, through functions the firmware supplies. | S16. Noah Grant, 2026-12-13 | End-to-end test on FreeRTOS's POSIX port, as for IOF-324 |
| IOF-326 | On ThreadX, the agent includes an MQTT transport that takes the application's MQTT client as IOF-325 says. | S16. Noah Grant, 2026-12-13 | End-to-end test on ThreadX's Linux port, as for IOF-324 |
| IOF-327 | On bare metal, the agent includes an MQTT transport that takes the application's MQTT client as IOF-325 says. | S16. Noah Grant, 2026-12-13 | End-to-end test of a main loop on Linux, as for IOF-324 |
| IOF-328 | Rust firmware on Embassy has an MQTT transport that takes the application's MQTT client through calls the firmware makes. | S16. Noah Grant, 2026-12-13 | End-to-end test on a computer, as for IOF-324, and a sample that builds for a board |
| IOF-329 | On ESP-IDF, the agent includes a BLE transport on NimBLE, through which a device reaches IoF by any gateway of IOF-142 to IOF-144. | S16. Noah Grant, 2026-12-13 | Tests of the transport with no radio, a sample that builds, and a board run through a gateway by a person |
| IOF-330 | Rust firmware on Embassy has a BLE transport on TrouBLE that does the same, with any radio controller TrouBLE takes. | S16. Noah Grant, 2026-12-13 | As for IOF-329 |
| IOF-331 | On Linux and NuttX, the agent includes a serial transport on a port the firmware has opened. | S16. Noah Grant, 2026-12-13 | End-to-end test with the serial connector on Linux and NuttX's simulator |
| IOF-332 | On ThreadX, the agent includes a serial transport on a UART the firmware drives. | S16. Noah Grant, 2026-12-13 | End-to-end test with the serial connector on ThreadX's Linux port |
| IOF-333 | No ready-made transport needs an MQTT client or a BLE stack that is not open source, under a licence an Apache-2.0 project can ship against. The radio controller a chip's maker supplies is outside this. | S9, S16. Noah Grant, 2026-12-13 | Code review of each dependency's licence, and the licence each transport's design names |
| IOF-334 | Each ready-made transport is tested in CI with no board, has a sample that uses it, and is named in its platform's guide and the `iof-firmware` skill. No document claims a board run that was not made. | S16. Noah Grant, 2026-12-13 | CI runs the tests and builds the samples; review of the guides and the skill |

### Platforms

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-60 | The agent runs on FreeRTOS. | S7. Noah Grant, 2026-12-04 | The agent's tests pass in a FreeRTOS build |
| IOF-147 | The agent runs on ThreadX. | S7. Noah Grant, 2026-12-04 | The agent's tests pass in a ThreadX build |
| IOF-148 | The agent runs on bare metal, with no operating system. | S7. Noah Grant, 2026-12-04 | The agent's tests pass in a build with no operating system |
| IOF-149 | On FreeRTOS, ThreadX and bare metal, a firmware developer ports the agent to a chip by filling in one C platform struct: storage, retained memory, reset cause, watchdog and signature check. | S7. Noah Grant, 2026-12-04 | Code review, and the worked example of IOF-150 fills in only that struct |
| IOF-150 | IoF includes a worked example of that platform struct on the STM32L476, using ST's HAL. | S7. Noah Grant, 2026-12-04 | The example builds, and the agent's tests pass on that chip |
| IOF-61 | The agent runs under ESP-IDF on any ESP32. | S7. Noah Grant, 2026-12-04. The test board is not chosen yet | The agent's tests pass on an ESP32 board under ESP-IDF |
| IOF-151 | The agent runs on Linux. | S7. Embedded Linux devices and gateways (Noah Grant, 2026-12-04) | The agent's tests pass on Linux |
| IOF-152 | The agent runs on NuttX. | S7. Noah Grant, 2026-12-04 | The agent's tests pass in a NuttX build |
| IOF-153 | On Linux and NuttX, a process that dies abnormally, a kernel panic and a watchdog reset each revert the flags read on trial, as IOF-25 does after a crash. | S3. Noah Grant, 2026-12-04 | Force each on Linux and NuttX with a read flag on trial |
| IOF-154 | On Linux and NuttX, a clean shutdown or restart reverts no flag, and neither does a power cut (IOF-26). | S3. Noah Grant, 2026-12-04 | Shut down cleanly, restart cleanly and cut power, each with a read flag on trial |
| IOF-155 | Every agent port is written in C on the agent core. | S7. The core stays C (Noah Grant, 2026-12-04) | Code review |

### Rust

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-156 | Firmware written in Rust can use the agent core through Rust bindings to it. | S7. The core stays C and Rust gets bindings to it (Noah Grant, 2026-12-04) | A Rust test program uses every core function through the bindings |
| IOF-157 | IoF includes a Rust client crate that covers every action in its API. | S1, S8. Noah Grant, 2026-12-04 | The crate's tests call each action against a running server |

### Operators

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-68 | Replaced by IOF-233: a person has one role in each project, not one in the install. | S5, S10. Noah Grant, 2026-12-08 | The checks of IOF-233 |
| IOF-158 | The viewer role is built in and has the permissions to read devices and the change log. It changes nothing, apart from revoking its own API key (IOF-160). | S5. Noah Grant, 2026-12-07 | API tests call every change with a viewer's key: each is refused except revoking its own key |
| IOF-159 | The operator role is built in and has the viewer's permissions and those to create, close and delete a flag, set its limits, set it for a group, a device or every device, disable and enable it, retry it and manage its owners, to manage groups, and to remove a device and ask it for a report. | S1, S5. Noah Grant, 2026-12-07 | API tests of each of those actions with an operator's key, and of its refusal of the others |
| IOF-160 | The admin role is built in, is held in a project, and has every permission within that project, those to manage its API keys, its people's roles and groups, its roles and its teams included. It has no permission over the install (IOF-239): a project's admin can't create a key or role that reaches beyond the project, or make anyone an install admin. Built-in roles can't be edited or deleted. Anyone can revoke their own API key, with no permission. This narrows IOF-72 to install admins, and IOF-73 to install admins and, for a project's keys, callers with the permission to manage them, except that anyone can revoke their own key. | S5, S10. Noah Grant, 2026-12-07 and 2026-12-08. Whoever holds a leaked key can revoke it without waiting for an admin | API tests of each of those actions with each role, of editing and deleting a built-in role, and of each role revoking its own key and another's; a project's admin is refused each action of IOF-239 and any key or role that reaches another project |
| IOF-161 | Any key or person can be limited to chosen device groups, whatever its role. A limited caller sees only those groups' devices and changes a flag's setting only for those groups. It retries a flag (IOF-117) and removes a device (IOF-95) only on those devices. Even with the permission, it is refused what reaches beyond its groups: the setting for all devices (IOF-5), disabling and enabling a flag (IOF-34, IOF-70), deleting a flag (IOF-94), setting a flag's firmware-version and hardware-revision limits (IOF-76, IOF-77), creating a group or changing which devices a group holds (IOF-6), reading the change log, and managing a flag's owners, roles or teams. | S5. A team changes only its own devices, and can't widen its own reach; a flag's limits override every setting on every device (IOF-78, IOF-79), so they reach past any group. Noah Grant, 2026-12-07 | API tests with a limited caller and an unlimited one, on devices inside and outside its groups, of each of those actions |
| IOF-162 | A refused request says what it needed: the permission, the group, or ownership of the flag. | S5. Noah Grant, 2026-12-07 | API tests of a refusal for each reason |
| IOF-163 | People sign in to IoF's web UI with OIDC single sign-on. | S5, S6. Noah Grant, 2026-12-04 | Sign in through a test OIDC provider; the change log names the person for each change they make |
| IOF-164 | A person's role and limits (IOF-161, IOF-173) are set in IoF or mapped from the identity provider's groups, and a mapping can name any role. | S5. Noah Grant, 2026-12-07 | Sign in with each way of setting them |
| IOF-165 | Scripts and connectors keep using API keys. | S8. Noah Grant, 2026-12-04 | API tests with a key on a server that has single sign-on set up |
| IOF-171 | A role is a named set of permissions, one for each kind of action: reading devices, reading the change log, creating a flag, deleting it, closing and reopening it, setting its limits, setting it for a group or a device, setting it for every device, disabling and enabling it, retrying it, managing its owners, managing groups, removing a device, asking a device for a report, and managing the project's keys, its people's roles and groups, its roles and its teams, and managing its flag templates (IOF-359). No role's permission manages the install (IOF-239). | S5. Noah Grant, 2026-12-07 | API tests give a role each permission alone: it is allowed that action and no other |
| IOF-172 | A caller with the permission to manage roles makes, edits and deletes custom roles. An edit applies at once to every key, person and identity-provider mapping that uses the role, and the change log records it. A role in use by any of them can't be deleted, and the refusal says how many of each use it. | S5, S6. Noah Grant, 2026-12-07 | API tests of each, with a key that holds the role during an edit and a deletion |
| IOF-173 | Any key or person can be limited to the flags it owns. It then changes only those: their settings, limits, retries, disabling, enabling, closing, deletion and owners. It still reads every flag and its settings, and the devices its groups reach. It can create a flag. | S5, S7. A firmware developer rolls out only their own flags. Noah Grant, 2026-12-07 | API tests of each change on a flag it owns and one it does not, and of what it reads |
| IOF-174 | The limit to device groups (IOF-161) and the limit to owned flags (IOF-173) combine: a change needs both to allow it. | S5. Noah Grant, 2026-12-07 | API tests of a caller with both limits |
| IOF-175 | Nobody gives out what they do not hold: a caller gives a key or person only a role whose permissions it holds itself, and puts only permissions it holds into a role. | S5. Noah Grant, 2026-12-07 | API tests of each refusal |
| IOF-176 | A flag's owners are people, keys and teams. A caller with the permission to manage owners adds and removes them on flags it may change. | S5, S7. Noah Grant, 2026-12-07 | API tests of adding and removing each kind of owner |
| IOF-177 | Whoever creates a flag becomes its owner. A flag may have no owners, and then only callers allowed every flag change it; a flag made before owners existed has none. A revoked owner stays listed and can't act. | S5, S6. Noah Grant, 2026-12-07 | API tests of a new flag, a flag with no owners and a revoked owner |
| IOF-178 | IoF keeps teams, whose members are people and keys. A caller with the permission to manage teams makes, renames and deletes them and sets their members. Every member of an owner team counts as an owner. A team can't be deleted while it is a flag's only owner. The change log records the person or key who acted, not the team. | S5, S6. Noah Grant, 2026-12-07 | API tests of each team action, of a change by a member of an owner team, and of deleting a team that owns a flag |
| IOF-179 | A team can be linked to an identity-provider group. Linked people join or leave the team at each sign-in, and others can still be added by hand. | S5. Noah Grant, 2026-12-07 | Sign in with and without the linked group |
| IOF-59 | An operator can perform every operator action in this doc through a web UI. | S1, S4. Noah Grant, 2026-12-04 | Web UI tests cover each action |
| IOF-166 | The web UI is an application that runs in the browser, built with IoF and served by `iof-server`. Running IoF needs no Node.js, and the web UI loads nothing from any other host. | S9. Noah Grant, 2026-12-04; a single-page application in place of pages the server renders, Noah Grant, 2026-12-12 | The server image and release binaries run with no Node.js installed; browser tests of every page fail on a request to any host but the server and the sign-in provider |

### Distribution

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-167 | IoF includes Agent Skills for operators, firmware developers and integrators, as plain `SKILL.md` folders with no plugin packaging. | S1, S7, S8. Noah Grant, 2026-12-04 | Each skill's evals run in CI |
| IOF-168 | Each release publishes the Leshan connector to Maven Central under the group ID `io.github.noahdgrant`. | S8. Noah Grant, 2026-12-04 | The release workflow publishes it, and the artifact for that release resolves from Maven Central |

### Percentage rollout

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-57 | An operator can turn a flag on for a percentage of a target: all devices, or a group. A percentage is a setting beside on and off. For all devices it comes to on or off for each device. A group's percentage turns the flag on for the members it takes in, and sets nothing beside the device's other groups for the others: another group's on turns the flag on for them, and another group's off still turns it off (IOF-11). A device whose groups set the flag and turn it on for none is off, whatever the setting for all devices. | S1. Noah Grant, 2026-12-08; a device a group's percentage does not take in is left to its other groups, so that rings work, Noah Grant, 2026-12-16 | API and CLI tests on all devices and on a group; resolution tests with a percentage at each level, and of a device in a group at on and a group at a percentage that does not take it in |
| IOF-180 | A stable hash of the device's ID and the flag's name decides which devices a percentage takes in, so each flag picks a different slice. | S1. Noah Grant, 2026-12-08 | Resolution tests: the same devices are in after a server restart, and two flags at one percentage take in different devices |
| IOF-181 | Raising a percentage keeps in every device that was already in. | S1. Noah Grant, 2026-12-08 | Resolution tests that raise a percentage in steps |
| IOF-182 | Lowering a percentage turns the flag off on the devices that drop out. | S1, S2. Noah Grant, 2026-12-08 | End-to-end test: lower a percentage, and a device that drops out turns the flag off at its next check-in |
| IOF-183 | IoF decides which devices are in when it builds each device's signed flag set. A device only ever sees on or off, and neither the agent nor the protocol changes for percentages. | S1, S7. Old agent code stays in the field. Noah Grant, 2026-12-08 | An agent of an earlier release takes part in a percentage rollout; the protocol definition and test vectors are unchanged by it |
| IOF-184 | Setting a percentage needs the same permission as setting the flag for that target (IOF-171), with the same limits to groups and owned flags (IOF-161, IOF-173 to IOF-179). | S5. Noah Grant, 2026-12-08 | API tests with each permission and limit, allowed and refused |
| IOF-185 | The change log records each change to a percentage, with who made it and when. | S6. Noah Grant, 2026-12-08 | Set, raise, lower and remove a percentage, and read the log entries |

### Projects

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-186 | An install admin creates projects, and nobody else can. | S5, S10. Noah Grant, 2026-12-08 | API tests with an install admin, and with an admin of one project who is not an install admin |
| IOF-187 | Each flag, device, group, setting, connector key and webhook belongs to one project, as does the change log entry of a change in that project, and nothing done in one project reaches another: "all devices" and a disabled flag mean all devices of that project. | S2, S10. Noah Grant, 2026-12-08 | Tests with two projects: every action and read in one leaves the other unchanged and unseen, disabling a flag and an all-devices setting included |
| IOF-188 | A flag name is unique within its project, so two projects can each have a flag of the same name. This replaces IOF-119. | S1, S10. Noah Grant, 2026-12-08 | API and CLI tests: a used name is refused in the same project and accepted in another |
| IOF-189 | A device ID is unique within its project. | S10. Noah Grant, 2026-12-08 | Two projects each hold a device with the same ID, with separate settings and reports |
| IOF-190 | Each signing key belongs to exactly one project, and projects never share one, so a key of one project can't sign a flag set that a device of another project accepts. The default project keeps the install's existing key. | S5, S10. Noah Grant, 2026-12-08 | Giving a project another's key is refused; a device refuses a flag set signed with another project's key, one issued for the same device ID there included; after an upgrade the default project signs with the key the install had |
| IOF-191 | An install has a default project, and an install with no other project works as one without projects does. | S9, S10. Noah Grant, 2026-12-08 | The API, CLI and end-to-end tests of earlier releases pass without naming a project |
| IOF-192 | Upgrading an install moves its existing data into the default project. | S9. Noah Grant, 2026-12-08 | Upgrade a data file from the previous release and read everything back from the default project |
| IOF-193 | A person's role and groups apply per project, so someone can operate one product and not another. | S5, S10. Noah Grant, 2026-12-08 | API tests of a person with a different role and groups in each of two projects, and none in a third |
| IOF-194 | Projects are used from the API, the `iof` tool and the web UI. | S10. Noah Grant, 2026-12-08 | API, CLI and web UI tests of creating a project and working in it |
| IOF-231 | The install owns people, install admin keys and installed plugins. A project owns its operator and connector keys, each person's role and groups in it, its custom roles and teams, its webhooks and decision hooks, and which plugins it is granted. An install admin has the admin role in every project. | S5, S10. Noah Grant, 2026-12-08 | API tests with two projects: what one owns is unseen and unusable from the other; an install admin acts in a project just created |
| IOF-239 | An install admin manages the install: people, install admin keys, projects, plugins (installing them, turning them on and off, and granting them) and IoF's settings, the option of IOF-72 among them. An install admin is the holder of an install admin key, or a person an install admin has made one. Nobody else can do any of these, a project's admin (IOF-160) included. | S5, S10. Noah Grant, 2026-12-08 | API tests of each with an install admin, by key and by person, and its refusal to a project's admin |
| IOF-232 | The changes of IOF-239 are recorded in an install-level change log, with who made them and when. Only install admins read it. | S6, S10. Noah Grant, 2026-12-08 | Make each such change, such as creating a project and installing a plugin, and read its entry in that log; a project's admin is refused the log |
| IOF-233 | Each operator's API key and each person signed in to IoF has one role per project: a person has at most one in each project, an operator's key has one in its project, and an install admin key has the admin role in every project. A role is a named set of permissions (IOF-171). A connector's API key has no role and keeps to IOF-301. This replaces IOF-68. | S5, S10. Noah Grant, 2026-12-08 | API tests call every action with each built-in role and with custom roles, and each is allowed or refused; a person is allowed in one project what they are refused in another; a connector's key is refused on every action a role gates |

### Plugins

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-196 | IoF is extended by plugins that the server runs in a sandbox, as WebAssembly components on a published, versioned plugin interface, so a plugin can be written in any language that builds to a component. | S11. Noah Grant, 2026-12-08 | Plugins written in two languages, from the published interface alone, load and run |
| IOF-197 | The core stays small: an optional feature that can be a plugin is built as one. | S11. Noah Grant, 2026-12-08 | Code review |
| IOF-198 | An install admin installs a plugin by giving the server its file, from the configuration file, the `iof` tool or the web UI. Installing is an install admin action. | S9, S11. Noah Grant, 2026-12-08 | Install a plugin each of the three ways; the API refuses anyone who is not an install admin |
| IOF-199 | An install admin can turn a plugin on or off from the configuration file, the `iof` tool or the web UI, and doing so is an install admin action. Turning it off stops it and leaves IoF working. | S11. Noah Grant, 2026-12-08 | Turn a running plugin off and on each of the three ways, with check-ins continuing; the API refuses anyone who is not an install admin |
| IOF-200 | A plugin gets only what an install admin grants it: the projects it acts in, a role and limits like a key's, the events it receives, its own storage, a clock and timers, and outbound network access to named hosts. Granting is an install admin action. A plugin has no other access to the machine. | S5, S11. Noah Grant, 2026-12-08 | A test plugin tries each kind of access without its grant and is refused, then with it; granting by anyone who is not an install admin is refused |
| IOF-234 | A plugin's grant never exceeds what whoever grants it may do: the bound of IOF-175 holds for plugin grants. | S5, S11. Noah Grant, 2026-12-08 | API tests: a grant of anything the granting caller does not hold is refused |
| IOF-201 | Replaced by IOF-241: a plugin declares the memory and time it needs, and the install admin may override and cap them, instead of giving numbers at each install. | S9, S11. Noah Grant, 2026-12-09 | The checks of IOF-241 |
| IOF-202 | A plugin that fails, hangs or passes its limits is stopped and shown as failed, and IoF goes on serving check-ins. | S4, S11. Noah Grant, 2026-12-08 | Test plugins that crash, loop and exhaust memory, with check-ins running |
| IOF-203 | A plugin's failure never makes a change of its own, so it never turns a flag on. Allowing an operator's change under the rule the operator set for a decision hook (IOF-206) is not the plugin turning a flag on. | S3, S11. Off is the safe state. Noah Grant, 2026-12-08 | Fail a plugin at each point where it acts or decides: it makes no change, and a change it is or would have been asked about follows the rule of IOF-206 |
| IOF-204 | The change log records what a plugin changes under the plugin's name. | S6, S11. Noah Grant, 2026-12-08 | A test plugin makes each kind of change it can, and the log entries are read |
| IOF-205 | A plugin's changes go through decision hooks like any other change. | S5, S11. Noah Grant, 2026-12-08 | A decision hook denies a plugin's change, which does not take effect |
| IOF-206 | A plugin can act as a decision hook. While it has failed or been stopped for its limits (IOF-202), the operator-set rule for that hook, allow or deny, as for an HTTP service (IOF-223), applies to every change it is or would have been asked about, until it runs again. IoF sets no default. A hook plugin that an install admin turns off is no longer a hook, the same as a removed HTTP service, and the change log records that. | S5, S11. Noah Grant, 2026-12-08 | A test plugin allows one change and denies another; registration without a rule is refused; under each rule, a plugin that fails on a change, and changes made while it stays stopped; turn it off, and later changes are not held to its rule and the log shows it |
| IOF-207 | A plugin can describe its settings and its status, and the web UI and the `iof` tool show them, so a plugin needs no separate page. | S4, S11. Noah Grant, 2026-12-08 | CLI and web UI tests with a plugin that describes both |
| IOF-208 | IoF ships first-party plugins with the server, and they are off until an install admin turns them on. | S9, S11. Noah Grant, 2026-12-08 | A new install and an upgraded one run no plugin |
| IOF-241 | A plugin declares its name, the memory one call needs and the time one call needs, in a form the server reads before it runs the component, and a component that declares none of them is refused, with a message that says how to declare. An install admin installs it with no name and no numbers: it is installed under the name it declares and held to what it declares, shown as such in the `iof` tool and the web UI. An install admin may install it under another name instead, such as a second copy with other grants or settings, in the configuration file, the `iof` tool or the web UI. Installing a plugin under a name already installed is refused, and the refusal names the plugin there and suggests another name. An install admin may give a limit in place of a declared one, in the configuration file, the `iof` tool or the web UI, and may change it later. An install admin may set a maximum memory and call time for any plugin in the server's settings, an install admin action that the install change log records. IoF sets no maximum. A plugin whose declared need or given limit passes a maximum is refused at install, and the refusal names the limit and both values. A decision hook's call time stays under the server's request timeout (IOF-206). The `iof` tool and the web UI show each plugin's peak memory and slowest recent call beside its limits, and a plugin stopped for a limit (IOF-202) says which limit and by how much. This replaces IOF-201. | S9, S11. Only a plugin's author knows what it needs, and an install admin who can't tell has to guess. A wrong limit is not unsafe: too low stops the plugin (IOF-202), which changes nothing (IOF-203), and too high is bounded by a maximum. Noah Grant, 2026-12-09 | Install a plugin each of the three ways with no name and no numbers, under another name, and with a limit given; a name already installed is refused with a suggestion of another; a component that declares no name or no needs is refused; an install over a maximum is refused with both values, and a change of the maximum is in the install's change log; a hook plugin is refused over the request timeout; peak memory and slowest call are shown after calls; a plugin stopped for memory and one stopped for time each say which limit and by how much |

### Rollout schedules

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-209 | Rollout schedules are a first-party plugin shipped with `iof-server`, off until an install admin turns it on. | S1, S11. Noah Grant, 2026-12-08 | With the plugin off, no schedule runs; turned on, one does |
| IOF-210 | An operator can give a percentage rollout a schedule: ordered steps, each a percentage and a wait. | S1. Noah Grant, 2026-12-08 | API, CLI and web UI tests of a schedule with several steps |
| IOF-211 | A schedule moves to its next step only after the step's wait, and only once an operator-set share of the step's devices have confirmed the flag. | S1, S3. Noah Grant, 2026-12-08 | Tests with a simulated clock: the wait alone and the share alone each move nothing |
| IOF-212 | An operator can set a revert limit on a schedule, and the schedule pauses when reverts among the step's devices pass it. IoF sets no default limit, and a schedule with no limit never pauses itself on reverts. This is a narrow rule of the schedule plugin, not the health gates of IOF-58. | S1, S3. Noah Grant, 2026-12-08 | Tests at and past a limit, and with no limit and every device reverting |
| IOF-213 | An operator can pause, resume and stop a schedule. | S1. Noah Grant, 2026-12-08 | API, CLI and web UI tests of each |
| IOF-214 | Disabling a flag stops its schedule. | S2. Noah Grant, 2026-12-08 | Disable a flag partway through its schedule: no later step runs, after it is enabled too |
| IOF-215 | Each step a schedule takes is an ordinary percentage change, recorded under the plugin's name and put through decision hooks as IOF-221 and IOF-224 say. | S5, S6. Noah Grant, 2026-12-08 | Read the log entry for a step, and deny a step that raises the percentage with a decision hook |
| IOF-235 | Any change to a scheduled flag that the schedule did not make pauses the schedule, whether an operator, any key, another plugin or the MCP server made it, and only an explicit resume continues it. A schedule never undoes a rollback. | S2, S3. Noah Grant, 2026-12-08 | Partway through a schedule with a simulated clock, set the flag off, lower its percentage and change its setting, by a person, a key, another plugin and the MCP server: no later step runs until a resume |
| IOF-236 | Managing a schedule needs the same permission as setting the flag it changes, with the same limits (IOF-184). | S5. Noah Grant, 2026-12-08 | API tests of each schedule action with each permission and limit, allowed and refused |

### Webhooks

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-216 | A project's admins can register webhook endpoints and choose the events each one receives: flag changes, disabling and enabling included, plugin events such as schedule steps and pauses, and device reports such as confirmed, reverted and refused. Only a project's admins manage its webhooks (IOF-240), and an endpoint receives only that project's events. | S4, S6, S11. Noah Grant, 2026-12-08 | A test receiver gets the events its endpoint chose, from its project and no other; API tests refuse callers who are not the project's admins |
| IOF-217 | IoF signs each webhook delivery with a secret per endpoint. | S5, S11. Noah Grant, 2026-12-08 | A receiver verifies each delivery with its endpoint's secret and not with another's |
| IOF-218 | Each webhook event has an ID, so a receiver can drop duplicates. | S11. Noah Grant, 2026-12-08 | A redelivered event carries the same ID, and two events carry different ones |
| IOF-219 | IoF retries a failed webhook delivery with backoff. | S11. Noah Grant, 2026-12-08 | A receiver that fails and then recovers, with a simulated clock |
| IOF-220 | IoF shows each webhook endpoint's recent deliveries and failures. | S4, S11. Noah Grant, 2026-12-08 | API, CLI and web UI tests after a delivery that succeeds and one that fails |

### Decision hooks

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-221 | A project's admins can register and manage decision hooks (IOF-240): HTTP services that IoF asks to allow or deny a change to what devices run before it takes effect. Apart from the changes of IOF-224, these are settings (removing one included), percentages, enabling a flag, limits, schedule starts and steps, and anything else done to a flag that can turn it on. Changes to access (keys, people, roles, groups' membership and projects) and to the decision hooks themselves are never sent to them. | S5, S11. Noah Grant, 2026-12-08 | A test service is asked about each kind of change to what devices run before it takes effect; with a hook that denies everything, each change to access and to the hooks takes effect and the hook receives none of them; API tests refuse callers who are not the project's admins |
| IOF-222 | A denial refuses the change, and IoF shows and records the service's reason. | S4, S6. Noah Grant, 2026-12-08 | Deny each kind of change, then read the refusal and the record |
| IOF-223 | Each decision hook has an operator-set timeout and an operator-set rule for when the service doesn't answer: allow or deny. IoF sets no default for either. | S5, S9. Noah Grant, 2026-12-08 | Registration without either is refused; a silent service under each rule |
| IOF-224 | A change that can only move devices toward off is never sent to a decision hook, and takes effect without one: disabling a flag, setting a flag off, lowering a percentage, pausing or stopping a schedule, closing a flag as dropped, reopening one closed as kept, and deleting a flag. | S2, S3. Off is the safe state. Noah Grant, 2026-12-08 and 2026-12-13 | With a hook that denies everything, and with one that never answers, each of those takes effect and the hook receives none of them |

### Custom fields

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-225 | Devices and flags carry custom key–value fields, set through the API, the `iof` tool and the web UI, and shown in all three. | S4, S11. Noah Grant, 2026-12-08 | API, CLI and web UI tests set and read fields on a device and a flag |
| IOF-226 | An operator can target a flag setting or a percentage at the devices whose fields match, as a group defined by its fields. | S1, S11. Noah Grant, 2026-12-08 | Change a device's fields so that it joins and leaves such a group, and read its flags |
| IOF-237 | A project's admins manage its custom field definitions. | S5, S11. Noah Grant, 2026-12-08 | API tests with a project's admin and with each other built-in role |
| IOF-240 | Managing a project's webhooks, their recent deliveries (IOF-220) included, its decision hooks and its custom field definitions needs a role in that project that is not limited to groups. A group-limited admin can do none of these, so IOF-161 holds. | S5. Noah Grant, 2026-12-08 | API tests with a group-limited admin: creating, reading, changing and removing each is refused |
| IOF-238 | A caller limited to groups can't set custom field values on devices, because fields decide which devices a field-defined group holds. Only callers not limited to groups can. | S5. Noah Grant, 2026-12-08 | API tests with a limited caller, on devices inside and outside its groups, and with an unlimited one |

### MCP server

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-227 | IoF includes an MCP server that offers its API's actions as tools to AI agents. | S11. Noah Grant, 2026-12-08 | An MCP client calls a tool for each API action |
| IOF-228 | The MCP server authenticates with an API key and applies that key's role and limits. | S5. Noah Grant, 2026-12-08 | Tool calls with no key, a wrong key and keys of differing roles and limits |
| IOF-229 | Every change the MCP server makes goes in the change log. | S6. Noah Grant, 2026-12-08 | Make each change through a tool and read its log entry |

### Web UI for these features

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-230 | Every operator action that the features from percentage rollout to the MCP server add can be done in the web UI, as IOF-59 requires, including installing, turning on and off, configuring and watching plugins. | S1, S4, S11. Noah Grant, 2026-12-08 | Web UI tests cover each action |

### A faster web UI

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-318 | An operator can search, filter and sort the flags, devices, groups, people, keys and change log, and read each a page at a time, through the API, the `iof` tool and the web UI. The web UI loads only the page it shows, however large the fleet. A caller that asks for no page gets the whole list. | S4, S6, S12. Noah Grant, 2026-12-12. A list that loads whole stops working as a fleet grows | API, CLI and web UI tests search, filter, sort and page each list; with a fleet from the load harness (IOF-248), a page of the web UI asks for no more than one page of a list |
| IOF-319 | For each flag, the web UI and the API show how many devices it is on for, how many report it on trial, confirmed and reverted, why they reverted it, and how many it is on for that have not yet reported it. The web UI keeps what it shows up to date without the person reloading. | S3, S4. Noah Grant, 2026-12-12 | Tests with devices in each state read each count; a device's report changes an open page |
| IOF-320 | The API can say how many devices a change to a flag reaches, without making it, and the web UI shows that before a person confirms the change. | S1, S2. Noah Grant, 2026-12-12 | API tests of each change to a flag, which leave the flag and the change log as they were; web UI tests read the count before confirming |
| IOF-321 | A person can reach every page of the web UI and make every change with the keyboard alone, and can find any flag, device, group or page by typing part of its name. | S1, S2. Noah Grant, 2026-12-12 | Web UI tests drive each change and the search with no pointer |
| IOF-322 | The web UI meets WCAG 2.2 level AA in its light and dark themes. | S1. Noah Grant, 2026-12-12 | Automated accessibility checks of every page in both themes, and a person's review of what they can't check |

### Scale

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-242 | IoF can store its data in PostgreSQL, as well as in SQLite, which stays the default for a one-program install. The operator chooses in the configuration file. | S9, S12. Noah Grant, 2026-12-09 | The server's tests run against SQLite and against PostgreSQL, and give the same results |
| IOF-243 | Several copies of `iof-server` can run against one PostgreSQL database, behind any load balancer, and any copy serves any request. No state is held in one copy only. | S12. Noah Grant, 2026-12-09 | Three copies behind a test load balancer: a device checks in with each in turn and gets the same flag set, and an operator's change through one is seen through another |
| IOF-244 | Timers, plugin schedules, webhook deliveries and the change log each have one owner among the running copies at a time. When the owner stops, another copy takes over, and nothing is lost or done twice. | S11, S12. Noah Grant, 2026-12-09 | Three copies; stop each in turn during check-ins, disabling a flag and a schedule step: every check-in is answered, the disabled flag goes off on every device once, the step is taken once, and no webhook delivery or log entry is lost or doubled |
| IOF-245 | Any copy can sign a flag set, so disabling a flag never waits on one signer. The operator chooses where the signing key lives, behind one interface: a key file on every copy, or a key service outside the server that every copy asks (IOF-39, IOF-134). IoF sets no default. | S5, S9, S12. Noah Grant, 2026-12-09: the operator chooses, and IoF sets no default | With each choice, three copies each sign a set and a device accepts all of them; stop the copy that signed last and disable a flag: another signs it; a copy with no choice made refuses to start, and the operator's install settings state the choice for the whole install, so a copy joining a shared database with no choice refuses to join |
| IOF-246 | An operator can move an install from SQLite to PostgreSQL with one command, and nothing in the install changes: flags, devices, groups, settings, people, keys, plugins, change logs and signing keys. | S9, S12. Noah Grant, 2026-12-09 | Move an install that has every kind of data, and read it all back through the API |
| IOF-247 | An operator can back up a PostgreSQL install and restore it. | S9, S12. Noah Grant, 2026-12-09 | Back up, change the install, restore, and read back the backed-up state |

### Measured performance

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-248 | IoF includes a load harness: a fake connector that simulates a fleet of the size and check-in pattern the operator gives, against a running server. The operator gives the number of devices, the number of flags, the check-in interval, the share of devices whose flags change, and the share that reconnect after a long gap. | S12. Noah Grant, 2026-12-09 | Run the harness against a test server with two different fleets and read each fleet's size and pattern in its results |
| IOF-249 | The harness measures check-ins per second, check-in latency (median, 99th and 99.9th percentile), the time from disabling a flag to the last device's set, and the server's CPU, memory and database size. | S12. Noah Grant, 2026-12-09 | A small scenario in `scripts/check.sh` runs the harness and checks that each measure is present |
| IOF-250 | Each release publishes the harness's results for a fixed scenario on a fixed runner, in its release notes beside the footprint table (IOF-288): for one copy on SQLite, and for several copies on PostgreSQL. | S12, S13. Noah Grant, 2026-12-09 | A test of how the release workflow adds the results to the release notes; the notes of a release carry both |
| IOF-251 | IoF states no capacity or latency figure in its docs or posts that the harness has not measured, and names the release it measured it on. This does not set a maximum (IOF-54). | S12. Noah Grant, 2026-12-09 | `scripts/check.sh docs` fails on a capacity or latency figure in `docs/` or the blog that is not tied to a result file the harness published (IOF-249) for the release the text names |

### Flag identifiers

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-252 | A flag set carries each flag as a stable identifier, a 32-bit hash of the flag's name computed at build time, in place of the name. The server keeps the name, and a firmware developer still refers to a flag by its name (IOF-118). | S1, S7. Names on the wire take more bytes than a constrained link wants, and identifiers the server hands out would tie a firmware build to one server and to the flag existing first. Noah Grant, 2026-12-09 | The protocol definition and the shared test vectors carry identifiers, and the Rust and C codecs pass them; an end-to-end test applies a set that carries them |
| IOF-253 | The firmware build and the server each refuse two flag names in one project whose identifiers collide, and say which two. Two projects may hold the same identifier (IOF-188). | S7. Noah Grant, 2026-12-09: the build and the server refuse | Build tests with a colliding pair, and API and CLI tests: the second flag is refused naming the first; two projects each create a flag with a colliding name |
| IOF-254 | A device matches the records it keeps by identifier, so they still match after a firmware update that reorders the flags. | S3, S7. Noah Grant, 2026-12-09 | Agent test: a device holding flags on trial and confirmed is updated to a build with the flags in another order, and each keeps its state |
| IOF-255 | Each release publishes a flag set's size in bytes for a range of flag counts, in the release notes. | S13. Noah Grant, 2026-12-09 | A test of how the release notes carry the sizes; the notes of a release carry them |

### Targeting by fields

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-256 | A condition on a field in a group defined by fields (IOF-226) can be: equals, not equal, in a list, or not in a list. | S1, S11. Noah Grant, 2026-12-09 | API, CLI, web UI and MCP tests of each condition |
| IOF-257 | A group defined by fields has one or more conditions and matches when all of them hold or when any holds, as the operator chooses. | S1, S11. Noah Grant, 2026-12-09 | Tests of a group with both choices, on devices that meet all, some and none of the conditions |
| IOF-258 | A condition can compare versions, with at least, below and a range, on a device's firmware version and on any field the operator marks as a version. A version is one or more dot-separated numbers, compared number by number from the left with a missing number counting as 0, and may carry a pre-release and build metadata as in SemVer 2.0.0, ordered as SemVer orders them; so every semantic version keeps its semantic version order. A value in any other form never matches a version condition. This is separate from the limits of IOF-76 and IOF-98. | S1, S11. Noah Grant, 2026-12-09; versions that are not major.minor.patch, Noah Grant, 2026-12-16 | Tests at and around each end of a range, with two, three and four numbers, a missing number, pre-releases, a free-form version, and a field that is not marked as a version |
| IOF-259 | A device that has no value for a field matches no condition on it, a condition of not equal and one of not in a list included. | S1, S3. A group that means "every site but one" must not take in a device that reported no site. Noah Grant, 2026-12-09 | Tests of each condition on a device with no value |
| IOF-385 | A condition on a field in a group defined by fields can be that its value starts with one of a list of prefixes. A prefix is compared as text, case included, and no character in it stands for others. | S1, S11. Structured IDs, such as a database family, a serial batch or a vehicle identification number's manufacturer code, are the start of a value. Noah Grant, 2026-12-16 | API, CLI, web UI and MCP tests with one prefix and several, a value equal to a prefix, a prefix holding `_` or `%`, a value in another case, and a device with no value |

### Fields a device reports

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-260 | A device's report can carry field values. The server accepts one only for a field an operator has defined as reported by devices, and only through an authenticated connector. An earlier agent, which reports none, keeps working (IOF-108). | S4, S11. Noah Grant, 2026-12-09 | Tests: a value is accepted from a connector's key; refused for a field no operator defined, for a field an operator sets, and with no key or a wrong one; an earlier agent's report is accepted |
| IOF-261 | An operator can't set the value of a field defined as reported by devices, and a device can't set that of an operator-set field. IoF shows where each value came from, an operator or a device, and when. A connector's key can make this change and that of IOF-348 to a device's fields, and no other; IOF-301 refuses it every other. | S5, S11. Noah Grant, 2026-12-09 | Tests: an operator's attempt and a device's attempt are each refused; the source and time are read through the API, CLI and web UI; a connector's key is refused every other change |
| IOF-262 | A field defined as reported by devices can be matched like any other, versions included (IOF-226, IOF-256 to IOF-259), and the web UI, `iof` and API show the field and its value on the device. | S1, S4, S11. Noah Grant, 2026-12-09 | A device reports a value, joins a field-defined group, and gets the flag on at its next check-in |

### Field values at a check-in

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-348 | A connector's check-in can carry field values for its device, which IoF takes only for fields defined as set by the connector. That check-in's flag set follows them. A check-in without them keeps the values the device has. Neither the agent nor the device messages change. | S1, S8, S17. The gateway that calls IoF often knows what the device does not. Noah Grant, 2026-12-14 | A connector sends a value, and that check-in's set follows it; a check-in with none keeps it; an agent of an earlier release |
| IOF-349 | Only a connector's key sets the values of a field defined as set by the connector: an operator, a device and an import can't. IoF shows where each value came from and when, and matches it like any other (IOF-226, IOF-256 to IOF-259). | S5, S17. Noah Grant, 2026-12-14 | Each other way of setting one is refused; the value puts a device in a group |
| IOF-350 | Each connector IoF includes gives the integrator a place to supply a device's field values, and sends none until they do. | S8, S16, S17. Noah Grant, 2026-12-14 | A test of each connector with and without them |
| IOF-343 | A device field can be marked as one that must be known, and the operator says whether it is for each field a connector or a field source sets, with no default. A device with no value for such a field that a group's conditions use gets off a flag that the group sets off, or to a percentage under 100%. The device's own setting (IOF-9) and a flag closed as kept (IOF-265) still decide for it. | S3, S17. Off is the safe state: a device that may be excluded is excluded. Noah Grant, 2026-12-14 | With a flag on for all devices and off for a group, a new device with no value gets off; a field of a connector defined without the choice is refused |

### Groups made from field values

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-363 | A project's admin can mark a device field that a connector or a field source sets as one that makes groups, when it is defined or later, and can take the mark off. A field operators set or devices report can't carry it. | S1, S17. A device can't make groups by reporting values, and an operator makes their own groups. Noah Grant, 2026-12-15 | API, CLI, web UI and MCP tests mark a field at its definition and later and take the mark off; each other kind of field is refused |
| IOF-364 | When a check-in brings a value of a marked field that no group is named for, IoF makes the group named `field=value`, defined by the field equal to that value, and that check-in's flag set follows it. A value that can't be a group's name, and a name that a group IoF did not make already has, make no group, and the server logs each. The change log records each group IoF makes, naming the field. | S1, S17. A new site's devices form a group of their own as they check in. Noah Grant, 2026-12-15 | Check-ins with a new value, with a taken name and with a value that can't be a name; the change log entry |
| IOF-365 | When marking a field, the admin may give how many groups it may make. With none there is no limit, and IoF sets no default. Once that many are made, a new value makes no group and the server logs it, and the groups already made stay. A made group holds every device with its value. | S9, S17. The consumer decides. Noah Grant, 2026-12-15 | Check-ins past the limit, with no limit, and after a made group is removed |
| IOF-366 | A group IoF made shows the field that made it and takes flag settings like any group, and its condition can't be changed. When no device has its value it stays, with its settings, and counts toward the limit until removed. A removed one is made again at the next check-in with its value. Taking the mark off leaves the field's groups as ordinary groups defined by fields. | S1, S3. A device that comes back gets its group's settings again. Noah Grant, 2026-12-15 | An emptied group keeps its settings; a removed one comes back; a change to its condition is refused; after the mark is taken off its condition changes |
| IOF-367 | An operator who may manage groups, and is not limited to groups, can remove a group. It is refused while a flag has a setting or percentage for the group, or a key or person is limited to it. The change log records it. | S1, S6. Noah Grant, 2026-12-15 | API, CLI, web UI and MCP tests remove a group, and are refused for each thing that names one and for a caller limited to groups |

### Field values from a plugin

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-337 | A project can take device field values from one plugin, its field source, which IoF calls at a check-in. An install admin grants it, and the plugin interface lets anyone write one. The consumer names the fields. A project without one works as before. | S11, S17. What else matters about a device, and where it is kept, differs between consumers. Noah Grant, 2026-12-14 | Projects with and without a field source; a test plugin written from the published interface; a second grant for a project is refused |
| IOF-338 | A device field can be defined as set by a plugin. Only the project's field source sets its values: an operator, a device, a connector and an import can't. IoF shows where each value came from and when, and matches it like any other (IOF-226, IOF-256 to IOF-259). | S17, S5. Noah Grant, 2026-12-14 | Each other way of setting one is refused; a supplied value puts a device in a group |
| IOF-339 | The flag set of a check-in follows what the field source supplies at it. The lookup plugin asks the consumer's service about a device when it has had no answer, or its answer is older than the operator allows, or a field has been defined since, or its firmware version or hardware revision has changed, or a caller has said it changed. | S1, S17. A new device is known at its first check-in. Noah Grant, 2026-12-14 | Check-ins that meet each reason and none |
| IOF-340 | A caller can tell the lookup plugin that chosen devices, or every device, changed, so that each is asked about at its next check-in. | S1, S17. Noah Grant, 2026-12-14 | Change a device's answer, say it changed, and check it in |
| IOF-341 | The operator sets how long a check-in waits for the field source and how many calls run at once, and for the lookup plugin how long a request may take, how long an answer stays good and how long to wait after no answer. IoF sets no default. | S9, S17. Noah Grant, 2026-12-14 | A grant or set-up without any one of them does not ask; tests at each |
| IOF-342 | When the field source gives no answer, in time or at all, or is off or failed, the check-in still succeeds and the device keeps the values it has. A check-in's wait running out does not stop the plugin; IOF-202 still does for a fault or a passed limit. | S3, S17. Noah Grant, 2026-12-14 | Stop the service, hold the plugin past the wait and crash it: check-ins succeed and known devices keep their flags |
| IOF-351 | IoF sends an event, to webhooks and plugins that chose it, when a device checks in for the first time. | S4, S11. Noah Grant, 2026-12-14 | A new device's check-in sends one and its next none |
| IOF-352 | A first-party lookup plugin, shipped with IoF and off until an install admin turns it on, is a field source that asks an HTTP service the consumer runs about each device. | S11, S17. Noah Grant, 2026-12-14 | With the plugin off, no service is asked; on, a new device's set follows the service |
| IOF-344 | The lookup plugin signs each request with a secret the install admin gives, so that the service can tell it came from that IoF. | S5. Noah Grant, 2026-12-14 | The service verifies each request and refuses one that is changed |
| IOF-345 | Only an install admin installs, grants and sets up the lookup plugin (IOF-239). Trying it and saying that devices changed need the permission to manage groups, and are refused to a caller limited to groups and to a connector's key (IOF-301). | S5, S6. It decides which devices a group holds (IOF-238). Noah Grant, 2026-12-14 | API tests with each role and limit |
| IOF-346 | A caller can have the lookup plugin ask the service about one device and see what IoF would take from the answer, changing nothing. | S17. Noah Grant, 2026-12-14 | A try with a good, a bad and a silent service |
| IOF-347 | The lookup plugin's actions are available through the API, the `iof` tool, the web UI and the MCP server, as IOF-43, IOF-44, IOF-59 and IOF-227 require. | S1, S17. Noah Grant, 2026-12-14 | API, CLI, web UI and MCP tests cover each action |

### Flag lifecycle

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-263 | A flag is active or closed, and a closed flag records its outcome: kept or dropped. A new flag is active. Kept means the behaviour stays in the firmware without the flag, and dropped means it comes out; either way the flag should leave the firmware. A rollout and being disabled say what devices get and apply alongside. | S13. Noah Grant, 2026-12-13 | API, CLI, web UI and MCP tests of an active flag and one closed each way |
| IOF-264 | An operator can close an active flag as kept or dropped, and can reopen a closed one. Closing is not refused because devices have not confirmed the flag. The change log records each closing and reopening with who made it and when. Both take the permission to close a flag (IOF-171), and closing as kept and reopening also take the permission to set a flag for every device, with the limits that go with them (IOF-161, IOF-173). A closing or reopening that can turn a device on is sent to decision hooks (IOF-221). | S6, S13. Noah Grant, 2026-12-13 | Tests of every move, allowed and refused; a group-limited caller and a caller of a flag it does not own are each refused; a hook is asked about closing as kept and reopening a dropped flag, and not about the other two; the log entries are read |
| IOF-265 | A device that declares a flag closed as kept gets it on, and one closed as dropped off, whatever its settings. Disabling a flag, a revert (IOF-30) and the flag's limits (IOF-78, IOF-79) still turn a flag closed as kept off. A closed flag takes no setting and no freeze, and closing stops its schedule. Reopening returns the flag to its settings. A closed flag's name is not used for another flag. | S3, S13. Noah Grant, 2026-12-13 | Close a flag that is partly rolled out each way, then let a device that had it, one that did not and one that reverted it check in; disable one closed as kept; a setting is refused with the reason; its schedule has stopped; reopen it and read each device's result |
| IOF-266 | Before a flag is closed or reopened, the web UI, the `iof` tool and the API say how many devices it turns on or off, how many reverted it, report it on trial or are on for it and have not reported it, and how many declare it on each firmware version. Before a flag is closed as kept they also say that firmware without the flag runs the behaviour with no automatic revert, on devices that reverted it too. These are warnings: none of them refuses the change. | S3, S13. Noah Grant, 2026-12-13: closing before every device confirms is the consumer's choice | Read each count through the API, CLI and web UI for a flag with a device in each state, then close it |
| IOF-267 | IoF reports stale flags: flags by age in each state, by the share of devices that have them on, and by the firmware versions that still declare them. The operator sets what counts as stale, and IoF sets no default. A caller sees only what its groups' devices have (IOF-161). | S13. Noah Grant, 2026-12-09: the operator sets what is stale | Tests of the report with each measure, with no definition set, and with a group-limited caller |
| IOF-268 | `iof flag check` compares the flag files of a firmware's folder with the server's flags and exits non-zero for a flag the firmware declares that the server does not have, and names it. It warns of each declared flag that is closed, naming its outcome, and `--strict` makes that exit non-zero too. It is for a firmware repository's CI. | S7, S13. Noah Grant, 2026-12-13 | Run it against a sample folder with an active flag, one closed each way and an unknown one: it fails on the unknown, warns of the closed ones, and with `--strict` fails on them too |

### Freezing a flag

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-269 | An operator can freeze a flag. Each device whose latest flag set from the server has the flag on keeps it, whether or not that device has reported it, and every other device gets it off, devices that join a group or fall into a percentage later included. | S2. Disabling a flag takes the flag from everyone, and pausing a schedule still lets the current percentage reach new devices. Noah Grant, 2026-12-09 | A flag on for a group and a percentage: freeze it, then add a device to the group, raise the percentage and add a field-matching device: no new device gets it, and the devices that had it keep it, including one that had not reported |
| IOF-270 | A frozen flag's set of devices is stored, not recomputed from groups or percentages. It survives a restart and a change of server copy, and removing a device removes it from the set (IOF-95). A device outside the flag's limits (IOF-78, IOF-79) or that reverted it (IOF-30) still has it off. A setting changed while the flag is frozen takes effect when it is unfrozen, and no change to a setting adds a device to the set or takes one from it. | S2, S3. Noah Grant, 2026-12-09 | Freeze, restart the server and change groups and percentages: the same devices hold it; remove a device and read the set; a device outside a limit and one that reverted it stay off |
| IOF-271 | An operator can unfreeze a flag, which returns it to the flag's settings. Disabling a flag (IOF-34) still takes a frozen flag from every device. | S2. Noah Grant, 2026-12-09 | Unfreeze and read each device's result; disable a frozen flag and every device turns it off |
| IOF-272 | Freezing a flag pauses its schedule (IOF-213), which can't be started or resumed while the flag is frozen, and the change log records who froze and unfroze it and when. | S2, S6. Noah Grant, 2026-12-09, 2026-12-13 | Freeze a flag partway through a schedule: no later step runs, and a resume is refused; unfreeze it: no step runs until the schedule is resumed; read the log entries |
| IOF-273 | Freezing moves devices toward off only, so it is never sent to a decision hook and takes effect without one, as IOF-224 says of the changes it lists. Unfreezing is sent to them (IOF-221). | S2, S3, S5. Off is the safe state. Noah Grant, 2026-12-09 | With a hook that denies everything, and with one that never answers, a freeze takes effect and the hook receives none of it; an unfreeze is sent to it, and a denial leaves the flag frozen |
| IOF-274 | Freezing needs the permission to disable a flag, and unfreezing the permission to set it for every device (IOF-171). Both are refused to a caller limited to groups and, for a flag it does not own, to one limited to owned flags (IOF-161, IOF-173). | S5. A freeze fixes devices outside any group, so it reaches beyond a group as disabling a flag does. Noah Grant, 2026-12-09 | API tests of each with each permission and limit, allowed and refused |

### Import and export

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-275 | IoF has a documented import format, with a schema, that carries the current state of a project: flags with their names and lifecycle states, groups with device lists or field matches and the field that made each made group, settings, percentages, field definitions with whether each makes groups, field values, flag templates and whether the project requires one. | S14. Current state only. Noah Grant, 2026-12-09, 2026-12-15, decisions | The documentation and the schema are checked against a sample file, and the tests use the sample |
| IOF-276 | `iof import <file>` and an API route apply an import in one transaction. `--dry-run` prints what would change and changes nothing. A file with an error is refused whole, naming the line of the first error. An import creates what the file names and changes what exists to match it, and removes nothing. A lifecycle state in the file closes or reopens a flag as IOF-264 does, and `--dry-run` shows what IOF-266 warns of. | S14. Noah Grant, 2026-12-09 | Tests: an import; a dry run that changes nothing; a file with an error in the middle, which changes nothing and names its line; a file that closes a flag a device still declares, dry run with its warnings and then applied; a file that reopens a closed flag |
| IOF-277 | An import is allowed only to a caller that is not limited to groups or to owned flags and that holds the permission for every kind of change the file makes (IOF-171). A change in it that can turn a flag on goes to decision hooks like any other (IOF-221), and a denial refuses the whole import. The change log records the import as one entry, with who made it and when, and meets IOF-42 with that entry. | S5, S6, S14. Noah Grant, 2026-12-09: one entry per import | API tests with each permission and limit; a hook that denies one change refuses the whole file; one log entry is read after an import of many changes |
| IOF-278 | `iof export` and an API route write a project's current state in the import format, so an import can be checked by a round trip. | S14. Noah Grant, 2026-12-09 | Export an install, import the file into a new project, and export again: the two files are the same |

### Poor links

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-279 | Over a link that delays, reorders, duplicates and drops messages for long spans, to devices that sleep between check-ins, a device ends on the flag set IoF last issued to it. | S4, S8. Noah Grant, 2026-12-09 | End-to-end tests over a simulated link of each fault and of all at once, in `scripts/check.sh` and CI |
| IOF-280 | Reports that arrive late, out of order or twice neither corrupt what IoF shows for a device nor add entries to the change log, and a check-in with no change writes nothing to the change log. A late copy of a device's first report may add its key IDs to those IoF has for the device. A late copy of a refusal for a signature, from before the device's keys changed, may put the old key IDs back and show a set as refused. A report with no take number, as an agent of an earlier release sends, may be applied although it is the older of two takes under one sequence number, when it arrives last; IoF still leaves a reverted flag off (IOF-30). | S4, S6. Noah Grant, 2026-12-09 | The same tests, comparing the device's shown state and the change log before and after each fault |
| IOF-281 | IoF asks a device for a full report only when there is a real gap in its reports, and not when a report is late, out of order or repeated, apart from a full report numbered 0, which a device that lost its store also sends. | S4, S8. Metered links (IOF-19). Noah Grant, 2026-12-09 | The same tests, counting the requests for a full report |
| IOF-282 | The docs say what the protocol guarantees on such a link, and what it does not. | S8. Noah Grant, 2026-12-09 | Docs check: the guarantees are stated beside the tests that show them |

### Stable interfaces

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-283 | IoF publishes a written compatibility policy for the device protocol (the definition in `protocol/iof.cddl`), the connector interface and the plugin interface (its WIT), saying what 1.0 promises each and how a breaking change would be made. It takes effect after the protocol changes of IOF-252 to IOF-254, IOF-260 and IOF-294. | S7, S8, S11. Noah Grant, 2026-12-09: these three are the 1.0 promise | The policy is in `docs/` and linked from the README, and a docs check finds it |
| IOF-284 | The operator API and the `iof` tool are versioned separately from them, and a change that removes or alters what a caller uses is announced as a deprecation before it is made. The policy says so. | S1, S8. Noah Grant, 2026-12-09 | The policy is read for that statement, and a docs check finds the deprecation notes the policy names |
| IOF-285 | IoF publishes a threat model that covers signing, key rotation (IOF-90), replay and anti-rollback, including the known gap that a factory-reset device accepts any validly signed set for its ID. | S5. Noah Grant, 2026-12-09 | The threat model is in `docs/` and linked from the README; each of its topics has a section |
| IOF-286 | IoF publishes a list of what an outside security reviewer should check, ready to hand over. | S5. The review itself is done by a person outside the project, whom the owner arranges. Noah Grant, 2026-12-09 | The list is in `docs/` and names the threat model's parts and the code each concerns |
| IOF-287 | Each known gap in the threat model is tracked as an issue. | S5. Noah Grant, 2026-12-09 | A docs check finds a reference to its issue in each gap's entry |

### Cost on every platform

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-288 | Each release publishes the agent's flash and RAM use on each platform the agent supports: Zephyr, NuttX, FreeRTOS, ThreadX, ESP-IDF, bare metal and Linux, with the build each was measured on. This replaces IOF-100. | S7, S13. A consumer needs the figures to set a budget [1]. Noah Grant, 2026-12-09 | A test checks the table in the release notes for every platform; the notes of a release carry it |
| IOF-289 | Each release publishes, for each of those platforms, the time to check a flag set's signature, on a board or emulator the table names. | S7, S13. Noah Grant, 2026-12-09 | The same test; each row names its board or emulator |
| IOF-290 | Each release publishes, for each of those platforms, the flash writes per day of a device that sleeps and checks in on a schedule the table states, with a change and without one. | S7, S13. Flash wear is the consumer's to weigh (IOF-129). Noah Grant, 2026-12-09 | The same test; each row names its schedule and gives both figures |

### Confirming by condition

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-291 | A flag stays on trial, however long it takes, until the firmware confirms it, a condition the firmware developer set for it holds (IOF-292), or it turns off. This replaces IOF-23. | S3, S7. Flagged code may not run for a long time (Noah Grant, 2026-12-01). Noah Grant, 2026-12-09 | Agent test: advance simulated time and power cycle, and a flag with no condition that is unused is still on trial |
| IOF-292 | A firmware developer can let the agent confirm a flag once a condition holds: a time the flag has run since it turned on, a number of boots without a crash, or both, in which case both must hold. The developer sets it for each flag in its flag file, or for all flags, and a setting for a flag wins over one for all. IoF sets no default, and a flag with no condition stays on trial until the firmware confirms it. | S7. The firmware developer decides (Noah Grant, 2026-12-09) | Agent tests: a flag is confirmed after the time, after the boots and after both, and not before; build tests with a condition for one flag, for all and for none |
| IOF-293 | A crash or watchdog reset before the condition holds reverts the flag as IOF-25 and IOF-133 say, and a firmware update returns a flag confirmed by a condition to trial, and the condition counts again from the update (IOF-29). The condition replaces the confirm call and no other safety. | S3. Off is the safe state. Noah Grant, 2026-12-09 | Agent tests: a crash before the time and before the boots reverts the flag; after an update the flag is on trial and is confirmed again after the condition; power loss reverts nothing |
| IOF-294 | A device reports that the agent confirmed a flag by its condition, and IoF shows it beside the confirmed state (IOF-20). | S4. Noah Grant, 2026-12-09 | End-to-end test of one flag confirmed this way, read through the API and CLI, beside one the firmware confirmed |

### Flag templates

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-353 | A project's admins can make, change and delete flag templates. A template has a name unique in its project and gives a new flag a description, firmware-version and hardware-revision limits, owners, field values, and settings for every device and for groups, as on, off or a percentage. Every part is optional. A template sets nothing for a single device. | S18. Noah Grant, 2026-12-14 | API tests make, change, read and delete a template with each part and with none |
| IOF-354 | An operator can create a flag from a template, naming the flag and optionally giving its description. The flag has what the template gives it from the transaction that creates it, so it is never seen without it. Whoever creates the flag becomes an owner beside the template's owners. | S18. Noah Grant, 2026-12-14 | Create a flag from a template with each part, and read the flag in the same request's answer and through the API, `iof` and the web UI |
| IOF-355 | A template is a starting point. What it gives a flag is copied when the flag is created, and after that the flag changes as any other flag does, under the same permissions and decision hooks. Changing or deleting a template changes no flag made from it. | S18. Rules that last are kept by roles and decision hooks. Noah Grant, 2026-12-14 | Change and delete a template: the flags made from it are unchanged; change such a flag's limits, settings and owners as any flag's |
| IOF-356 | IoF records the template each flag was created from, keeps that after the template is changed or deleted, and shows it through the API, the `iof` tool, the web UI and the MCP server. A decision hook is told it in each question about the flag. | S6, S18. So a decision hook can hold a flag to its template's rules for its whole life. Noah Grant, 2026-12-14 | Read a flag's template after its template is changed and deleted; a test hook reads it in a question |
| IOF-357 | Creating a flag from a template that sets it on, or to a percentage above 0, for any device is put to decision hooks as setting it would be (IOF-221), and a denial refuses the creation whole: no flag is made. Creating one from a template that sets it on for no device is not asked, as creating a flag is not. | S5, S18. Off is the safe state. Noah Grant, 2026-12-14 | With a hook that denies everything, a template that turns a flag on for a group is refused and makes no flag, and one with only limits and owners creates it unasked |
| IOF-358 | Creating a flag from a template needs only the permission to create a flag, whatever the template sets: a project's admin chose it. A caller limited to groups (IOF-161) is refused a template with a setting for every device or for a group outside its groups. | S5, S18. Noah Grant, 2026-12-14 | API tests: a caller with only the permission to create a flag uses a template with every part; a group-limited caller is refused one that reaches past its groups and allowed one that does not |
| IOF-359 | Managing a project's templates, and whether it requires one, needs the permission to manage flag templates, which the admin role holds and a caller limited to groups never uses. The change log records each change to a template and to the requirement, and records a flag's creation with the template it came from and what it gave. | S5, S6, S18. Noah Grant, 2026-12-14 | API tests with each built-in role and a group-limited admin; read the log entries of each change and of a creation |
| IOF-360 | A project's admins can require that every new flag in the project is created from one of its templates. IoF then refuses to create a flag without one, through the API, the `iof` tool, the web UI, the MCP server and an import alike. A new project does not require one. The requirement can't be turned on while the project has no template, and the project's last template can't be deleted while it is on. | S18. Noah Grant, 2026-12-14 | With the requirement on, create a flag without a template each way, refused, and with one, accepted; turn it on with no template, and delete the last template, both refused |
| IOF-361 | An import can name a template for each flag it creates: the flag starts from the template, and the file's own values for it are then applied as further changes in the same transaction. A project that requires templates refuses an import that creates a flag without one, whole. An export names each flag's template and carries the project's templates and its requirement, and an import makes the templates before the flags that name them and turns the requirement on after them, so a round trip into a new project keeps them (IOF-278). | S14, S18. Noah Grant, 2026-12-14, 2026-12-15 | Import a file that creates flags from templates, with and without values of its own; with the requirement on, an import with one flag lacking a template is refused whole; export a project with templates, the requirement and made groups, import it into a new project and export again |
| IOF-362 | Templates, creating a flag from one and the requirement are available through the API, the `iof` tool, the web UI and the MCP server, as IOF-43, IOF-44, IOF-59 and IOF-227 require. The web UI's form for a new flag offers the project's templates, and only them while the project requires one. | S18. Noah Grant, 2026-12-14 | API, CLI, web UI and MCP tests cover each action |

### Limits at creation and in bulk

Limits are the firmware versions and hardware revisions a flag may run on (IOF-76, IOF-77). **Narrowing** a flag's limits by others leaves it able to run only where both allow: a firmware version or hardware revision the flag's limits or the others leave out is left out. A flag with no limits is narrowed to the others.

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-368 | An operator can give a flag firmware-version and hardware-revision limits when creating it. They are written in the transaction that creates the flag, so it is never seen without them. Giving them needs only the permission to create a flag: a new flag is on for no device, and its limits only restrict where it may run. | S1, S18, S19. A key that may only create flags, such as a CI job's, can give a new flag its minimum firmware. Noah Grant, 2026-12-16 | API tests create a flag with single versions, ranges and hardware revisions, with only the permission to create a flag, and read them in the same request's answer and through the API and `iof` |
| IOF-369 | Limits given when creating a flag from a template narrow the template's limits: the flag may run only where both allow. A creator can tighten what a template gives and never widen it. | S18. A project that requires templates keeps its restrictions. Noah Grant, 2026-12-16 | Create flags from a template with limits, giving limits that overlap them, lie inside them and lie outside them, and read each flag's limits |
| IOF-370 | A narrowing that would leave a flag no firmware version, or no hardware revision, it may run on is refused, naming the flag and what would be empty. A firmware version in any other form (IOF-99) stays only where both name it exactly, since it is in no range. | S3. A flag that can run nowhere is a mistake, not a choice. Noah Grant, 2026-12-16 | Narrow a flag limited to 1.x by "at least 2.1.0", and a hardware list by one it does not share: each is refused and names what is empty; narrow free-form versions by a range and by the same version |
| IOF-371 | An operator can narrow the limits of many flags in one change, choosing them by any of: every flag, a name pattern, lifecycle state, the template a flag was made from, an owner, and a flag field's value. It is one transaction: if any chosen flag would be left able to run nowhere (IOF-370), the whole change is refused, naming each such flag. It narrows only: no change to many flags at once widens or replaces their limits. Flags created later are not narrowed by it. | S3, S20. Noah Grant, 2026-12-16 | Narrow flags chosen by each selector and read every flag's limits; a change in which one chosen flag would run nowhere is refused, names it and changes no flag; a flag created afterwards has its own limits |
| IOF-372 | Narrowing many flags needs the permission to set a flag's limits for every chosen flag. A caller limited to groups is refused (IOF-161), and one limited to its own flags is refused the whole change when it chooses a flag it does not own, naming those flags (IOF-173). It moves devices only toward off, so it is never sent to a decision hook and takes effect without one, as IOF-224 says of the changes it lists. The change log records it as one entry naming each flag with its limits before and after, and the counts of IOF-320 can be read before it is made. | S5, S6, S20. Off is the safe state. Noah Grant, 2026-12-16 | API tests with each built-in role, a group-limited caller, and an owner-limited caller choosing a flag it does not own: refused, naming it, and no flag changed; with a hook that denies everything it takes effect unasked; read the log entry and a dry run's counts, which match the change |
| IOF-373 | Limits at creation and narrowing many flags are available through the API, the `iof` tool, the web UI and the MCP server, as IOF-43, IOF-44, IOF-59 and IOF-227 require. The web UI's form for a new flag takes limits, and its flag list narrows the flags chosen in it. | S1, S20. Noah Grant, 2026-12-16 | API, CLI, web UI and MCP tests cover each action |

### Flags from a firmware's CI

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-374 | `iof flag sync` reads the flag files of a firmware's folder as `iof flag check` does (IOF-268) and creates each flag they declare that the project does not have, in one transaction refused whole on any error. It changes no flag the project has, and a flag it creates has no settings, so it is off for every device until an operator sets it. With `--dry-run` it says what it would create and creates nothing. It warns of each declared flag that is closed, as `iof flag check` does. It needs only the permission to create a flag. | S7, S19. Off is the safe state, so creating flags without a person is safe. Noah Grant, 2026-12-16 | Run it against a sample folder with a new flag, an existing one and a closed one: it creates only the new one, off, and warns of the closed one; a dry run creates nothing; a folder with an error creates nothing; a key with only the permission to create a flag runs it |
| IOF-375 | A flag that `iof flag sync` creates takes as its description the first comment line of its flag file, and none when the file has none. With `--template` each flag it creates starts from that template (IOF-354), and in a project that requires one (IOF-360) sync without it is refused. With `--min-firmware VERSION` each flag it creates is limited to that version and later, narrowing a template's limits (IOF-369). | S18, S19. CI passes the version it builds, which is the first to declare the flag. Noah Grant, 2026-12-16 | Sync flag files with and without a comment, with a template, in a project that requires one with and without `--template`, and with `--min-firmware`, and read each flag's description, template and limits |
| IOF-376 | `iof flag sync` lists each active flag of the project that the folder does not declare, and closes, deletes and changes none of them: whether such a flag is kept or dropped is a person's decision (IOF-264). | S13, S19. Noah Grant, 2026-12-16 | Sync a folder that no longer declares an active flag: it is listed and unchanged |
| IOF-377 | IoF provides a GitHub Action and a GitLab CI example for a firmware repository. On a change request they run `iof flag sync --dry-run` and post what it would create, the closed flags the firmware declares and the flags it no longer declares; on the default branch they run `iof flag sync` and then `iof flag check`. A guide says how to run them with a key whose role has only the permission to create a flag. | S19. Noah Grant, 2026-12-16 | IoF's CI runs the Action against a test server on a change request and on a push to the default branch, and checks the post and the flags created |

### Converters from other tools

A **source** here is a tool or service that holds a consumer's flags today. IoF converts outside the server (IOF-300).

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-378 | `iof convert <source>` reads a source's flags from its export file or, where the source has an API, from that API, and writes an import file (IOF-275) and a report. It changes nothing in IoF, so it needs no key; the file is applied with `iof import`, which holds it to IOF-276 and IOF-277. A source's credentials are read from an environment variable or a file the operator names, never from an argument, and are written to neither output. | S14, S21. Noah Grant, 2026-12-16: converters, outside the server ([decision](iof/decisions/2026-12-16-converters-from-other-tools.md)) | Tests of each source against a sample export and a stand-in for its API; no test reaches the internet; the output passes the schema and a dry run on a test server |
| IOF-379 | A converter carries only flags that are on or off. A flag with other values is left out and listed in the report. | S21. Flags are on or off (IOF-65). Noah Grant, 2026-12-16 | A sample with a string, a number and a multi-variant flag: each is left out and listed |
| IOF-380 | A converted file never turns a flag on for a device the source had it off for, apart from a percentage (IOF-381). A rule, segment or condition that has no equal in IoF is not dropped alone: the setting that depends on it is left out, and both are listed in the report. | S3, S21. Off is the safe state; dropping a rule that excluded devices would widen the flag. Noah Grant, 2026-12-16 | A sample with a rule IoF can't express under a percentage: the file has no setting for it, and the report names the rule and the setting |
| IOF-381 | A percentage rollout is carried as a percentage (IOF-57), and the report names each flag that has one and says that IoF chooses different devices for it, since its hash is its own (IOF-180). A source that stores each device's flag state, such as a device shadow or twin, writes that state as each device's setting, so every device keeps what it runs. | S1, S21. Noah Grant, 2026-12-16 | A sample with a rollout is listed in the report; a sample of per-device state imports into a project in which each device resolves as it did in the source |
| IOF-382 | A rule on a device property becomes a field definition and a group with conditions (IOF-226, IOF-256 to IOF-258), and the report names each field whose values the consumer must supply, since devices report only their ID and versions. A device ID the source uses is written as it is, unless the operator gives a mapping file. | S17, S21. Noah Grant, 2026-12-16 | A sample with rules on a property and a version: the file defines the fields and groups, the report names the fields, and a mapping file renames each device |
| IOF-383 | The report lists what was converted, what was left out and why, and each warning, both on the terminal and as JSON for a script. `iof convert` exits with an error when anything was left out, unless the operator passes `--accept-gaps`, so CI that runs it does not pass over a gap. | S21. Noah Grant, 2026-12-16 | Run a sample with gaps with and without the option and read the exit code and both forms of the report |
| IOF-384 | IoF has a converter from each of: a generic CSV and JSON format, OpenFeature flagd, Unleash, Flagsmith, ConfigCat, GrowthBook, LaunchDarkly, Firebase Remote Config, AWS IoT Device Shadow, Azure IoT Hub device twins, balena, Particle and Golioth. Each has a guide, "Migrate from" the source, that says how to run it, what it can't carry and how to replace the source's calls in firmware with the agent's. | S21. Noah Grant, 2026-12-16: all of them, the easier ones first | Each source's tests (IOF-378) and its guide, which a docs check finds |

### Operator actions

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-295 | Every operator action that this version adds can be done through the API, the `iof` tool, the web UI and the MCP server, as IOF-43, IOF-44, IOF-59 and IOF-227 require: field conditions, lifecycle states and their reports, freezing and unfreezing, closing and reopening, deleting with force, and import and export. | S1, S4, S14. Noah Grant, 2026-12-09 | API, CLI, web UI and MCP tests cover each action; the browser tests screenshot a group built with each kind of condition |
| IOF-301 | A connector's API key can't change flags, groups, devices, settings or keys, apart from the field values of IOF-260 and IOF-261, which only a connector's key can set for a field defined as reported by devices, and those of IOF-348. Every other change by a connector's key is refused. This replaces IOF-120. | S5, S11. Without this, whoever takes over a connector can have IoF sign any change. Noah Grant, 2026-12-09: device-reported fields come through the authenticated connector | Call every operator action with a connector's key: each is refused except setting a device-reported field's value; and that call is refused for an operator-set field |

### Plugin sources

These add ways to install a plugin beside the file of IOF-198. A **source** is a URL, a repository's release or an index. A **publisher** is whoever signs a plugin.

| ID | Requirement | Why / source | Verified by |
|---|---|---|---|
| IOF-302 | An install admin can install a plugin from an `https` URL, through the configuration file, the `iof` tool or the web UI. The server downloads the component, and its checksum and signature from beside it, and installs it only if the file matches the checksum and the signature passes IOF-304. A refusal says which it was: an unreachable URL, a checksum mismatch, a missing signature, an untrusted key or a bad signature. | S11, S15. Noah Grant, 2026-12-09 | Tests with a local HTTPS server install each of the three ways and show each refusal; a plain HTTP URL is refused |
| IOF-303 | An install admin can install a plugin from a version of a repository's release, which holds the component, its checksum and its signature under the names IoF's own releases use. The checks are those of IOF-302, and a release that lacks any of the three is refused. GitHub releases are supported, behind one interface through which another forge can be added. | S11, S15. Most plugins are published as release assets. Noah Grant, 2026-12-09: GitHub first, behind an interface | Tests with a fake forge install from a release and refuse one without a checksum and one without a signature; code review of the interface |
| IOF-304 | A plugin installed from a URL, a repository or an index must carry a valid publisher signature from a publisher the install admin trusts, and the server refuses it otherwise. A publisher's key is an Ed25519 public key in minisign's format. The signature covers the component and states the plugin's name and version, and the server refuses a component whose declared name, or asked version, is another. The server verifies it itself, with no outside service. | S5, S15. Noah Grant, 2026-12-09: Ed25519 publisher keys, minisign-style, verified offline | Tests with no signature, an altered component, an untrusted key, another key's signature, a signature of another plugin and one of another version, each refused, and a good one accepted with no network but the source's |
| IOF-305 | An install admin can update a plugin installed from a repository or an index to the newest version its source has, through the `iof` tool and the web UI. The new component passes the checks its install did, declares the same name, has a higher version and is signed by the same publisher, unless the install admin names another trusted publisher for it. Updating never changes the plugin's grant, and a refused update leaves the installed plugin as it was. Nothing updates without being asked. | S3, S15. A signature of the publisher's own old or other plugin must not pass as an update. Noah Grant, 2026-12-09 | Tests update to a newer release, then refuse an older one, another name, another publisher and a bad signature, and read the grant and the installed component after each |
| IOF-306 | A plugin index is a Git repository holding one file for each plugin, in a published schema: its name, description, publisher and publisher's key, and its versions, each with a source (a URL or a repository's release), checksum and signature. | S15. Noah Grant, 2026-12-09 | The schema is checked against sample entries, and the server reads an index made of them |
| IOF-307 | IoF runs an official index, the `iof-plugins` repository, which the server reads unless an install admin removes it. Its CI checks each entry against the schema and each version's checksum and signature. It is signed with IoF's publisher key, and the server refuses it unsigned or altered. Its first entry is `rollout-schedules`. An install admin can add and remove other indexes, any Git repository with an `https` URL, through the configuration file, the `iof` tool or the web UI. | S9, S15. Noah Grant, 2026-12-09. Removable, so an operator uses no service run by IoF's author (IOF-56) | The official index's CI passes with the entry and fails on a wrong checksum and signature; tests against local index repositories add and remove them, remove the official one, and refuse an altered official one |
| IOF-308 | An install admin can search and browse the plugins of every index through the `iof` tool and the web UI, each shown with its index, publisher and key fingerprint, and install a version of one. The server holds the download to the entry's checksum and signature and to IOF-304. The web UI and the `iof` tool show when an index has a newer version of an installed plugin. | S15. Noah Grant, 2026-12-09 | Tests against local index repositories list, search, install and update plugins, show a newer version, and refuse an entry whose checksum or signature doesn't match; no test reaches the internet |
| IOF-309 | IoF's own publisher key, for its first-party plugins and its official index, is trusted from the start. Any other publisher is trusted only once an install admin adds its key after seeing the key's fingerprint, and can be removed again. Removing one leaves its installed plugins as they are, shown as signed by a key that is no longer trusted, and the answer names them. | S5, S15. Noah Grant, 2026-12-09. Stopping them could drop a decision hook (IOF-206), so the install admin decides | API, CLI and web UI tests: a new install trusts only IoF's key; a key is added only with its fingerprint; after removal its plugins are named, keep running and can't be installed or updated |
| IOF-310 | A plugin installed from a file (IOF-198) may be unsigned, and the `iof` tool and web UI show it as unsigned. A signature given with a file must pass IOF-304. A setting in the configuration file, off by default, requires a signature for file installs too. Turning it on leaves installed plugins as they are. | S5, S9, S15. A developer's own build and an offline install stay simple. Noah Grant, 2026-12-09 | Tests with the setting off and on: an unsigned file, a signed one and a badly signed one |
| IOF-311 | Installing or updating a plugin from any source, and adding and removing a publisher or an index, are install admin actions (IOF-239). The install change log records each (IOF-232), an install or update with its source, checksum, version and publisher's fingerprint, a publisher with its fingerprint, and a change of the setting of IOF-310. | S5, S6. Noah Grant, 2026-12-09 | API tests refuse each action to a project's admin and read each log entry |
| IOF-312 | Every action of IOF-302 to IOF-311 that an install admin takes, apart from the setting of IOF-310, is available through the API, and so through the `iof` tool, the web UI, the Rust client and the MCP server (IOF-43, IOF-44, IOF-59, IOF-157, IOF-227). | S11, S15. As IOF-295 does for version 2.4 | API, CLI, web UI, Rust client and MCP tests cover each action |
| IOF-313 | A server that can reach no source starts, serves, restarts and installs from files as before. The server contacts a source only when an install admin asks for something from it, or to install what the configuration file names from a source and it does not yet hold. | S9. Noah Grant, 2026-12-09: an offline server keeps installing from a file | Tests with every source unreachable: start, restart with plugins installed from a URL and a release in the configuration file, check in, and install from a file; count the requests a source gets while idle |
| IOF-314 | Each IoF release signs its first-party plugins with IoF's publisher key and publishes the signature beside each component and checksum. | S5, S15. Noah Grant, 2026-12-09 | A test of the release script with a test key; the signature of a release's asset verifies with the key built into that release |

## Should have

None. Everything in this scope is a Must (Noah Grant, 2026-12-01).

## Could have

None, for the same reason.

## Won't have

| ID | Item | Why not now |
|---|---|---|
| IOF-58 | Automatic health gates on a rollout: gates on other device health signals, such as crash rates or the consumer's own metrics, and gates on changes that no schedule makes | Planned after the MVP. Each device protects itself by confirm-or-revert, and a schedule's pause on reverts (IOF-212) is a narrow rule of that plugin (Noah Grant, 2026-12-08) |
| IOF-63 | Hosted service | Planned after the MVP. Self-hosted comes first |
| IOF-64 | Regulated-industry compliance | Planned after the MVP. The standards haven't been read yet |
| IOF-65 | Flag values other than on and off | Flags only enable new behaviour (Noah Grant, 2026-11-30) |
| IOF-66 | A/B experiments | Flags only enable new behaviour; comparing variants is a different job |
| IOF-67 | A device server of IoF's own that devices must connect to | Devices already talk to one, and a second connection buys nothing (Noah Grant, 2026-11-30) |
| IOF-69 | Firmware updates | An existing update tool delivers firmware; IoF turns on behaviour already in it |
| IOF-91 | Replacing signing keys without a firmware update | Firmware holds two keys, so an update rotates them without a gap (Noah Grant, 2026-12-01) |
| IOF-104 | A registered LwM2M object ID | Consumers pick their own ID for now (Noah Grant, 2026-12-01) |
| IOF-115 | Signed device reports | Needs a key on every device; the MVP trusts the authenticated connector (Noah Grant, 2026-12-01) |
| IOF-124 | A Rust embedded agent | The core stays C and Rust gets bindings to it (Noah Grant, 2026-12-04). No rewrite, and no spike on one |
| IOF-125 | A Rust LwM2M server | Planned after the MVP (Noah Grant, 2026-12-01). No fleet has to use it, so IOF-67 still holds |
| IOF-169 | Vendor drivers for a chip | The firmware developer fills in the platform struct with their chip's own drivers (Noah Grant, 2026-12-04) |
| IOF-170 | An upgrade path for keys made before roles | There are no consumers yet, so the server's first admin key is made at install (Noah Grant, 2026-12-04) |
| IOF-296 | A flag kind that never goes on trial and never reverts, for permissions, device settings or kill switches | IoF is for feature flags: new behaviour that is on trial until proven (Noah Grant, 2026-12-09) |
| IOF-297 | An inverted flag whose on means "disable" | Off is the safe state, so a flag's on always enables new behaviour (Noah Grant, 2026-12-09) |
| IOF-298 | Flags for backend services and web apps | IoF is firmware only (Noah Grant, 2026-12-09). Flag variants stay out too (IOF-65, IOF-66) |
| IOF-299 | Delta flag sets | Only if the published set sizes (IOF-255) show a need. The protocol design decides and records why |
| IOF-300 | Converters from other flag tools in the server | The import format is IoF's own. `iof convert` converts outside the server (IOF-378 to IOF-384), and a plugin may convert on a schedule (Noah Grant, 2026-12-09, 2026-12-16) |
| IOF-315 | Downloading from a source that needs credentials, such as a private repository | The owner has not asked for it, and it needs somewhere to keep them. Such a plugin is installed from a file |
| IOF-316 | Forges other than GitHub | Planned later, each as work of its own, behind the interface of IOF-303 (Noah Grant, 2026-12-09) |
| IOF-317 | Updating plugins with nobody asking | A plugin changes what a server that signs flag sets runs, so an install admin decides each time (IOF-305) |
| IOF-195 | Environments inside a project | S10. A staging fleet is a group (Noah Grant, 2026-12-08) |
| IOF-335 | A ready-made BLE transport for Linux, NuttX, FreeRTOS, ThreadX or bare metal | Planned later. Fewer adopters need them, and the BLE framing they would build on is shared (Noah Grant, 2026-12-13) |
| IOF-336 | A ready-made LwM2M transport on any platform but Zephyr | Planned later. No maintained open-source LwM2M client was found to build on (IOF-333). A client in Rust is a separate project (Noah Grant, 2026-12-13) |

## Open questions

None.

## Sources

| # | Fact | Source | Note |
|---|---|---|---|
| 1 | IoT devices need persisted last-known-good values, signed flag configuration, downgrade protection and small footprints. No product designed for IoT feature flags was found | [IoT feature flag research](../research/2026-11-18-iot-feature-flags.md), 2026-11-18 | The needs rest partly on the research's own reasoning; the absence of a product is a negative finding |
| 2 | No registered LwM2M object is a feature flag or config store, and the Zephyr facilities examined had no confirm-or-revert for a runtime config change | [Follow-up research](../research/2026-11-18-iot-feature-flags-followups.md), 2026-11-18 | Negative findings |
