# Rust, such as on Embassy

Follow the [Rust guide][agent/rust/README.md], and copy from the Embassy [MQTT sample][samples/embassy/mqtt], [BLE sample][samples/embassy/ble] or [serial sample][samples/embassy/serial].

Use `cargo add iof-agent` when crates.io has the crate. When it does not, take it from git, pinned to a release tag:

<!-- x-release-please-start-version -->
```sh
cargo add --git https://github.com/noahdgrant/iof --tag v0.3.0 iof-agent
```
<!-- x-release-please-end -->

The settings are environment variables in `.cargo/config.toml`, the shared ones and `IOF_FLAGS_DIR`.

**The platform:** implement `iof_agent::Platform`: the record store, the signature check, the crash test, uptime and the lock. Ask where records go and how the board tells a crash from a power cut.

**The handlers:** implement `iof_agent::App`, and name it with `iof_agent::app!`. Start with `Agent::new` and `start`, and read with `iof_agent::is_on`.

**Crash:** the platform's `reset_was_crash` answers. Have the panic and `HardFault` handlers leave a mark that it reads, as the sample does, and run a watchdog.

**Transports:** [MQTT][agent/rust/mqtt-link/src/lib.rs] is ready on the application's own MQTT client and executor, as the `iof-mqtt-link` crate. It is not on crates.io, and one build can't hold a git `iof-agent` and a crates.io one, so take both from git, at the same tag:

<!-- x-release-please-start-version -->
```sh
cargo add --git https://github.com/noahdgrant/iof --tag v0.3.0 iof-agent iof-mqtt-link
```
<!-- x-release-please-end -->

Make a `Link` after the agent starts, subscribe to `flag_set_topic` and `refusal_topic` on every connection, pass what arrives to `receive`, publish what `check_in` or `report_send` returns when the product's policy says, call `published` on the PUBACK of the latest publish and `gave_up` when the client gives it up, and call `iof_agent::tick`. Ask for the topic root and the sizes of the report and topic buffers; they and the device ID have no default. It has not been run on a board.

[BLE][agent/rust/ble-link/src/lib.rs] is ready on TrouBLE, as the `iof-ble-link` crate, taken from git the same way. It is generic over the radio controller. Make a `Link` after the agent starts, with the device ID and the buffers for the largest flag set and report (neither has a default), add `Gatt::add`'s service to the attribute table, advertise `advertising_data` at the interval the product chooses, hand each connection to `serve`, signal the `Signal` it was given when the agent has a report, and call `iof_agent::tick`. The sample runs it on an nRF52833 with Nordic's SoftDevice Controller, under a licence that allows only Nordic chips. It has not been run on a board.

The [serial link][agent/rust/serial-link] is ready too, as the `iof-serial-link` crate, taken from git with `iof-agent` the same way. For LwM2M the transport is code to write, with `iof_agent::receive`, `contact`, `take_report`, `report_delivered` and `tick`.

**Signatures:** `verify_p256` is the firmware's, such as with the `p256` crate as the sample does.

**Check:** `cargo build` for the target.

<!-- x-release-please-start-version -->
[agent/rust/README.md]: https://github.com/noahdgrant/iof/blob/v0.3.0/agent/rust/README.md
[agent/rust/ble-link/src/lib.rs]: https://github.com/noahdgrant/iof/blob/v0.3.0/agent/rust/ble-link/src/lib.rs
[agent/rust/mqtt-link/src/lib.rs]: https://github.com/noahdgrant/iof/blob/v0.3.0/agent/rust/mqtt-link/src/lib.rs
[agent/rust/serial-link]: https://github.com/noahdgrant/iof/tree/v0.3.0/agent/rust/serial-link
[samples/embassy/ble]: https://github.com/noahdgrant/iof/tree/v0.3.0/samples/embassy/ble
[samples/embassy/mqtt]: https://github.com/noahdgrant/iof/tree/v0.3.0/samples/embassy/mqtt
[samples/embassy/serial]: https://github.com/noahdgrant/iof/tree/v0.3.0/samples/embassy/serial
<!-- x-release-please-end -->
