# The IoF agent in Rust firmware

Two `no_std` crates let a Rust firmware use the C agent core, as [the Rust bindings design](../../design/rust-bindings.md) describes: `iof-agent-sys` builds the core with your target's C compiler and declares its functions, and `iof-agent` is the safe API you use. The [Embassy samples](../../samples/embassy) run it on the STM32L476 Discovery kit and check in with IoF [over MQTT](../../samples/embassy/mqtt/README.md), with the transport in [`mqtt-link`](mqtt-link/src/lib.rs), or [over a serial link](../../samples/embassy/serial/README.md), with the transport in [`serial-link`](serial-link/src/lib.rs), and on the Qorvo DWM3001CDK [over BLE](../../samples/embassy/ble/README.md), with the transport in [`ble-link`](ble-link/src/lib.rs).

Add the safe API from [crates.io](https://crates.io/crates/iof-agent), which brings `iof-agent-sys` with it.

```sh
cargo add iof-agent
```

The transports are not on crates.io: `iof-mqtt-link`, for MQTT, `iof-ble-link`, for BLE, and `iof-serial-link`, the serial example's. A firmware that uses one takes both crates from git instead, since one build can't hold a git `iof-agent` and a crates.io one:

```sh
cargo add --git https://github.com/noahdgrant/iof iof-agent iof-mqtt-link
```

## 1. Name your flags and settings

The core takes its flags and settings when it is compiled. Declare each flag as a file in a folder of your firmware, such as `flags/`: the file's name is the flag's name and its extension is the kind, `live` or `restart`. The file may be empty or say what the flag is for.

```
flags/
  new-filter.live
  new-modem.restart
```

Set the folder and the settings in your firmware's `.cargo/config.toml`; IoF chooses none of them, and the build stops when one is missing:

```toml
[env]
IOF_FLAGS_DIR = { value = "flags", relative = true }
IOF_CONTACT_LIMIT_S = "604800"
IOF_CONTACT_SAVE_S = "3600"
IOF_SET_SLOT_SIZE = "1024"
IOF_SET_PIECE_SIZE = "128"
IOF_RECEIVE_BUFFER_SIZE = "1024"
```

The flags are sorted by name, so two branches that each add a flag file never conflict. The build stops, naming the files, when a name is not a letter followed by letters, digits, `.`, `_` and `-`, when an extension is not a kind, or when two names make one constant, such as `a-b` and `a_b`, or have the same identifier, the 32-bit hash that a flag set carries in place of the name. A flag's file may state a condition on which the agent confirms it, `confirm-after-seconds 86400`, `confirm-after-boots 3` or both, and `IOF_CONFIRM_AFTER_S` and `IOF_CONFIRM_AFTER_BOOTS` state one for every flag whose file states none; a build with any condition sets `IOF_CONFIRM_SAVE_S`, how often in seconds the counted time is saved. The [agent design](../../design/agent.md#confirming-by-condition) says what counts. A firmware that prefers a list sets `IOF_FLAGS = "new-filter:live,new-modem:restart"` instead, and never both.

`IOF_CONTACT_LIMIT_NEVER` and `IOF_READ_MARKS_IN_FLASH` turn on with any value but empty. The design's Building the core section says what each one means. Each flag becomes a constant: `new-filter` is `iof_agent::flags::NEW_FILTER`.

The core is compiled by the C compiler the `cc` crate picks for your target, such as `arm-none-eabi-gcc` for `thumbv7em-none-eabihf`. `CC_<target>` and `CFLAGS_<target>` choose another.

## 2. Fill in the platform

Implement `iof_agent::Platform` for your device: a record store whose writes survive a power cut, the P-256 signature check, the crash test, uptime, a lock and whether the caller runs in an interrupt. Give the agent `iof_agent::RETAINED_WORDS` words of memory that a reset leaves as it was. The example's `src/platform.rs` does each one.

## 3. Handle the agent's calls

Implement `iof_agent::App` and name it once with `iof_agent::app!(Firmware)`. Every handler is required, `restart_pending` too.

## 4. Start it

```rust
static AGENT: StaticCell<Agent<MyPlatform>> = StaticCell::new();

let agent = AGENT.init(Agent::new(platform, retained, config));
agent.start()?;
if iof_agent::is_on(iof_agent::flags::NEW_FILTER) { /* the new behaviour */ }
```

On an error every flag stays off. Call `iof_agent::tick()` at intervals, and let your transport call `receive`, `contact`, `take_report` and `report_delivered`. To report facts about the device, call `iof_agent::set_fields` after each start with the values of the [fields devices report](../../design/fields/decisions/2026-12-10-fields-devices-report.md).

## MQTT

`iof-mqtt-link` is ready for any MQTT client, on MQTT 3.1.1 or 5: it knows no client and no executor. It keeps the topics of the [MQTT connector](../../connectors/mqtt/README.md). Start the agent, make a `Link` with your topic root, your device ID and your buffers (neither setting has a default), and then:

- subscribe your client, at QoS 1, to `flag_set_topic` and `refusal_topic` on every connection, before you check in;
- pass what arrives on them to `receive`;
- publish each message that `check_in` or `report_send` hands you, at QoS 1 and not retained, when your own policy says;
- call `published` on the PUBACK of the latest one, and `gave_up` when your client gives it up, after a lost connection or an MQTT 5 PUBACK of 0x80 or more.

The sample's [`session.rs`](../../samples/embassy/mqtt/src/session.rs) makes these calls with [rust-mqtt](https://github.com/obabec/rust-mqtt), and runs on the STM32L476 Discovery kit.

## BLE

`iof-ble-link` is the [BLE design's](../../design/ble.md) GATT service on [TrouBLE](https://github.com/embassy-rs/trouble), over the framing every BLE transport shares. It is generic over the radio controller: you build the controller and the host stack, and it needs no more of them than a `PacketPool` and a GATT connection. Start the agent, make a `Link` with your device ID and your two buffers, the largest flag set and the largest report (neither setting has a default), and then:

- add the service to your attribute table with `Gatt::add`, which takes `ATTRIBUTES` attributes of room;
- advertise it with `advertising_data` and the advertising interval you choose, when your own policy says a device may be reached;
- hand each connection to `serve`, which runs the contact until the gateway goes, and signal the `Signal` you gave it when the agent has a report to send;
- call `iof_agent::tick`.

Its tests run the framing and the contact rules against the real core on a computer. The sample, [`samples/embassy/ble`](../../samples/embassy/ble/README.md), puts it on the nRF52833 with Nordic's SoftDevice Controller, whose licence the sample's README says. It has not been run on a board.

## Run an example

The [MQTT sample's README](../../samples/embassy/mqtt/README.md), the [BLE sample's](../../samples/embassy/ble/README.md) and the [serial sample's](../../samples/embassy/serial/README.md) each go from nothing to an LED that `iof` turns on.

## When a core header changes

The bindings in `iof-agent-sys/src/bindings.rs` are generated by `bindgen`, which needs `libclang`, and a test fails when they no longer match the headers. Write them again with:

```sh
IOF_WRITE_BINDINGS=1 cargo test -p iof-agent-sys --test bindings
```

The transports' bindings to the headers of the C they share are checked the same way, and written again with `-p iof-mqtt-link`, `-p iof-ble-link` or `-p iof-serial-link`.

## Crash and power-cut tests on the board

[`tests/board-crash-embassy`](../../tests/board-crash-embassy) is the sample's platform with a test firmware on top: it takes a signed flag set, then ends its boot as the board's console tells it to. `scripts/test-board-crashes.sh <pi> rust` runs the crash and power-cut cases on the kit through the Raspberry Pi ([hardware tests guide](../../docs/hardware-tests.md)).
