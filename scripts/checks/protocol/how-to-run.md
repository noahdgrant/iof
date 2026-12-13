# The protocol part

Run it alone: `scripts/check.sh protocol`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- `cddl`.
- `python3`. Where it lacks the packages in `scripts/requirements.txt`, the part installs them into a virtual environment of its own, kept under `IOF_PROTOCOL_TOOLS` (`~/.cache/iof-protocol`); that needs `python3-venv` on Debian and Ubuntu, and the network once.
- `xxd`.
