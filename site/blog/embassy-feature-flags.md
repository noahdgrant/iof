+++
title = "Feature flags in Rust firmware on Embassy"
date = 2026-12-08
description = "The Rust bindings to IoF's C agent core, what you write in Rust, and how the Embassy example checks in over a serial link."
draft = true
+++

IoF (Internet of Flags) lets you ship new firmware behaviour switched off, then turn it on for the devices you choose. Its device agent core is written in C. A Rust firmware uses that same core through bindings.

This post follows the [Embassy example](../../agent/rust/examples/stm32l476-disco/README.md) for the STM32L476 Discovery kit. It lights the green LED while the flag `new-led` is on, and it checks in with IoF over the ST-Link's serial port.

## What is Rust and what is C

There are two `no_std` crates ([the design](../../design/rust/v1.1.md)):

- `iof-agent-sys` builds the C core with your target's C compiler and declares its functions.
- `iof-agent` is the safe API over them, and the one you use.

The core is not rewritten, so the logic that decides what a device runs after a crash exists once.

| The C core does | You write in Rust |
|---|---|
| Checks each flag set: which key, which device, whether it is older | The signature check itself, ECDSA P-256 |
| Decides what to store, and applies a set whole or not at all | A record store whose writes survive a power cut |
| Keeps each flag's state: on trial, confirmed, reverted | The verdict: confirm or fail |
| Reverts after a crash, using the record of what was read | The crash test, and the retained memory for that record |
| Counts powered-on time without server contact | Uptime, and the call to `tick` |
| Builds reports | The transport, and when a report goes |

