# Requirements: converters from other flag tools, in the `iof` tool

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-16 |
| Author | Noah Grant |
| Requirements | IOF-300, IOF-378 to IOF-384 |

## Decision

IoF provides converters from the tools consumers use for flags today. `iof convert <source>` reads what a source holds, from its export file or from its API, and writes an import file (IOF-275). It changes nothing in IoF. The operator then imports that file with `iof import`, which applies the dry run, permissions, decision hooks and change log as for any other import. The server still reads only its own format, so IOF-300 stays a Won't have, now with a different reason.

A converter carries only what IoF can hold, and lists everything else in a report. It never widens a flag: when it can't carry a rule a setting depends on, it leaves that setting out, so the flag stays off for those devices. A percentage rollout is carried, but IoF chooses different devices than the source did for the same percentage, so the report names each flag affected. A source that stores each device's flag state writes that state as device settings, so every device keeps what it runs.

The sources, each a unit of its own: a generic CSV and JSON format, OpenFeature's flagd, Unleash, Flagsmith, ConfigCat, GrowthBook, LaunchDarkly, Firebase Remote Config, AWS IoT Device Shadow, Azure IoT Hub device twins, balena, Particle and Golioth.

IOF-378 to IOF-384 and the user story S21 are new. IOF-300 keeps its ID and its item, and its reason now points to them.

## Context

IOF-300 left converters to each consumer, and the import guide shows how to write one. Every consumer moving from the same tool would then write the same converter, and get the same hard parts wrong in a different way: rules that have no equal in IoF, values that are not on or off, and rollouts that pick different devices. A converter that gets these wrong turns a flag on for devices that had it off, in the first change the consumer makes with IoF.

Most firmware teams keep flags in one of three places: a file or table of their own; a general flag service built for apps; or the device state of the cloud device service their fleet already uses (a shadow, a twin, device variables). All three are covered.

## Outside the server

The import is already the one way to bring a project's state into IoF in bulk, and it is held to every permission, decision hook and change-log rule. A converter that writes a file to that import adds no second way in. Keeping it in the `iof` tool also keeps the server free of other tools' formats, their API clients and their credentials. A plugin may still convert on the server on a schedule, as the [import guide](../../../docs/import.md#write-a-converter) says.

## Never wider

Off is the safe state. A rule the converter drops can widen a flag, as when a rule that excluded a region disappears and a percentage then covers every device. So the converter drops the setting that depends on the rule, not just the rule, and lists it. The consumer sees every gap before the import and can close it in IoF.

## Rollouts pick other devices

A percentage in IoF places each device by a hash of its own, so 20% in another tool and 20% in IoF are different devices. Carrying the number keeps the share of the fleet, but some devices turn the behaviour off and others on, as a new trial. Confirm-or-revert protects the devices that turn it on. The report names each such flag, so an operator who must keep the same devices can set them by hand or start the rollout again.

## Alternatives

**Converters in the server, with an API route and the web UI.** The web UI and the MCP server could then convert too. It lost because the server would hold every source's credentials and client code, and a bug in a converter would sit in the process that signs flag sets. The file a converter writes can still be imported through the web UI.

**Leave converters to each consumer (IOF-300 as it was).** It lost for the reason in the context: the same converter written many times, with the same hard parts got wrong.

**Convert through OpenFeature alone.** One converter from flagd's format would cover any tool that can export to it. Few tools export to it today, and the device-state sources never will, so flagd is one source among the others.

**Keep the same devices in a rollout by computing the source's bucketing.** Some tools publish their hashing, so a converter could list the devices each percentage covers and write them as a group. It lost for now because it needs every device ID in advance and a copy of each tool's hashing that has to keep up with it. The report is enough for a first move, and a unit may add it for one source when a consumer needs it.
