# Review

What a review of a change here must know. Read by `ns-sdlc-review`, by the risk classifier that says whether a person must look at a change before it merges, and by Claude Code's `/code-review`.

## What this is

IoF turns new firmware behaviour on and off on devices in the field. An operator runs the server themselves, and firmware developers build the agent into their products. What it must do is in the [requirements](requirements/iof.md).

## Where the risks are

- The agent, on every platform: what it accepts from the network, when it reverts, and what it writes to storage. It runs in devices nobody may be able to reach, and a fix needs a firmware update.
- The keys: the one that signs flag sets, the connector keys and the operator keys.
- The server's targeting, disabling and freezing of flags, which decide what a whole fleet runs.
- The protocol and what the server stores. Agents, connectors and installs already in use depend on both, whatever version they run.
- The workflows and scripts that build and publish a release, for every install takes what they make.

A mistake in one of these is costly, for a later release does not reach a device that is cut off, or take back a key that got out. Wording, a guide, a test or the look of the web UI is cheap: the next release fixes it.

## Where review looks hardest

- Code that handles bytes from the network, above all in the agent core: the signature envelope must be parsed before it is verified and the payload only after, and a failure must refuse the set, never apply part of it.
- Anything in `agent/core` that uses Zephyr, an operating system call or a build option of one platform.
- A storage write that assumes a power cut cannot happen between two writes, or that changes more than one record where only one write is atomic.
- Message code that is not checked against `protocol/iof.cddl` and the shared test vectors.
- A revert, or a disabled flag going off, that depends on the server being reachable.
- A fixed maximum on flags or devices, or a default where a wrong default would be unsafe. The consumer sets these.
- A signing key, a connector key or an operator key that is logged, stored where others can read it, or reachable by a route it should not reach. A connector key must reach only the check-in call.
- An edit to an Accepted decision under `design/` or `requirements/` beyond its Status, a changed requirement with no decision recorded, or a requirement ID that is renumbered or reused.
- A committed file, issue or commit message that names the owner's employer or its products, hardware, documents or accounts.
- An estimate of time or staffing in a document or issue.
- Behaviour the unit did not ask for.

## What to leave out

- Style that `cargo fmt` or `clippy` already owns.
- Wording preferences in documents, unless a sentence is wrong or says nothing a reader can act on.
- Performance at fleet sizes beyond the 100-device target, unless the unit is the load test.
