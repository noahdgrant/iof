# How to run

How to run and verify the repository. Read by `ns-verify`.

The checks are in `.nightshift/check`: it runs `scripts/check.sh`, which fails when a document cites a requirement ID that `requirements/iof/v1.md` does not define, or links to a file that is not there. Each part adds its own checks to that script in the change that adds the part.

## Build and run the change

Most of the code is not written yet, so a unit usually changes documents or adds the first code for a part. When the code exists:

- **Server and tool**: build and test with `cargo` from the server's folder. Run the server against a throwaway SQLite file and a key file made for the test, and call it the way an operator or a connector would, with the `iof` tool or `curl`. A signing service is faked by a small local program.
- **Agent core**: a plain CMake build and test on Linux, with the Linux test platform. The platform can cut power at any storage write and force a crash, so use it to show that a set applies whole or not at all and that the right flags revert.
- **Zephyr package**: build for `native_sim` with a Zephyr 4.3 workspace and run the same tests through the Zephyr platform layer.
- **End to end**: the server, the reference connector and the agent on `native_sim`.

## Do not

- Do not call anything proved on hardware unless it ran on a board. Power cuts, watchdog resets, lockups and flash wear on a real chip cannot be shown from a workspace. Say it is unproven and name the board test that would prove it, rather than guessing.
- Do not use a real signing key, a real device server or a real fleet to see a change working. Make a key and a fake for the test.
- Do not run `ns run`, `ns auto`, `ns triage` or `ns upgrade` against this repository's own forge to see a change working. They change real issues, labels and change requests.
