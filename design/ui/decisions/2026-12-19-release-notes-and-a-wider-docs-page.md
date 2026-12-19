# Release notes under Help, and a wider, centred Docs page

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-19 |
| Author | Noah Grant |
| Design | [web UI design](../../ui.md#release-notes) |
| Requirements | IOF-59, IOF-396 ([amended](../../../requirements/iof/decisions/2026-12-19-release-notes.md)) |

## Decision

Help in the rail has Release notes after Docs. It shows `CHANGELOG.md`, which the release writes, as of the version the server runs. The `iof-guides` crate builds it in, as it builds in the guides: its `CHANGELOG.md` is a link to the repository's, and the published crate holds it as a file. `GET /v1/release-notes` gives it with no key, with the version that runs and the notes as a guide's `content`, and the page is in the Docs pages' frame, so anyone may read it. A test holds the file's first release to the crate's version, so the release that runs comes first.

The Docs pages and Release notes are centred beside the rail, at most 1100 pixels wide. A guide's column grows from 68 characters to up to 860 pixels, and its type from 15 to 16 pixels. In a table a word breaks only where it must and code in a cell never does; a table wider than its column scrolls by itself, as before.

## Context

The guide column was narrow and left-aligned, so a table of three columns, such as the settings table of the firmware guide, broke a setting's name over several lines: the guide's text may break anywhere, so that a long word never widens the page, and a cell of code was squeezed to a few characters. Help had no release notes, so a person had to leave IoF to see what their version changed.

## Alternatives

**Release notes as a guide.** It would be listed, read and searched with the guides on every surface for nothing more. But a guide names its group in a line under its title, and the release writes `CHANGELOG.md` itself, so it would need a group of its own or an exception to the rule; and the notes are not a guide to doing anything. A route of its own keeps the guides' rules as they are, and the MCP server serves it as a tool, as it serves every route.

**Only the running version's release.** The page shows the whole file, the version that runs first, so a person upgrading from an older version reads every release in between.

**Code in a table breaks at its underscores.** A name broken at any point cannot be read or copied as one; keeping it whole and letting the table scroll on a narrow window is what the rest of the page already does for code blocks.
