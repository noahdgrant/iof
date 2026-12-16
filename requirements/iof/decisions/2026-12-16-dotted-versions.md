# Requirements: compare versions of any number of dotted numbers

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-16 |
| Author | Noah Grant |
| Design | [fields design](../../../design/fields.md#groups-defined-by-fields), [protocol design](../../../design/protocol.md#flag-set), [lifecycle design](../../../design/lifecycle.md) |
| Requirements | IOF-98, IOF-99, IOF-258, IOF-76 |

## Decision

A version is one or more numbers joined by `.`, such as `38.30`, `1.2.3` or `1.2.3.4`. Two versions are compared number by number from the left, as numbers, and a missing number counts as 0, so `2.3` is `2.3.0`.

- **Group conditions** (IOF-258) also take a pre-release and build metadata after the numbers, as SemVer 2.0.0 writes them, and order them as SemVer does. Every semantic version keeps the order it had. A value in any other form, such as `nightly`, still meets no comparison. The server's collation and PostgreSQL's function, renamed `iof_version` and `iof_version_key`, change together, held to one list of versions.
- **Firmware limits** (IOF-98) take versions of any number of numbers, each of 64 bits at most, and the agent compares the firmware version it runs to them the same way. A pre-release, and any other form, is still matched only exactly (IOF-99). The protocol's `version` becomes `[+ uint]` as an addition to major version 2. An older agent gets a shorter version padded with zeros, and does not get a flag whose limits hold a longer one, so the flag stays off there.

IOF-98 and IOF-258 keep their IDs and change their words. They are built as two units: the group conditions on the server, then the firmware limits in the protocol, the server and both agents.

## Context

Many firmware versions are not major.minor.patch: a modem's `38.30`, a vendor's `1.2.3.4`, a date such as `2024.06`. A group condition on such a version met no comparison, and a limit could list it only exactly, so an operator who wanted "`38.30` or later" listed every release by hand.

## A missing number is 0

So `>=2.3.0` takes in a device that reports `2.3`, which is what an operator writing either means. The cost is that `2.3` and `2.3.0` tie, so a range from one to the other is one version.

## Numbers, not text

`1.10` is after `1.9`, and `2024.01` ties with `2024.1`. A number has no limit on its digits in a condition, as SemVer's has none today. In a limit each must fit 64 bits, as the protocol carries it as a `uint`, and the agent compares the firmware version as numbers of that size.

## Old agents stay safe

An agent built before this reads a `version` of exactly three numbers. Padding a shorter limit with zeros means the same to it, and it still matches a range only to a firmware version of three numbers, so it can only keep a flag off that a newer agent would turn on. A longer limit can't be said to it, so the flag is left out of its set, and off is the safe state.

## Alternatives

**More numbers is later**, so that `2.3` comes before `2.3.0`. No two texts tie, but `>=2.3` and `>=2.3.0` then take in different devices for the same release.

**Group conditions only.** Server-only and smaller, and it would leave a condition and a limit disagreeing about the same version, which an operator would meet as a flag on for a group and off on its devices.

**A scheme chosen for each field**, such as SemVer, dotted, or date. Each field would compare as its vendor writes it, at the cost of a choice to make and get wrong on every field. One order that is SemVer's for every semantic version covers every scheme the feedback named.
