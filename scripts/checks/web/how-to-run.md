# The web part

Run it alone: `scripts/check.sh web`. [What holds for every part](../../../docs/agents/how-to-run.md#run-the-check-parts).

## Needs

- No Node.js: `scripts/fetch-node.sh` gets the release `web/.node-version` pins, kept under `IOF_WEB_TOOLS` (`~/.cache/iof-web`).
- The network, for Node.js on the first run and for the application's packages on each (`npm ci`, without their install scripts).
- Rust, through rustup, for the test of how the server's build script requires the application.

To work on the application, build it into the server with `scripts/build-web.sh`, then build the server: it serves it at `/`. A server built without it says so there.

## Format and lint

Prettier formats the application, with the line length `web/.prettierrc.json` sets, and the part fails on a file it would change: `npm run format` in `web/` writes them. ESLint lints it with the rules in `web/eslint.config.js`, and `npm run lint` runs it alone. Neither is left to review, so a change's style is the formatter's.
