# Web UI mockups: three directions for a new UI

Three directions for the web UI, made for [#371](https://github.com/noahdgrant/iof/issues/371). The files are in `research/spikes/web-ui-mockups/`; open one in a browser. Each is one page with no build step; its fonts load from Google Fonts. The fleet, people and flags are made up, and nothing calls a server.

| File | In the style of | Try |
|---|---|---|
| `linear-style.html` | Linear: dense, dark, keyboard first | `Ctrl K`; `J`, `K` and `Enter` in the list |
| `vercel-style.html` | Vercel: spacious, monochrome, tabbed | The Targeting tab of a flag |
| `launchdarkly-style.html` | LaunchDarkly: a table and ordered targeting rules | Flip a group on a flag, then Review and save |

A flag's page opens directly with its key after `#`, such as `linear-style.html#adaptive-sampling`.

## The direction chosen

The LaunchDarkly-style flag page, whose ordered rules show why a device gets a flag or doesn't, with the Linear-style speed: keyboard shortcuts, the command palette and a dense list. The design and its decision record are still to be written.

The mockups are a reference for layout and feel, not a specification. They show things IoF does not have yet, such as device counts per flag, revert reasons grouped by flag, search and paging, change comments and cloning.
