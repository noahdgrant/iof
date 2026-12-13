# The ui part

Run it alone: `scripts/check.sh ui`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- Rust, through rustup, with the `wasm32-wasip2` target (`rustup target add wasm32-wasip2`), and a C compiler.
- A `python3` on `PATH` that has `venv` (`python3-venv` on Debian and Ubuntu).
- What the [web part](../web/how-to-run.md) needs to build the web application, which the server it drives embeds.
- The network on the first run, for Playwright and Chromium, kept under `IOF_UI_TOOLS` (`~/.cache/iof-ui`).
- Chromium's system libraries. The part installs them only in CI. Where Chromium does not start for want of a library, run the part once, then install them with the Playwright it kept:

  ```sh
  sudo ~/.cache/iof-ui/*/bin/playwright install-deps chromium
  ```

The screenshots are in `tests/ui/screenshots`.
