# IoF

IoF (Internet of Flags) turns new firmware behaviour on and off on IoT devices. The issues under the MVP milestone say how far it has got; never add a status line to `README.md`.

- **What is decided**: `requirements/iof.md` says what IoF must do, and `design/<area>.md` how each area works now. Edit them in place; a person merges every change. Designs and commits cite the IDs they answer. Requirement IDs (`IOF-n`) are never renumbered or reused; a changed requirement keeps its ID.
- **Decisions**: each is an ADR, `design/<area>/decisions/<date>-<topic>.md` (`requirements/iof/decisions/` for requirements), never numbered. It cites the IDs it answers and has a Status: Proposed, Accepted, Rejected, or Superseded by a link to its replacement. Once Accepted only its Status changes. The numbered documents that came before are in git history (`git show e9ac8f4:design/server/changelog.md`).
- **Language**: use the Terms of `requirements/iof.md` in code, docs and issues; do not copy their definitions.
- **Coding standards**: `.nightshift/coding-standards.md`, then the Rules below.
- **Checks**: `scripts/check.sh` runs every part, `scripts/check.sh <part>...` the parts named, `--list` lists them, and `.nightshift/check` runs the parts your change affects. Run the full check in the background, follow `.check.log`, and never rerun one still running. Before running a part, read its `scripts/checks/<part>/how-to-run.md`. Before adding or moving a file, a check or a CI job, read [How to run](docs/agents/how-to-run.md#add-or-move-a-file-a-check-or-a-ci-job).
- **Commits and PRs**: Conventional Commits titles (`type(scope): subject`). After changing a PR's base, close and reopen it or push to it, or `Closes a unit` fails.

## Rules

- **No one's employer appears here**: not in the repository, its issues, commits or pull requests, nor its products, hardware, documents or accounts. Describe a first-party fact generically or leave it out.
- **The consumer decides.** A value that depends on a product, such as a timeout, a size, a storage budget or an object ID, is set by the firmware developer or the operator. No fixed maximum on flags or devices, and no default where a wrong one would be unsafe.
- **No estimates**: no durations or numbers of people in issues, documents or commits.
- **The agent core has no Zephyr**: no Zephyr include, `CONFIG_` option or kernel call in `agent/core`. `agent/ports/zephyr` depends on the core, never the reverse.
- **Messages are defined once**, in `protocol/iof.cddl`. The Rust and C code are each checked against it and the test vectors in `protocol/`.
- **Off is the safe state.** When IoF cannot tell what a device should run, the flag is off.
- **Flags are on or off** and carry no other value.
- **Tests are private to their package.** Test code another package uses goes through a feature (`iof-protocol`'s `test-support`) or a package of its own (`agent/test-support`, `server/iof-server-test-support`).
- **A library compiles in no path**: library code never uses `env!("CARGO_MANIFEST_DIR")`, since sccache shares builds across checkouts; find the file at run time, as `iof_protocol::vectors::path` does. Tests, examples and build scripts may.
