# Requirements: IoF's guides in groups

| | |
|---|---|
| Status | Rejected |
| Date | 2026-12-18 |
| Author | Noah Grant |
| Requirements | IOF-396 to IOF-398 |
| User stories | S23 |

## Decision

IoF's guides are shown in four groups, in this order: Get started, Firmware, Run the server and Migrate. Each guide names its group in a line under its title, `<!-- group: Firmware -->`, and a test fails on a guide with no group, one that is not one of the four, or two. The Docs page, `iof docs` and the MCP server show the guides by group, and a search still searches every guide. Get started holds try it, the quickstart and install, in that order.

Only guides for people who use IoF ship. `hardware-tests.md`, which runs IoF's own tests on its rig, joins `release.md` on the list of those left out.

IOF-396 to IOF-398 are amended in place.

## Context

The Docs page listed IoF's guides as one flat list of about forty, thirteen of them migrations, so a newcomer could not see where to begin.

## Each guide names its group

A new guide takes two things: its group line, in its own file, and its entry in the `iof-guides` crate's list of the guides that ship, which a guide needed already. The file says which group the guide is in. The entry's place in the list says where it comes within its group, since the order a reader takes the guides in, such as try it before the quickstart, is a choice of the list and not of any one guide. A test fails on a guide with no group line, on one whose entry is out of its group's place, and, as before, on a guide in `docs` with no entry. The line is an HTML comment under the title, which GitHub and the website do not show, and the surfaces drop it from what they show. Only the line under the title counts, so an example of one in a guide's text is left alone. The operator API gives each of IoF's guides its group and the groups in order, so the Docs page, `iof docs` and the MCP server show the same groups in the same order. A plugin's guide is in no group: it follows IoF's, marked as the plugin's.

## Alternatives

**The group in the crate's list alone, beside each guide's entry.** A new guide would then be added in one place, but the guide's file would not say where it belongs, and a person changing what a guide is for would not see its group beside its text. The list keeps the order and the file its group, and the test holds them together.

**Groups by the name of the file, such as `migrate-from-*`.** It fits the migrations alone; the platform guides and those for running the server share no prefix.

**Leaving the hardware tests' guide in, in a group of its own.** It is for working on IoF, not for using it, as the release guide is.
