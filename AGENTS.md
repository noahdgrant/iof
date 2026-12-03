# IoF

IoF (Internet of Flags) turns new firmware behaviour on and off on IoT devices. `README.md` says what it is. It does not say how far the build has got; the issues under the MVP milestone do. Do not add a status or progress line to it.

- **What is decided**: `requirements/iof/v1.md` says what the MVP must do, and each file under `design/` says how. They are approved and frozen. Change one by writing its next version (`v1.1.md`, `v2.md`) and a line in its `changelog.md`; edit an approved file only to change its Status. Requirement IDs (`IOF-n`) are never renumbered or reused. A design and a commit cite the IDs it answers.
- **Language**: the words in the Terms section of `requirements/iof/v1.md` (flag set, report, operator, firmware developer, integrator, connector, device server, check-in). Use them in code, docs and issues, and do not copy their definitions elsewhere.
- **Coding standards**: `.nightshift/coding-standards.md` (any language), then the rules below.
- **Checks**: `scripts/check.sh` checks that every requirement ID a document cites exists and that every relative link resolves. `.nightshift/check` runs it. It also runs the Rust checks for `server/` (`cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`) on the toolchain `server/rust-toolchain.toml` pins. It runs a plain CMake build and test of the C agent core on Linux. It runs the same Rust checks and `cargo deny` for the connector conformance suite in `connectors/conformance`, its own Cargo workspace, which takes the toolchain through a `rust-toolchain.toml` symlink to the server's and the licence policy from `server/deny.toml`; its tests need the `cddl` tool. It builds and tests the Leshan connector in `connectors/leshan` with `./mvnw verify`. It tests the Python example connector in `connectors/python-example` with `python3 -m unittest`, which needs only the standard library. When `ZEPHYR_BASE` names a Zephyr 4.3 workspace (made by `scripts/zephyr-workspace.sh`), it also checks the Zephyr package with `scripts/check-zephyr.sh`; in CI the `Zephyr` job runs that script instead. With a Zephyr workspace it also runs the end-to-end test, `scripts/test-end-to-end.sh`: the agent on `native_sim` in `tests/end-to-end/device`, the Leshan connector and the server, on LwM2M 1.0 and 1.1, dropping each datagram in turn; in CI the `End to end` job runs it.
- **Commits and PRs**: titles are Conventional Commits (`type(scope): subject`).

## Rules

- **No one's employer appears here.** Nothing in this repository, its issues, commits or pull requests may name the owner's employer or its products, hardware, documents or accounts. Describe a first-party fact generically or leave it out.
- **The consumer decides.** A value that depends on a product, such as a timeout, a size, a storage budget or an object ID, is set by the firmware developer or the operator. IoF sets no fixed maximum on flags or devices, and no default where a wrong default would be unsafe.
- **No estimates.** Do not write durations or numbers of people in issues, documents or commits.
- **The agent core has no Zephyr.** Nothing in `agent/core` uses a Zephyr include, a `CONFIG_` option or a kernel call. Zephyr belongs in `agent/zephyr`, which depends on the core and never the reverse.
- **Messages are defined once.** The flag set and the report are defined in `protocol/iof.cddl`. The Rust and C code is each checked against that file and the shared test vectors in `protocol/`.
- **Off is the safe state.** When IoF cannot tell what a device should run, the device runs with the flag off.
- **Flags are on or off.** They enable new behaviour and carry no other value.
