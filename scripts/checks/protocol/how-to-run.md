# The protocol part

Run it alone: `scripts/check.sh protocol`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- `cddl`.
- `python3` with the packages in `scripts/requirements.txt`. Where pip refuses to install into the system's Python, as on Ubuntu, use a virtual environment (`python3-venv`) and run the part with it active:

  ```sh
  python3 -m venv ~/.cache/iof-protocol
  . ~/.cache/iof-protocol/bin/activate
  python3 -m pip install -r scripts/requirements.txt
  ```

- `xxd`.
