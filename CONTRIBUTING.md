# Contributing to IoF

Ask questions in [Discussions](https://github.com/noahdgrant/iof/discussions), and report bugs and ask for features in [issues](https://github.com/noahdgrant/iof/issues/new/choose). Report a vulnerability privately, as the [security policy](SECURITY.md) says.

## Build and test

`scripts/check.sh` builds and tests the repository:

```sh
scripts/check.sh --list    # each part, with what it checks and needs
scripts/check.sh docs      # only the parts named
scripts/check.sh           # every part
scripts/check.sh --fresh   # also those that passed and have not changed since
```

Without a tool it needs, a part may skip some of its checks or it may fail. The **Checks** entry in [AGENTS.md](AGENTS.md) says how `IOF_CHECK_SKIP` leaves a part to CI. Each part's `scripts/checks/<part>/how-to-run.md` says what it needs and how to run it alone, and [How to run](docs/agents/how-to-run.md) says what holds for every part and how to try a change.

## Browser tests of the web UI

`scripts/check.sh ui` builds the web application (`web/`) and an `iof-server` with it, and drives its web UI in Chromium with Playwright (`tests/ui`), signing in through a test identity provider. The first run needs the network, to install the packages and the browser. If Chromium does not start for want of system libraries, the error says how to install them.

Each state the tests reach is saved as a picture under `tests/ui/screenshots`, a folder for each test under its file's, and a test that fails adds one under `failures`. In CI the Web UI job keeps them as the `web-ui-screenshots` artifact, linked from the job's summary: open the Web UI check of the pull request, then its summary.

## Send a change

Open an issue first: a pull request closes one. A pull request holds one commit. Give both the same [Conventional Commits](https://www.conventionalcommits.org) title, `type(scope): subject`, and end the commit's message and the pull request's description with `Closes #<number>`.

The rules for the code and the repository are in [AGENTS.md](AGENTS.md) and the [coding standards](docs/CODING_STANDARDS.md). They apply to people as much as to coding agents.

## Requirements and designs

What IoF must do is in the [requirements](requirements/iof.md), and how it does it in one design per area under [`design/`](design/), such as the [server design](design/server.md). Change one by editing it in place, and record a change to what is already built in a dated file under the design's `decisions/` folder, as [AGENTS.md](AGENTS.md) says. A new design holds its own choices.

## Words to use

Use the terms defined in the [requirements](requirements/iof.md#terms), such as flag set, report, operator and connector, in code, docs and issues.
