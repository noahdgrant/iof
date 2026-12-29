# IoF

- **Requirements and designs**: `requirements/iof.md` and `design/<area>.md`, edited in place. Cite the `IOF-n` IDs a change answers; never renumber or reuse one. A new design holds its own choices and their reasons, with no ADR. Most later changes, such as to wording, layout, colour or a control, only edit the design. Write an ADR only when a change to a requirement or to a design already built is costly to reverse, or rejects an alternative someone would likely propose again; if unsure, write none and ask. It goes in `design/<area>/decisions/` (`requirements/iof/decisions/` for requirements); `scripts/check-docs.py` says how. ADRs record engineering decisions, not which guides exist or what they say: taking such content out of a requirement keeps its ID and needs no ADR.
- **Words**: the Terms in `requirements/iof.md`.
- **Coding standards**: `docs/CODING_STANDARDS.md`.
- **Checks**: `scripts/check.sh [<part>...]`, in the background. [How to run](docs/agents/how-to-run.md) says the rest. `.nightshift/check` holds the command that runs the quick ones, which pass before a change is done. Run those as `ns check`, the only run the hook at a session's end counts.
- **Titles**: the title of a commit is a Conventional Commit, `type(scope): subject`, and its change request has the same title.
- **Issues**: each change closes an issue, with the line `Closes #<number>` in its commit's body and at the end of its change request's. With no issue for the work, open one first. Only a release closes none.
- **One commit**: a change request holds exactly one commit. Amend it for a later change, and rebase onto the base branch instead of merging it in.
- **Drafts**: open a change request as a draft, which runs the quick checks; marking it ready runs them all.
- **Stages**: a change goes from intent to spec, plan, build, review and ship. Each stage has a skill, `ns-sdlc-<stage>`, and a small change can start at build. Load `ns-sdlc-ship` before you open or merge a change request (a pull request).
- **Owned files**: a change to a file with an owner in `CODEOWNERS` is not merged until that owner has approved it. An agent's review or comment under the owner's account is not that approval.
- **Deploy**: `docs/agents/deploy.md` says how the project is deployed, checked and rolled back, and the skill `ns-sdlc-release` makes a release by it. Never deploy or publish without the authorization it names.

## Rules

- Never name the owner's employer, or its products, hardware, documents or accounts.
- A value that depends on a product is set by the firmware developer or the operator: no fixed maximum, and no default where a wrong one would be unsafe.
- A test passes alone and in any order: it sets up all it needs and leaves nothing another test relies on.
- A test waits for the event it needs, with a timeout that only ends a hung run. It sleeps or asserts on a duration only where time is what it tests, such as a protocol's timeout. A `pause: <why>` comment says why (`scripts/check-test-pauses.py`).
