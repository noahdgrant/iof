# Requirements: IoF's release notes in the web UI and the API

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-19 |
| Author | Noah Grant |
| Requirements | IOF-396 |
| User stories | S23 |

## Decision

IoF's release notes, `CHANGELOG.md` as of the version that runs, are built into `iof-server` as its guides are, and read with no key, as they are. The web UI shows them under Help, after Docs, for anyone, signed in or not.

IOF-396 is amended in place.

## Context

Help had no release notes, so a person had to leave IoF to see what their version changed. The release notes say nothing of a project, as the guides do not, so reading them with no key gives away nothing a signed-out visitor cannot already see: each guide's links name the version's tag.

## Alternatives

**A requirement of their own.** The release notes are built in, served and read as the guides are, under the same rule that they say nothing of a project, so they belong with the guides' requirement. They are not a guide: the [design's decision](../../../design/ui/decisions/2026-12-19-release-notes-and-a-wider-docs-page.md) serves them by a route of their own.