The core opens no connection and has no timer or task of its own. It also needs a lock from you, and a way to tell whether the caller is in an interrupt. The protocol design sets out [how a set is checked and applied](../../design/protocol/v1.2.md#how-it-works) and [what a transport calls](../../design/protocol/v1.2.md#agent-core-and-transport). The agent design sets out [what the platform must give the core](../../design/agent/v1.6.md#platform-interface).

## Add the crates

IoF's v0.1.0 release came before the Rust bindings, so take them from git:

```sh
cargo add --git https://github.com/noahdgrant/iof iof-agent iof-serial-link
```

`iof-serial-link` is the example's transport. Leave it out if you write your own.

You also need a C compiler for your target, such as `arm-none-eabi-gcc` with newlib for `thumbv7em-none-eabihf`. The build does not need `libclang`, because the bindings are committed. A test in the repository runs `bindgen` again and fails when they no longer match the core's headers ([bindings](../../design/rust/v1.1.md#bindings)).

## Name your flags and settings

The core takes its flags and settings when it is compiled. You set them in `.cargo/config.toml`. These are the [example's](../../agent/rust/examples/stm32l476-disco/.cargo/config.toml), which show the shape and are not advice:

```toml
[env]
IOF_FLAGS = "new-led:live"
IOF_CONTACT_LIMIT_S = "604800"
IOF_CONTACT_SAVE_S = "3600"
IOF_SET_SLOT_SIZE = "1024"
IOF_SET_PIECE_SIZE = "128"
IOF_RECEIVE_BUFFER_SIZE = "1024"
```

IoF chooses none of them, and the build stops when one it needs is missing ([building the core](../../design/rust/v1.1.md#building-the-core)). If lost contact must never revert a flag, set `IOF_CONTACT_LIMIT_NEVER` in place of the two contact settings.

Each flag becomes a constant: `new-led` is `iof_agent::flags::NEW_LED`. A mistyped one does not compile, and you can't make a `Flag` from a number. A `live` flag changes while the firmware runs. A `restart` flag changes at the next start, and the agent never restarts the device itself ([IOF-86](../../requirements/iof/v2.3.md#must-have)).

## Handle the agent's calls

Implement `App` and name it once. This is the example's:

```rust
static REPORT_READY: AtomicBool = AtomicBool::new(false);

struct Firmware;

impl App for Firmware {
    // The main loop reads the flag, so it needs no word of a change.
    fn flag_changed(_: Flag, _: Reason) {}
    fn report_ready() {
        REPORT_READY.store(true, Ordering::Relaxed);
    }
    // It declares no restart flag.
    fn restart_pending(_: Flag, _: Reason) {}
}

iof_agent::app!(Firmware);
```

All three are required. C asks for a restart handler only when you declare a restart flag; the Rust trait always asks, so a firmware can't leave it out ([safe API](../../design/rust/v1.1.md#safe-api)).

## Fill in the platform

`iof_agent::Platform` is what the core needs from your device. Every method takes `&self`, and the trait needs `Sync`:

| Method | In the example's [`platform.rs`](../../agent/rust/examples/stm32l476-disco/src/platform.rs) |
|---|---|
| `store_read`, `store_write`, `store_delete`, `store_record_max` | A `sequential-storage` map on the last 64 KB of flash |
| `verify_p256` | RustCrypto's `p256`, fed the signed message part by part |
| `reset_was_crash`, `reset_handled` | A watchdog reset flag, or a mark the panic and HardFault handlers leave |
| `uptime_s` | `embassy-time` |
| `lock`, `unlock` | A critical section |
| `in_interrupt` | Whether the CPU is outside thread mode |

You also give the agent `iof_agent::RETAINED_WORDS` words of memory that a reset leaves as it was.

**Mind your panic handler.** A panic is only a crash to IoF if your crash test says so. A software reset is not one in [the example](../../design/rust/v1.1.md#embassy-example), so its handlers leave a mark first:

```rust
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    platform::reset_after_fatal_error()
}
```

## Start it, read, confirm

The agent goes in a static cell, because the core keeps pointers to it for as long as it runs ([safe API](../../design/rust/v1.1.md#safe-api)):

```rust
let config = Config {
    device_id,
    firmware_version: FIRMWARE_VERSION,
    hardware_revision: c"stm32l476g-disco",
    keys: &KEYS, // your operator's public key and its ID
};
let agent = AGENT.init(Agent::new(platform, platform::retained(), config));
if agent.start().is_ok() {
    // set up the serial port and spawn the link task
}
```

If `start` fails, every flag reads off ([startup](../../design/agent/v1.6.md#startup)). The example's main loop then does this, with the watchdog and a crash button left out:

```rust
loop {
    let on = iof_agent::is_on(flags::NEW_LED);
    led.set_level(on.into());
    // The new behaviour ran and worked, so it ends its trial.
    if on {
        iof_agent::confirm(flags::NEW_LED);
    }
    iof_agent::tick();
    Timer::after_millis(LOOP_MS).await;
}
```

A flag that has just turned on is **on trial**. A crash or watchdog reset reverts it if the firmware read it as on in that boot. So does `iof_agent::fail`, or too long without server contact once it has been read. The agent design covers [crashes and read marks](../../design/agent/v1.6.md#crash-detection-and-read-marks), [`fail`](../../design/agent/v1.6.md#firmware-interface) and [lost contact](../../design/agent/v1.6.md#lost-contact).

Lighting an LED is an easy thing to confirm. Confirm yours only after the new code has done what could go wrong.

## How it checks in

The core has no transport. [`serial-link`](../../agent/rust/serial-link/src/lib.rs) is one, written in Rust. It frames the link with the same C code as the other serial transports, and it knows no chip and no executor. Your firmware gives it each byte, writes the frames it returns, and says when a report goes.

The example does that in one Embassy task, cut down here:

```rust
#[embassy_executor::task]
async fn link_task(mut port: BufferedUart<'static>, mut link: Link<'static>) {
    let mut reported = Instant::now();
    let mut bytes = [0; 64];
    loop {
        if REPORT_READY.load(Ordering::Relaxed) || reported.elapsed().as_millis() >= REPORT_RETRY_MS
        {
            // While the last report is still on its way, this one stays asked for.
            if link.report_send() != Err(SendError::Busy) {
                REPORT_READY.store(false, Ordering::Relaxed);
                reported = Instant::now();
            }
        }
        if let Some(frame) = link.poll(Instant::now().as_millis()) {
            let _ = port.write_all(frame).await;
        }
        if let Either::First(Ok(n)) =
            select(port.read(&mut bytes), Timer::after_millis(LOOP_MS)).await
        {
            bytes[..n].iter().for_each(|&byte| link.receive(byte));
        }
    }
}
```

On the wire ([the serial protocol](../../connectors/serial-example/README.md#the-serial-protocol)):

1. The device sends `HELLO` with its device ID, here the chip's unique ID.
2. Then it sends a report when one is waiting, and otherwise a `CHECKIN` each period. The example's period is 5 seconds.
3. The [serial connector](../../connectors/serial-example/README.md) ACKs the frame and calls `iof-server`.
4. When IoF answers with a flag set, the connector sends it as a `SET` frame, and the link gives it to the core with `iof_agent::receive`.

Underneath, the link makes four calls: `receive`, `contact`, `take_report` and `report_delivered`. A transport of your own makes the same ones ([custom protocol guide](../../docs/custom-protocol.md)).

Two things to know before you copy it:

- **`contact` means the connector answered.** The link calls it on the connector's ACK, which [does not say that IoF has the frame](../../connectors/serial-example/README.md#the-serial-protocol).
- **The signature check blocks.** It runs inside `link.receive`, while the core holds your lock. In the example that lock is a critical section, so interrupts are masked and no task runs until the check ends. The example runs the chip at 80 MHz, because on the clock the chip starts on the check takes longer than its watchdog allows ([`main.rs`](../../agent/rust/examples/stm32l476-disco/src/main.rs)).

The serial link is an example. It has [no device authentication and no encryption](../../connectors/serial-example/README.md). Flag sets are signed, so the core refuses one that was altered on the way. Reports are not signed, so whoever controls a connector can report false status ([protocol security](../../design/protocol/v1.2.md#security)).

## Try it on the board

The [example's README](../../agent/rust/examples/stm32l476-disco/README.md) goes from a clone to a lit LED: make a signing key, start `iof-server`, build with your public key in `IOF_OPERATOR_KEY`, flash and start the connector. Then:

```sh
iof flag set new-led on
```

The board gets it at its next check-in. `iof device show` then reports `new-led` as `"state": "confirmed"`.

## What has been tested, and what IoF doesn't do

The repository's checks run the agent through the Rust API on a host, with an in-memory store that can cut the power. They run the serial transport against the real core, with the test as the connector. They build the example for `thumbv7em-none-eabihf`, but don't run it ([validation](../../design/rust/v1.1.md#validation)). A [script runs it on the board](../../docs/hardware-tests.md#run-the-embassy-example) by hand, and the repository records no result of such a run.

- **No flash or RAM figures for Rust.** [`scripts/footprint.sh`](../../scripts/footprint.sh) measures the agent on Zephyr only, so measure your own build.
- **No ready-made platform.** For another chip, you write `Platform`.
- **The one Rust transport is this serial example.** The Zephyr transports for LwM2M, MQTT and BLE are not part of the bindings.
- **No change before the next check-in.** A kill waits too ([how it works](../../design/protocol/v1.2.md#how-it-works)).
- **No values.** A flag is on or off ([IOF-65](../../requirements/iof/v2.3.md#wont-have)). A flag can be on for a [percentage](../../design/percentage/v1.md) of devices.
- **No firmware updates.** IoF turns on behaviour that is already in your firmware ([IOF-69](../../requirements/iof/v2.3.md#wont-have)).

## Quickstart

The [quickstart](../../docs/quickstart.md) turns a flag on and shows a simulated device change what it does, with no hardware.
