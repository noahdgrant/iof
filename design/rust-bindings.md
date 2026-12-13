# Rust bindings to the C agent core

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all how a Rust firmware fills in the platform |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | `agent/rust`, [`samples/embassy/serial`](../samples/embassy/serial), [`tests/board-crash-embassy`](../tests/board-crash-embassy) |
| Related | [Agent design](agent.md) |

Approved by Noah Grant, from the interview of 2026-12-04, and by the decision of 2026-12-10 on where the sample and the crash test firmware live.

## Summary

Two `no_std` crates let a Rust firmware use the C agent core: `iof-agent-sys` builds the core with the firmware's C compiler and declares its functions, and `iof-agent` wraps them in a safe API whose traits the firmware implements in Rust. There is still one core, so the crash and revert logic exists once. The cost is a second way to configure the core's build, and bindings that must follow each change to the core's headers.

## Problem

Firmware written in Rust can't use the agent today: the core is C, and its only package is Zephyr's (IOF-124, IOF-156). Rewriting the core in Rust would give two copies of the logic that decides what a device runs after a crash, which is the part of IoF that must not differ between platforms. Decided by Noah Grant, 2026-12-04: the core stays C, and Rust gets bindings to it, with no rewrite and no spike on one.

## Requirements

### Goals

- IOF-156, IOF-124: a Rust firmware calls every function of `agent/core/include/iof/` through the bindings, and fills in storage, retained memory, the crash test and the signature check in Rust.
- IOF-127: the bindings use the core as it is; nothing in `agent/core` changes for them.
- IOF-3, IOF-106: a flag the firmware did not declare fails its build, and so does a firmware with no handler for restart flags.
- IOF-51, IOF-52, IOF-129 to IOF-131: the firmware developer sets the contact limit, its save interval and the storage sizes; the bindings set none.

### Non-goals

