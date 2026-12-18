# Requirements: a plugin's actions describe what they take, where they go and what they answer

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-17 |
| Author | Claude, for Noah Grant |
| Design | [plugins design](../../../design/plugins.md#actions), [decision](../../../design/plugins/decisions/2026-12-17-action-descriptions.md) |
| Requirements | IOF-393, IOF-394, IOF-395, IOF-196, IOF-59, IOF-44, IOF-227, IOF-347 |

## Decision

A plugin's action describes what it takes, where it is offered and what it answers, and says whether it changes anything. `iof`, the web UI and the MCP server offer each action of a plugin on in the project from that description alone (IOF-393). The server holds a request's body to what the action takes before the plugin sees it (IOF-394), and holds an action that says it changes nothing to that (IOF-395).

IOF-393, IOF-394 and IOF-395 are new. IOF-59, IOF-44 and IOF-227 keep their wording: an action a plugin adds is an operator action, which they already cover, and these say how a plugin written outside IoF meets them. IOF-196 keeps its wording; the interface gains a version for it. IOF-347 is met by IOF-393 for the lookup plugin's actions, with no code of its own in each surface.

## Context

An action was described by its name, description and what it needs. Neither the web UI nor `iof` could build a form for an action it did not know: `iof plugin act` took raw JSON, the web UI could run no plugin's action but the rollout schedules plugin's, through pages of their own, and the MCP server offered only the generic `actPlugin` tool. A plugin written outside IoF reached no operator surface but the API, and every plugin shipped with IoF needed code of its own in each.

## Alternatives

**Code for each plugin in each surface.** What rollout schedules has. It does not reach a plugin written outside IoF, and each new plugin costs three changes outside it.

**Describe the input only.** A surface could build a form but could show only JSON of the answer, and could not tell where to put the form.
