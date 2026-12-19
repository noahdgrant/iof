# Rollout schedules: the flag's preset and the presets page in the web UI

| | |
|---|---|
| Status | Superseded by [a flag's rollout](2026-12-18-a-flags-rollout.md) |
| Date | 2026-12-17 |
| Author | Claude, for Noah Grant |
| Design | [rollout schedules design](../../rollout-schedules.md#presets) |
| Requirements | IOF-387, IOF-388, IOF-59, IOF-230 |
| Issue | #615 |

## Decision

This changes the last paragraph of the [presets decision](2026-12-17-presets.md), which kept the web UI from managing presets and from knowing the flag's preset.

1. **The plugin answers which preset a flag would start from.** A `reading` action, `preset-for`, takes `flag` and answers `field`, `preset` and `reason`: the field the plugin's setting names, the preset a start with neither steps nor a preset would copy, and why there is none. `start` finds the preset through the same function, so the two can't disagree. The web UI still never reads `preset_field`; only the plugin knows its settings.
2. **The Start form picks that preset when a flag is chosen**, and says it comes from the flag's field. The operator may choose another preset or none, and the start then sends what is chosen, so what the form shows is what starts. A start with no preset chosen sends its own steps, never a bare start, so a field changed between the form and the start can't change what starts.
3. **A presets page, `/schedules/presets`,** lists the presets to whoever may read devices, and offers making, changing and removing them to whoever may set any flag for all devices, limited neither to groups nor to owned flags, which the action route holds them to. The page asks the API nothing to decide whom to offer them to beyond the person's permissions and limits the web UI already has.
4. **`iof schedule preset for <flag>`** calls `preset-for`, beside the other preset commands. The MCP server offers it through the action route, as it offers every plugin action.

## Alternatives

**The web UI reads the plugin's settings and the flag's field.** No new action, and the core's web UI then knows how one plugin reads its settings, which IOF-197 keeps out of it; and a reader of devices may not be allowed to read a plugin's settings.

**A bare start from the form when the field's preset is shown.** Fewer fields to send, and what starts is then whatever the field names at that moment, which may not be what the form showed.
