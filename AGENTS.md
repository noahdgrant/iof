# IoF

Feature flags for IoT devices. Never add a status line to `README.md`; the MVP milestone's issues say how far the build has got.

- **Requirements and designs**: `requirements/iof.md` and `design/<area>.md`, edited in place. Cite the `IOF-n` IDs a change answers; never renumber or reuse one. Record each decision as an ADR in `design/<area>/decisions/` (`requirements/iof/decisions/` for requirements); `scripts/check-docs.py` says how.
- **Words**: the Terms in `requirements/iof.md`.
- **Code**: `.nightshift/coding-standards.md`.
- **Checks**: `scripts/check.sh [<part>...]`, in the background. [How to run](docs/agents/how-to-run.md) says the rest.
- **Commits and PRs**: Conventional Commits titles.

## Rules

- Never name the owner's employer, or its products, hardware, documents or accounts.
- No durations or numbers of people in issues, documents or commits.
- A value that depends on a product is set by the firmware developer or the operator: no fixed maximum, and no default where a wrong one would be unsafe.
- Flags are on or off, and off is the safe state.
- Tests are private to their package; test code another package uses goes through a feature or a package of its own.
- Library code never uses `env!("CARGO_MANIFEST_DIR")`: sccache shares builds across checkouts.
