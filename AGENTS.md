# IoF

IoF (Internet of Flags) turns new firmware behaviour on and off on IoT devices. `README.md` says what it is. It does not say how far the build has got; the issues under the MVP milestone do. Do not add a status or progress line to it.

- **What is decided**: `requirements/iof/v2.5.md` says what IoF must do: the MVP of `requirements/iof/v1.md`, kept but for what a later version replaces, and what follows it. Each file under `design/` says how. They are approved and frozen. Change one by writing its next version (`v1.1.md`, `v2.md`) and a line in its `changelog.md`; edit an approved file only to change its Status. Requirement IDs (`IOF-n`) are never renumbered or reused. A design and a commit cite the IDs it answers.
- **Language**: the words in the Terms section of `requirements/iof/v1.md` (flag set, report, operator, firmware developer, integrator, connector, device server, check-in). Use them in code, docs and issues, and do not copy their definitions elsewhere.
- **Coding standards**: `.nightshift/coding-standards.md` (any language), then the rules below.
- **Checks**: `scripts/check.sh` runs every part of the checks, `scripts/check.sh <part>...` only the parts named, and `scripts/check.sh --list` prints each part with what it checks and needs. Before running a part, read `scripts/checks/<part>/how-to-run.md`; [How to run](docs/agents/how-to-run.md#run-the-check-parts) says what holds for every part. `.nightshift/check` runs `scripts/check.sh --changed`: the parts the work in progress affects against `origin/main`, uncommitted changes included, or every part when that does not resolve. On a machine, a part says what it skips for want of a tool, and `IOF_CHECK_SKIP`, a space-separated list of parts, leaves those to CI. CI fails instead of skipping either way. On a change request CI runs only the parts whose files changed (`scripts/changed-parts.sh`); a push to `main` runs them all. A change to a file under `none` in `scripts/checks/shared-paths.txt` alone runs no part, and one to a file no pattern matches runs every part, as does one an `all` pattern there matches: how the checks run or are chosen. A change to one part's or sample's list of files runs only what it concerns and `docs`, and one to a part's `how-to-run.md` only `docs`. Each part is a directory under `scripts/checks/` that declares itself (`scripts/checks/lib.sh` says how): add a check there, not in a list elsewhere. A sample names the parts that read it in a `check-paths` file of its own, not in theirs.
- **Running the full check**: a session runs `scripts/check.sh` in the background, follows `.check.log` and waits for it to finish; it never reruns a check that is still running.
- **Commits and PRs**: titles are Conventional Commits (`type(scope): subject`).

## Rules

- **No one's employer appears here.** Nothing in this repository, its issues, commits or pull requests may name the owner's employer or its products, hardware, documents or accounts. Describe a first-party fact generically or leave it out.
- **The consumer decides.** A value that depends on a product, such as a timeout, a size, a storage budget or an object ID, is set by the firmware developer or the operator. IoF sets no fixed maximum on flags or devices, and no default where a wrong default would be unsafe.
- **No estimates.** Do not write durations or numbers of people in issues, documents or commits.
- **The agent core has no Zephyr.** Nothing in `agent/core` uses a Zephyr include, a `CONFIG_` option or a kernel call. Zephyr belongs in `agent/ports/zephyr`, which depends on the core and never the reverse.
- **Messages are defined once.** The flag set and the report are defined in `protocol/iof.cddl`. The Rust and C code is each checked against that file and the shared test vectors in `protocol/`.
- **Off is the safe state.** When IoF cannot tell what a device should run, the device runs with the flag off.
- **Flags are on or off.** They enable new behaviour and carry no other value.
