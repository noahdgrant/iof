# The ui part

Run it alone: `scripts/check.sh ui`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- Rust, through rustup, with the `wasm32-wasip2` target (`rustup target add wasm32-wasip2`), and a C compiler.
- A `python3` on `PATH` that has `venv` (`python3-venv` on Debian and Ubuntu).
- What the [web part](../web/how-to-run.md) needs to build the web application, which the server it drives embeds.
- The network on the first run, for Playwright and Chromium. Playwright goes into the environment the checks share (`scripts/python-env.sh`): `IOF_PYTHON_ENV`, or `~/.local/share/iof/venv`.
- Chromium's system libraries. The part installs them only in CI. Where Chromium does not start for want of a library, run the part once, then install them with the Playwright it kept:

  ```sh
  sudo ~/.local/share/iof/venv/bin/playwright install-deps chromium
  ```

## Side by side

The tests run side by side, each with an `iof-server` of its own. `IOF_UI_JOBS` says how many run at once, one for each of the machine's cores when it is unset; lower it on a busy machine: `IOF_UI_JOBS=4 scripts/check.sh ui`.

The screenshots are in `tests/ui/screenshots`, in a folder for each test under its file's, and those of failed tests under `failures`.

## Task tests

`tests/ui/test_web_tasks.py` does real tasks with only what the pages show, each within its budget of pages, and `tests/ui/test_tasks_doc.py` holds them to the Tasks table of the [web UI design](../../../design/ui.md#tasks). A change that adds a page to a task fails its test, naming the pages: bring the step back, or raise the budget in the test and the design together.
