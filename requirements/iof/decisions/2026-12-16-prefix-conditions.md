# Requirements: a condition that a value starts with one of a list of prefixes

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-16 |
| Author | Noah Grant |
| Design | [fields design](../../../design/fields.md#groups-defined-by-fields) |
| Requirements | IOF-385, IOF-256, IOF-259 |

## Decision

A group's condition can be `starts_with`, which holds when a device's value starts with one of a list of prefixes. On a line it is `name^=prefix`, or `name^=a,b` for several, which follow the rules of a list for `in`: none is empty, none holds a comma, and none has a space at either end. A prefix is compared as text, case included, and no character in it is a wildcard. A device with no value for the field meets it no more than any other condition (IOF-259). `firmware.version` still takes only version comparisons.

IOF-385 is new.

## Context

Many IDs a fleet keeps are structured: a database family such as `ups_eu` and `ups_us`, a serial batch, or the manufacturer code at the start of a vehicle identification number. A group of all of one family could be written only with `in` and every value, which has to change each time a new value appears.

## Several prefixes in one condition

A group's conditions all hold, or any does, with no nesting. With one prefix to a condition, "the manufacturer code is `1FT` or `1FM`, and the site is Oslo" can't be written: it needs any for the prefixes and all for the site. A list, as `in` takes, writes it as two conditions that must both hold.

## A prefix is not a pattern

SQL's `LIKE` would be the shortest way to write this, but in it `_` stands for any one character and `%` for any text, and SQLite's ignores the case of ASCII letters. `database^=ups_` would then also take in `upsx` and `UPS_EU`, which widens a group past what the operator wrote. The view compares the start of the value to the prefix as text instead.

## Alternatives

**One prefix to a condition.** Simpler to read, and it can't write a choice of prefixes beside another condition, as above.

**Patterns or regular expressions.** They cover more, and a mistake in one widens a group in ways the operator can't see from its line. No feedback asked for more than a prefix.

**Ends with and contains.** Nothing has asked for them. Either can be added as another `op` without changing this one.

**Ignore case.** Field values are IDs, compared exactly elsewhere in IoF; a value whose case varies is better made consistent where it is set.
