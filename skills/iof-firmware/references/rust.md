<!-- x-release-please-start-version -->
# Rust, such as on Embassy

Follow the [Rust guide](https://github.com/noahdgrant/iof/blob/v0.2.0/agent/rust/README.md), and copy from the [Embassy sample](https://github.com/noahdgrant/iof/tree/v0.2.0/samples/embassy/serial).

Use `cargo add iof-agent` when crates.io has the crate. When it does not, take it from git, pinned to a release tag:

```sh
cargo add --git https://github.com/noahdgrant/iof --tag v0.2.0 iof-agent
```

The settings are environment variables in `.cargo/config.toml`, the shared ones and `IOF_FLAGS_DIR`.

**The platform:** implement `iof_agent::Platform`: the record store, the signature check, the crash test, uptime and the lock. Ask where records go and how the board tells a crash from a power cut.

**The handlers:** implement `iof_agent::App`, and name it with `iof_agent::app!`. Start with `Agent::new` and `start`, and read with `iof_agent::is_on`.

**Crash:** the platform's `reset_was_crash` answers. Have the panic and `HardFault` handlers leave a mark that it reads, as the sample does, and run a watchdog.

**Transports:** the [serial link](https://github.com/noahdgrant/iof/tree/v0.2.0/agent/rust/serial-link) is ready. For MQTT, BLE or LwM2M the transport is code to write, with `iof_agent::receive`, `contact`, `take_report`, `report_delivered` and `tick`.

**Signatures:** `verify_p256` is the firmware's, such as with the `p256` crate as the sample does.

**Check:** `cargo build` for the target.
<!-- x-release-please-end -->
