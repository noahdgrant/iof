# Web UI: the application looks like the LaunchDarkly-style mockup

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-13 |
| Author | Noah Grant |
| Design | [web UI design](../../ui.md) |
| Requirements | IOF-166, IOF-318, IOF-322 |

## Decision

The look of the whole application, its rail, headers, tables and controls, follows the LaunchDarkly-style mockup, `research/spikes/web-ui-mockups/launchdarkly-style.html`. The rail groups pages under headings as the mockup does, and shows only the pages that exist. The colours and type are the mockup's too, darkened only where a text or a control would not reach the contrast IOF-322 asks, and the dark theme has the same layout.

Linear is followed for speed and density, not for looks.

## Context

[The first decision](2026-12-12-react-app.md) took its layout's two directions from the mockups, and the design called them a reference for feel, which left the look of the pages open.

## Alternatives

**The look of the Linear-style mockup.** Dense and dark. It was taken for speed and density only.

**The logo's colours.** Tried first. With them the pages did not look like the mockup that was chosen.

**A look of the application's own.** It lost because a mockup already shows one that works for a list of flags and a flag's rules.
