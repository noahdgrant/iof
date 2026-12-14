# Review

What review reads hardest and leaves out. Read by `ns-review`.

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
