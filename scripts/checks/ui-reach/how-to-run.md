# The ui-reach part

Run it alone: `scripts/check.sh ui-reach`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- `python3`. No network, no Node.js and no build: it reads the sources.

When it fails, call the operation or action from `web/src`, or add it to `scripts/checks/ui-reach/unreached.txt` with the reason the web UI does not ([design/ui.md](../../../design/ui.md#every-operator-action)).
