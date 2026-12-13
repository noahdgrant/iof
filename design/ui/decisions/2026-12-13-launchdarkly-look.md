# Web UI: the application looks like the LaunchDarkly-style mockup

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-13 |
| Author | Noah Grant |
| Design | [web UI design](../../ui.md) |
| Requirements | IOF-166, IOF-318, IOF-322 |

## Decision

The look of the whole application, its rail, headers, tables and controls, follows the LaunchDarkly-style mockup, `research/spikes/web-ui-mockups/launchdarkly-style.html`. The rail groups pages under headings as the mockup does, and shows only the pages that exist. Colours stay the logo's tokens, so the mockup's blue accent is not copied, and the dark theme has the same layout.

Linear is followed for speed and density, not for looks: each flag is one line in the list.

## Context

[The first decision](2026-12-12-react-app.md) took its layout's two directions from the mockups, and the design called them a reference for feel, which left the look of the pages open.

## Alternatives

**The look of the Linear-style mockup.** Dense and dark. It was taken for speed and density only.

**The mockup's colours.** It lost because the colours of IoF are its logo's.

**A look of the application's own.** It lost because a mockup already shows one that works for a list of flags and a flag's rules.
