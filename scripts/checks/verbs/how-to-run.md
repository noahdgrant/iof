# The verbs part

Run it alone: `scripts/check.sh verbs`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- `python3`. No network, no Node.js and no build: it reads the sources.

When it fails, name the action with the verb [the web UI design](../../../design/ui.md#one-set-of-verbs) gives it. A label that starts with a replaced word used as a noun, such as "Change log", goes in `NOUNS` in `scripts/check-verbs.py`. A form field's `label=` is not read, as it names the value the field takes: a component that wraps a field goes in `FIELDS` there.