- **A transport in the bindings.** The serial one is in the [agent design](agent.md#serial-example-transport), and MQTT and BLE are in the [transports design](transports.md).
- **A Rust port of the core** (IOF-124), decided against.
- **Publishing the crates to crates.io.** The `-sys` crate builds sources from outside its own folder, which a published package can't do; a later change packs them.

## Constraints

| Constraint | Source |
|---|---|
| The core takes its flags and settings as C macros when it is compiled | [Agent design](agent.md), Firmware interface |
| The core keeps the `iof_config` it is given, and the platform and keys it points to, for as long as it runs | `agent/core/src/iof.c` |
| The core is one instance: its state is in C statics | `agent/core/src/iof.c` |
| GNU Arm Embedded GCC makes an enum as small as its values, one byte for the flag enum | `arm-none-eabi-gcc` 10.3 |
| The core decodes with zcbor 0.9.3 | `agent/zcbor.cmake` |

## Architecture

| Part | Folder | May depend on |
|---|---|---|
| `iof-agent-sys` | `agent/rust/iof-agent-sys` | The core's sources, zcbor 0.9.3 (a copy in the crate) and the `cc` crate at build time |
| `iof-agent` | `agent/rust/iof-agent` | `iof-agent-sys` and `core` |
| Embassy sample (IOF-146, IOF-156) | `samples/embassy/serial` | `iof-agent`, `iof-serial-link`, Embassy and RustCrypto's `p256`; its own Cargo workspace, for the board's target |
| Crash test firmware (IOF-25, IOF-26, IOF-27) | `tests/board-crash-embassy` | The sample's `src/platform.rs` and `memory.x`, and `iof-agent`; its own Cargo workspace, for the board's target |

The two crates are one Cargo workspace, on the toolchain `server/rust-toolchain.toml` pins.

## Design

### Building the core

`iof-agent-sys`'s build script compiles the core's sources, as `agent/core/sources.cmake` lists them, and zcbor's decoder with the `cc` crate. `cc` picks the C compiler for the target being built, such as `arm-none-eabi-gcc` for `thumbv7em-none-eabihf`, and adds that target's CPU and float flags, so the core is built by the firmware's own toolchain. `CC_<target>` and `CFLAGS_<target>` choose another.

The build script reads the firmware's flags and settings from environment variables, which a firmware sets in its `.cargo/config.toml` under `[env]`:

| Variable | Meaning |
|---|---|
| `IOF_FLAGS` | The declared flags in order, as `name:live` or `name:restart`, separated by commas: `new-filter:live,new-modem:restart` |
| `IOF_CONTACT_LIMIT_S`, `IOF_CONTACT_SAVE_S`, `IOF_CONTACT_LIMIT_NEVER` | As the core's macros of the same names |
| `IOF_CONFIRM_AFTER_S`, `IOF_CONFIRM_AFTER_BOOTS`, `IOF_CONFIRM_SAVE_S` | As the core's macros of the same names ([confirming by condition](agent.md#confirming-by-condition)) |
| `IOF_SET_SLOT_SIZE`, `IOF_SET_PIECE_SIZE`, `IOF_RECEIVE_BUFFER_SIZE` | As the core's macros of the same names |
| `IOF_READ_MARKS_IN_FLASH` | Set, to any value but empty, to keep read marks in flash |

In place of `IOF_FLAGS`, a firmware may name a folder of flag files in `IOF_FLAGS_DIR`, which the build script reads by the [agent design](agent.md#firmware-interface)'s rules, a file's own condition included. A list in `IOF_FLAGS` has only the condition for every flag.

From `IOF_FLAGS` it writes the C flags header the core includes, and the Rust constants for the same flags in the same order. A flag's Rust and C name is its name in capitals with `-` and `.` as `_`: `new-filter` is `NEW_FILTER`. A name that does not make an identifier, or a repeated name, stops the build. A setting left unset or empty is passed to the core unset, as `[env]` can't unset a variable, so the core's own `#error` stops the build: IoF chooses no value.

The core is compiled with `-fno-short-enums`, so each enum passed by value is a full `unsigned int` on every target, the width the bindings declare.

### Bindings

`src/bindings.rs` is generated by `bindgen` from `agent/core/include/iof/core.h` and committed. The firmware's build needs no `libclang`. The flag enum, the flag table and the restart handler differ by firmware, so they are left out of the generated file and declared from `IOF_FLAGS`.

The bindings are checked two ways:

- **Against the headers.** A test of `iof-agent-sys` runs `bindgen` again and fails when its output differs from the committed file, naming the command that writes it. A change to a header that is not carried into the bindings fails the checks.
- **Against the target.** A C file compiled with the core asserts that the flag and reason enums are the width of `unsigned int`, and that `IOF_RETAINED_BYTES` for the declared flags is the size the Rust crate gives the firmware. These are checked on every build, on the firmware's own target.

### Safe API

| Rust | C |
|---|---|
| `flags::NEW_FILTER`, of type `Flag` | `IOF_FLAG_NEW_FILTER`. `Flag` can't be made from an integer, so no flag outside the list reaches the core |
| `is_on`, `confirm`, `fail` | `iof_flag_is_on`, `iof_flag_confirm`, `iof_flag_fail` |
| `receive`, `tick`, `contact`, `take_report`, `report_delivered` | `iof_core_receive`, `iof_core_tick`, `iof_core_contact`, `iof_core_report_take`, `iof_core_report_delivered` |
| `Agent::new(platform, retained, config)`, then `start` | `iof_init` |
| The `Platform` trait | `struct iof_platform`: the store, the signature check, the crash test, uptime, the lock and the interrupt test |
| The `App` trait and the `app!` macro | `iof_app_flag_changed`, `iof_app_report_ready`, `iof_app_restart_pending` |

Each C failure is a Rust error value: `iof_core_receive`'s refusal reasons, `IOF_ERR_CONFIG`, `IOF_ERR_STORE` and the report's own two.

`Agent` holds the `iof_platform` and `iof_config` the core keeps, so `start` takes it as `&'static mut`: the firmware puts it in a static cell, and nothing it points to can move or be dropped while the core runs. The platform is `&'static P` with `P: Platform + Sync`, and each trait method takes `&self`: the core calls the platform from the firmware's tasks and, with `IOF_READ_MARKS_IN_FLASH`, from interrupts, so a platform with state keeps it behind its own lock or a critical section. Retained memory is `&'static mut [MaybeUninit<u32>]`, as it holds whatever the last boot left; only the core reads it. The free functions are safe to call before `start` or from anywhere, as the C functions are: the core answers off, or `IOF_ERR_CONFIG`, before it starts, and takes the platform's lock for each change.

`App` has all three handlers and no defaults, so a firmware that leaves out `restart_pending` fails to compile whether or not it declares a restart flag. That is stricter than C, where only a restart flag needs it (IOF-106), and keeps the check out of the link. The `app!` macro defines the three C symbols once, calling the firmware's type.

`Platform::verify_p256` gets the signed message's parts as slices, in order, so a hash can be fed piece by piece as in C.

### Embassy sample

Every supported platform has its sample under `samples/<platform>/<transport>`, so a firmware developer finds them all in one place. The sample runs on the STM32L476 Discovery kit under Embassy and fills the platform in Rust:

| Platform member | Sample |
|---|---|
| Store | `sequential-storage`'s map on the last 64 KB of flash, whose writes survive a power cut |
| Signature | RustCrypto's `p256`, hashing the parts in order |
| Retained memory | A static in `.uninit`, which `cortex-m-rt` leaves as it was at reset |
| Crash test | The independent or window watchdog reset flag, or a fatal mark the panic and HardFault handlers leave in retained memory before they reset |
| Uptime | `embassy-time` |
| Lock | A critical section |
| Interrupt test | Whether the CPU is in thread mode |

It starts the agent, ticks it each second and lights an LED while a flag is on. It has no transport, so it receives no set by itself.

The crash test firmware is `tests/board-crash` in Rust, on the sample's platform. It is a test and not a sample, so it sits beside the C one, and it takes the sample's platform by path, so the two can't drift. It takes one signed flag set compiled into it, which puts two flags on trial, reads one, starts the independent watchdog and answers commands on the board's console: confirm a flag, stop feeding the watchdog, lock up the core, panic, or wait for a power cut. It prints the same lines on the same console, so `scripts/test-board-crashes.sh <pi> rust` drives it through the hardware rig as it drives the C one, and checks the same reset causes and flag states (IOF-25, IOF-26, IOF-27). Its read marks are in retained memory: the form with read marks in flash is not run on it.

## Alternatives considered

**Rewrite the core in Rust.** No C toolchain in a Rust firmware's build. It lost, as above: two copies of the revert logic.

**Run `bindgen` in the build script.** Bindings always match the headers in use. It lost because every firmware build would need `libclang`, which embedded toolchains often lack; the committed file and its test check the same thing in CI.

**Write the bindings by hand and check only struct sizes.** No `bindgen` at all. It lost because a changed function signature would build and then corrupt the call.

**Name a C flags header, as the Zephyr package does.** One format for flags. It lost because the Rust constants would then need the header parsed, and the firmware would write C.

**A `links` field and `DEP_` variables, or a features list, for the settings.** Cargo's other ways to pass settings. Features can't carry numbers, and `DEP_` variables pass settings from a `-sys` crate to its dependents, not from the firmware to it.

**Default handlers for restart flags.** Less code for a firmware with only live flags. It lost to IOF-106.

**The sample and the crash test firmware both under `agent/rust/examples`.** No files move. It lost because `samples/` would hold nothing for Embassy.

**The crash test firmware under `samples/embassy`.** Closer to the platform file it shares. It lost because it is not a program to copy.

## Failure modes and risks

| Failure | Detection | Behaviour | Reach |
|---|---|---|---|
| A core header changes and the bindings do not | The bindings test in CI | Checks fail | A change request |
| A firmware's C compiler makes a different enum width | The C assertion | The firmware's build fails | A build |
| A setting or `IOF_FLAGS` missing or wrong | The build script or the core's `#error` | The firmware's build fails, naming it | A build |
| The platform's `Sync` state is wrong, such as a lock that does not exclude an interrupt | **None** | The core's own lock is only as good as the platform's | A build |
| The firmware starts two `Agent`s | **None** | The core runs with the config of the last start; each is `'static`, so nothing dangles | A build |

## Privacy

The bindings add nothing to what the agent stores or reports.

## Security

The bindings add no input. Flag sets reach the core as bytes, as from C, and are checked by the core. The signature check is the firmware's, in Rust, and returns valid only when `verify_p256` says so; a panic in it is the firmware's crash.

## Validation

- **Host tests of `iof-agent`**, on a Rust platform with an in-memory store that can cut the power at any write: a signed set from `protocol/vectors` turns flags on, a crash reverts a flag read on trial and power loss does not, a power cut at each write of a set leaves the old set or the new one, a refusal and a report go through the safe API, and each function of the headers is called through the bindings.
- **The bindings test** above.
- **The sample** builds for `thumbv7em-none-eabihf` with `arm-none-eabi-gcc` in CI.
- **Real board:** `scripts/test-board-crashes.sh <pi> rust` runs the crash and power-cut tests of the hardware rig on the crash test firmware. It needs the board, so it runs by hand and not in CI; CI builds the firmware.

## Rollout and back-out

The crates are new and used by no firmware yet. Back-out is removing `agent/rust` and its check.

## Open questions

None.

## References

- [Agent design](agent.md)
- [bindgen](https://rust-lang.github.io/rust-bindgen/)
- [The `cc` crate](https://docs.rs/cc)
