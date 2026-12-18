# Mockups for the v0.4.0 UI units

Mockups for the web UI units that came out of a review of fields, presets and how a person finds a task. The files are in `research/spikes/feedback-mockups/`; open one in a browser. Each is one page with no build step, in the look of the [LaunchDarkly-style mockup](2026-12-12-web-ui-mockups.md) and the tokens of `web/src/styles.css`. The data is made up, and nothing calls a server. A strip or button marked as the mockup's own switches views and the dark theme.

| File | Units | Shows |
|---|---|---|
| `plugin-pages.html` | [#635](https://github.com/noahdgrant/iof/issues/635) | A rail entry for each plugin that is on and has actions for the project, in place of the Plugin actions page, and a plugin's page of action forms |
| `docs.html` | [#636](https://github.com/noahdgrant/iof/issues/636), [#637](https://github.com/noahdgrant/iof/issues/637) | `#docs`: the guides in four groups. `#guide`: the quickstart with a contents list, heading links, code with a copy button, a callout and its diagram drawn |
| `fields.html` | [#639](https://github.com/noahdgrant/iof/issues/639), [#640](https://github.com/noahdgrant/iof/issues/640) | `#device-fields` under Fleet, flag fields in `#project-settings`, a flag's Details section (`#flag`, `#template`), and the refusal of choices that leave values out |
| `standards.html` | [#641](https://github.com/noahdgrant/iof/issues/641) | A project's standing exclusions, flag templates with their rollout, approval and schedule templates; `#fresh` for a project with none |
| `reach-bar.html` | [#642](https://github.com/noahdgrant/iof/issues/642) | The bar on a flag's page in seven states, each with its next step |

The mockups are a reference for layout and feel. Where one shows something its unit does not ask for, the unit decides, not the mockup.
