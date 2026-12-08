# iof-agent-sys

Raw bindings to the C agent core of [IoF](https://github.com/noahdgrant/iof), feature flags for IoT devices. Its build script compiles the core, which the package holds, with your target's C compiler.

Firmware uses the safe API over it, [`iof-agent`](https://crates.io/crates/iof-agent). [The guide](https://github.com/noahdgrant/iof/blob/main/agent/rust/README.md) says how to set the flags and settings the build needs.
