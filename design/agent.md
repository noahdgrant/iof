# A portable device agent that reverts bad flags, with a Zephyr port

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all crash detection and storage |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | [`agent/core`](../agent/core), [`agent/ports`](../agent/ports), among them [`agent/ports/zephyr`](../agent/ports/zephyr/README.md) |
| Related | [Protocol design](protocol.md), [follow-up research](../research/2026-11-18-iot-feature-flags-followups.md) |

## Summary

A C agent core holds all flag behaviour and depends on no operating system; a Zephyr package supplies storage, signature checks, crash detection and the LwM2M transport. It is built now because the revert behaviour is IoF's least proven part. It costs a platform interface to maintain, a flash area and RAM the developer must set aside, and work in the developer's fatal error handler.

## Problem

A bad flag can break a device nobody can reach. The research found Zephyr parts that help, such as watchdogs and reset causes, but nothing that confirms or reverts a runtime setting ([follow-up research](../research/2026-11-18-iot-feature-flags-followups.md), section 2.5, a negative finding). MCUboot's confirm and revert covers whole firmware images.

## Requirements

### Goals

- IOF-127: the core compiles and passes its tests with a C compiler on Linux, with nothing from Zephyr.
- IOF-2, IOF-3, IOF-85, IOF-131, IOF-132: firmware declares flags when building and reads them without delay.
- IOF-16, IOF-17, IOF-51: a power cut at any write leaves the old flag set or the new one, in storage the developer sized.
- IOF-291 to IOF-294: the agent confirms a flag once a condition the firmware developer set holds, and says so in the report.
- IOF-24 to IOF-29, IOF-133, IOF-291: a flag stays on trial until confirmed, and a crash reverts the trial flags that boot had read, or all of them if that can't be told.
- IOF-128: the crash test can be replaced.
- IOF-30, IOF-116: a revert lasts until a retry names it.
- IOF-31 to IOF-33, IOF-92, IOF-93, IOF-129, IOF-130: lost contact reverts, counted in powered-on time.
- IOF-86, IOF-87, IOF-101, IOF-106, IOF-107: the agent reports events to firmware and leaves restarts and report timing to it.
- IOF-36 to IOF-38, IOF-90, IOF-111: sets are verified before use and refusals are explained.
- IOF-48 to IOF-50, IOF-84, IOF-102, IOF-123: the Zephyr package builds on Zephyr 4.3, with an LwM2M transport.

### Non-goals

- **Message formats and flag state rules:** the [protocol design](protocol.md) sets them.
- **FreeRTOS and ESP-IDF ports** (IOF-60, IOF-61): the platform interface is built for them; none is written now.
- **A Rust embedded agent** (IOF-124).
- **Protection from someone with a debugger on the board:** storage and memory are trusted once on the device.

## Constraints

| Constraint | Source |
|---|---|
| The core has no Zephyr dependency | IOF-127 |
| The agent never restarts the device | IOF-86 |
| Zephyr's default fatal error handler halts the system | [Zephyr 4.3 `kernel/fatal.c`](https://github.com/zephyrproject-rtos/zephyr/blob/v4.3.0/kernel/fatal.c) |
| Reset causes may accumulate until cleared, and some chips report none | [Zephyr 4.3 `hwinfo.h`](https://github.com/zephyrproject-rtos/zephyr/blob/v4.3.0/include/zephyr/drivers/hwinfo.h) |
| An NVS item can't be larger than one of its sectors | [Zephyr 4.3 `nvs.c`](https://github.com/zephyrproject-rtos/zephyr/blob/v4.3.0/subsys/fs/nvs/nvs.c) |

## Architecture

```mermaid
flowchart TD
    F[Firmware] -->|read, confirm, fail| C[Agent core]
    C -->|events| F
    T[Transport] -->|receive, contact, delivered| C
    C -->|platform interface| P[Platform layer]
    subgraph Zephyr package
        T
        P
    end
```

| Part | Folder | May depend on |
|---|---|---|
| Agent core | `agent/core` | C99 and [zcbor](https://github.com/NordicSemiconductor/zcbor) |
| Test platform, in memory | `agent/test-support/platform` | Core, the standard library and OpenSSL 3 libcrypto, for real P-256 signature checks |
| Zephyr package (IOF-48, IOF-127) | `agent/ports/zephyr` | Core and Zephyr |
| Serial example framing (IOF-83, IOF-146) | `agent/core` | C99 alone |
| Serial example transports (IOF-83, IOF-146) | `agent/ports/zephyr`, `agent/ports/freertos-common`, `agent/ports/threadx`, `agent/ports/baremetal` and `agent/ports/posix` | Core, the framing, and the package or layer of the port it is in |

Dependencies point only towards the core. CI builds the core with no Zephyr on the machine, and fails on a Zephyr include, `CONFIG_` option or kernel call in `agent/core`.

Code that connects the core to the outside world is in one place, `agent/ports`, beside the ports to other platforms. `agent/` holds the core, the ports, the Rust bindings and the build files; the fuzz tests are in `tests/fuzz`, and nothing that reads as a second samples folder. The Zephyr module definition, `zephyr/module.yml` at the top of the repository, names `agent/ports/zephyr`, so an application that takes IoF through its `west.yml` builds unchanged. The serial transports that ship in a port are supported ones (IOF-323, [transports design](transports.md)), and the custom protocol guide works through one as its example. Each of its transports is in the port of the platform it runs on, as the Zephyr package's LwM2M transport is, and its framing, which needs no platform, is in the core.

## Design

### Firmware interface

Each flag is one file in a folder of the firmware, and its name is written once, as the file's name:

```
flags/
  new-filter.live
  new-modem.restart
```

The extension is the kind, `live` or `restart` (IOF-85). The file may be empty, or hold comments saying what the flag is for and a condition on which the agent confirms it (Confirming by condition). A small generator, which the build runs, reads the folder and writes the header the firmware names as `IOF_FLAGS_HEADER`. It lists the flags sorted by name, in byte order, and expands the same X-macro a firmware could write by hand:

```c
#define IOF_GENERATED_FLAGS(X)                \
    X(NEW_FILTER, "new-filter", IOF_LIVE)     \
    X(NEW_MODEM,  "new-modem",  IOF_RESTART)
IOF_DEFINE_FLAGS(IOF_GENERATED_FLAGS)
```

A flag's C name is its name in upper case with each character a C name can't hold turned into `_`: `new-filter` is `IOF_FLAG_NEW_FILTER`. A valid name is a letter followed by letters, digits, `.`, `_` and `-`. The build fails, naming the files, when a name is not valid, when an extension is not a kind, when two flags make one C name (`a-b` and `a_b`, or `a.live` and `a.restart`), and when the folder holds no flag. Order does not matter on the device, which matches stored flag records by name (v1.3, Storage), so sorting is safe, and the numbers of the flags may change when a flag is added in the middle, as they may when a firmware update adds a flag to the X-macro. Two branches that each add a flag add two files, so they merge with no conflict, where both used to edit the last line of one list. Neither IoF nor the agent sets a maximum number of flags (IOF-4), and a mistyped flag still fails the build (IOF-131).

Every build of the agent takes the folder: the core's CMake and the samples through `iof_declare_flags(<target> <folder>)` in `agent/core/iof_flags.cmake`, the Zephyr package through `CONFIG_IOF_FLAGS_DIR`, the ESP-IDF component through its Kconfig option `IOF_FLAGS_DIR`, and the Rust bindings through the environment variable `IOF_FLAGS_DIR` in `build.rs`, which reads the folder itself and so applies the same rules. The X-macro stays for firmware that prefers it: a firmware that names its own header as `IOF_FLAGS_HEADER` builds as before.

```c
int  iof_init(const struct iof_config *config);   /* ID, versions, keys, buffers, platform */
bool iof_flag_is_on(enum iof_flag flag);
void iof_flag_confirm(enum iof_flag flag);        /* ignored unless on trial */
void iof_flag_fail(enum iof_flag flag);           /* ignored unless on trial */
void iof_record_fatal(void);                      /* from the fatal error handler */

/* The firmware defines these */
void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason);     /* live flags */
void iof_app_report_ready(void);
void iof_app_restart_pending(enum iof_flag flag, enum iof_reason reason);  /* restart flags only */
```

The generated header, like a hand-written list, is plain C, so no linker feature of one platform is needed. It gives one name per flag, so a mistyped reference fails the build, and a full table for reports. A restart flag's table entry refers to `iof_app_restart_pending`, so leaving it out fails the link (IOF-106).

Build settings are C macros. The core stops the build with `#error` unless `IOF_CONTACT_LIMIT_S` or `IOF_CONTACT_LIMIT_NEVER` is defined, or if `IOF_CONTACT_SAVE_S` isn't shorter than the limit. The Zephyr package fills these from Kconfig.

### Confirming by condition

A firmware developer with no confirm call for a flag yet can let the agent confirm it (IOF-292). The condition replaces `iof_flag_confirm` and no other safety (IOF-293).

| Condition | In a flag's file | For every flag |
|---|---|---|
| Powered-on seconds the flag has been on | `confirm-after-seconds 86400` | `IOF_CONFIRM_AFTER_S` |
| Boots that ended with no crash | `confirm-after-boots 3` | `IOF_CONFIRM_AFTER_BOOTS` |

- A flag may have either part or both, and with both, both must hold. A file that states either part wins whole over the condition for every flag, so the two are never mixed. Every other line of a flag file is blank or starts with `#`, and the build refuses the rest, so a mistyped setting is not read as a comment.
- IoF has no default. A flag with no condition stays on trial until the firmware confirms it (IOF-291). A firmware that writes its flag header by hand has only the condition for every flag.
- `IOF_CONFIRM_SAVE_S`, how often the counted time is saved, is required when any flag has a condition, as the wear is the developer's to weigh. Time since the last save is lost at a restart, which only makes a confirmation later.
- **Only a flag that has read on counts.** A flag whose new behaviour never ran has proven nothing, and confirming it would spare it from the revert when it first runs. Counting starts at the first tick after the read, or, for boots, with a boot that read the flag and ended before any tick.
- **Time** is the uptime between ticks while the flag is on trial and reads on. Powered-off time does not count.
- **A boot** counts at the next start when it ended with no crash, from the boot the flag first read on in. A boot whose start did not finish does not count, where retained memory tells. The first boot counts even if it ended before a tick: the next start finds the mark the read left, in retained memory or, with `IOF_READ_MARKS_IN_FLASH`, in flash. The mark counts only for the trial and the firmware version it was made under, so a boot in which a restart flag started a new trial starts no count by its mark. A power cut reverts nothing (IOF-26) and counts, except that one which erases retained memory before the first tick that finds the flag read leaves no trace of that first boot. A crash that does not revert the flag, because that boot did not read it, starts the count of boots again.
- A **firmware update** starts both counts again, and returns a flag confirmed this way to trial like any other (IOF-29). A new trial counts from nothing.
- The contact limit is applied before the condition at each tick.

The flag's record holds the counts and that the condition confirmed it, which the report carries (IOF-294, [protocol design](protocol.md#report)). The generator writes the per-flag conditions into the header as `IOF_FLAG_CONFIRMS(X)`; the Rust bindings read the files by the same rules. Zephyr takes the three settings from `CONFIG_IOF_CONFIRM_AFTER_S`, `CONFIG_IOF_CONFIRM_AFTER_BOOTS` and `CONFIG_IOF_CONFIRM_SAVE_S`, where 0 states nothing, and ticks at half the shorter save interval, also with no contact limit. ESP-IDF has the same three options.

### Platform interface

| Member | Contract |
|---|---|
| `store_read`, `store_write`, `store_delete` | Numbered records. One write is atomic across a power cut. `store_read` returns `IOF_ERR_NOT_FOUND` for a record the store does not have, and only then; any other failure, such as a record longer than the buffer, returns another error |
| `store_record_max` | Largest record the store takes |
| `verify_p256(key, parts, count, signature)` | Checks ECDSA P-256 over the pieces in order, so the core needn't join them in memory |
| `retained`, `retained_len` | Memory that keeps its contents across a restart |
| `reset_was_crash` | The crash test, replaceable by the developer |
| `reset_handled` | Called once crash reverts are saved, to clear what the test read |
| `uptime_s` | Seconds since start |
| `lock`, `unlock` | Guards changes of state |
| `in_interrupt` | Whether the caller runs in an interrupt. Needed only with `IOF_READ_MARKS_IN_FLASH` |

The platform calls `iof_core_tick()` at intervals. `iof_flag_is_on` takes no lock: it reads one byte of current values and writes one word of read marks, so it is safe in an interrupt. With `IOF_READ_MARKS_IN_FLASH`, the first read of a trial flag in a boot takes the lock to write its mark, as Crash detection and read marks describes. The core calls firmware functions only after releasing the lock, so they may call back into the agent.

### Storage

The agent has its own flash area, sized by the developer (IOF-51). Records are:

- **Set pieces**, in two slots, each piece no larger than `store_record_max`.
- **Commit record:** the active slot, length and set number.
- **One record per flag:** confirmed with the firmware version, by the firmware or by its condition, or reverted with reason and revert number, whether it was read since turning on, and whether it awaits a report. While on trial under a condition, also what the condition has counted, which takes eight more bytes that the record must fit, and whether a restart flag started this trial after the boot's start. In a build with a condition, a firmware update stamps each trial record with the new version, one write for each, so that a read under the old one is not counted.
- **Counters:** report sequence, revert number, powered-on time since contact, and the boot's [take number](protocol.md#over-a-poor-link), saved before the first report of a boot leaves.
- **With `IOF_READ_MARKS_IN_FLASH`:** a boot record, and in each flag's record the number of the boot its read mark was written in. The boot record holds this boot's number, whether its start is done, and the first boot whose marks count should it crash. A flag's record takes four more bytes, which its piece must fit; the mode adds no limit on flags beyond the store's own (IOF-4).

Every record carries a format version and checksum. A flag record also carries the flag's name and is matched to the declared flags by name, because a firmware update can reorder the list.

To apply a set, the core verifies it in the receive buffer, writes it to the inactive slot, then writes the commit record. That single write switches sets. It then **reconciles** each flag's record with the new set. Reconciling also runs at every start and gives the same result however often it runs, so a power cut after the commit is repaired.

The receive buffer must hold a whole set, so the largest set is bounded by the RAM the developer gives it (IOF-52).

### Startup

`iof_init` runs in this order:

1. Ask `reset_was_crash`. Read what the previous boot left in retained memory, then mark "startup in progress". If there was no crash, clear the read marks.
2. Load the records and verify the stored set's signature.
3. If there was a crash, revert the trial flags marked as read in the previous boot, save that, call `reset_handled`, then clear the read marks.
4. Compare the firmware version; on a change, return confirmed flags to trial.
5. Reconcile, apply version limits and publish current values. If the previous boot crashed during startup, publish every flag as off instead.
6. Clear the read marks and the startup mark.

With `IOF_READ_MARKS_IN_FLASH`, step 2 also reads the boot record and, after a crash, takes each flag's mark from its record. Before step 3 the start saves a boot number one higher, marked as starting; a start that can't save it fails. Once flags are published at step 6 it saves the boot as done; should that write fail, a crash in the boot counts as one during startup. These are the start's two flash writes. A crash of a start not saved as done, or after a boot record that is missing or damaged, publishes every flag off at step 5, as the startup mark does in retained memory, which a watchdog reset may clear.

While a crash is not yet handled, the boot record carries the boot that crashed as the first whose marks count, through any start that does not finish, so its reads still count. Once handled, the marks of that boot stay in the records but the next done boot no longer counts them; a flag they would revert again is already reverted.

Read marks count only while the crash that wrote them is unhandled. A start that does not finish leaves them in retained memory, so without the clearing at steps 1 and 3 a later crash would revert flags read in a boot that ended cleanly, or revert again for a crash already handled. Asking `reset_was_crash` at step 1 changes nothing; only `reset_handled` does.

Reads before step 6 completes return off. Step 5's fallback stops a fault in applying flags from restarting the device in an endless loop.

### Crash detection and read marks

The default Zephyr test reports a crash if the reset cause is watchdog or processor lockup, or if `iof_record_fatal` left its mark. `reset_handled` then clears both. A software restart without that mark, such as after a firmware update, is not a crash. Power loss is not a crash.

The developer's fatal error handler must call `iof_record_fatal` **and restart the device**. A halted device that is later power cycled looks like power loss. With `IOF_READ_MARKS_IN_FLASH`, `iof_record_fatal` does not return, as below.

A read is marked only when it returns on, so a flag whose new behaviour never ran can't be reverted by an intact record. `iof_flag_confirm` is likewise ignored while a restart flag waits for its restart.

Read marks for the current boot live in retained memory, after a header that identifies the flag list that wrote them. Each mark is one word holding one of two fixed patterns, read or unread. A mark with any other value is unreadable, and so are all marks under a header for a different list, as after the bootloader returns to an older image. Power loss erases them, which is harmless because it reverts nothing. If the test reports a crash and a mark is unreadable, every trial flag reverts (IOF-133).

For a chip that clears memory on a watchdog reset, the developer sets `IOF_READ_MARKS_IN_FLASH`. Approved by Noah Grant, 2026-12-03:

- **Boot number, not erasing.** Each start saves a boot number one higher, and each mark records the boot it was written in. Only marks from the boot that ended count; older ones are ignored without being erased. A boot record that is missing or damaged makes the marks unreadable, so after a crash every trial flag reverts (IOF-133); a damaged flag record clears the store, as any damage does. When the boot number is unknown, numbering starts again; an old mark that matches a new number can only revert a flag.
- **A read whose mark can't be written returns off.** If the first read of a trial flag in a boot can't write its mark (it runs in an interrupt, or the flash write fails), it returns off and marks nothing, so a crash never follows a read that went unrecorded. A later read outside an interrupt that writes the mark returns on. The platform's `in_interrupt` tells the core where a read runs.
- **A fatal error waits for the watchdog** in this mode. `iof_record_fatal` leaves no mark and does not return: it locks interrupts and waits for the watchdog to reset the device, so the handler never restarts it. The reset cause is then watchdog, which the crash test counts, so nothing needs to be written. This replaces an earlier decision to write the fatal mark to flash, which can't work: on Cortex-M, Zephyr's fatal error handler runs in an interrupt, where the store can't be written. The firmware developer must run a watchdog in this mode.
- **A read may block** while its first mark in the boot is written. Later reads in the boot don't write flash.
- **Each flag's read mark is kept in that flag's own record**, decided after a first build put marks in their own number range, which capped this mode at 4096 flags against IOF-4. The mode adds no limit on flags beyond the store's own. The first read of a trial flag in a boot rewrites that flag's record.
- **Two flash writes per start.** A start writes the boot number marked as starting, then marks it done once flags are published. A crash during startup is then still told apart from one after it on a chip that clears memory, and the next start publishes every flag as off.

Only reads of a flag on trial are marked, so a confirmed flag costs no write. A flag put on a new trial loses its mark, so only reads of the new trial count: a live flag that turns on again in the same boot, and a confirmed flag a firmware update returns to trial. A restart flag keeps a mark of the boot it is in, as its value holds for the boot; one confirmed at start and put on a new trial in the same boot is marked by its next read. A start that can't use the store saves no boot record, so a crash before the next start that does counts the reads of the boot before it, and is not told apart from a crash during startup unless retained memory survived; that can only revert a flag.

"Read since turning on", used by lost contact, is also marked in memory first and saved to flash at the next tick.

### Lost contact

The core adds elapsed time on each tick and saves it every `IOF_CONTACT_SAVE_S`. `iof_core_contact()` zeroes it, writing flash only if the saved value isn't already zero. Past the limit, the core reverts every trial flag read since it turned on. Unsaved time is lost at a restart, so a device that always restarts sooner than the save interval never reaches the limit.

### Zephyr package

| Platform member | Zephyr |
|---|---|
| Store | NVS on a dedicated flash partition |
| Signature | PSA Crypto |
| Retained memory | A `__noinit` region |
| Crash test | `hwinfo_get_reset_cause`, `hwinfo_clear_reset_cause`, and the fatal mark |
| Time and tick | `k_uptime_get`, delayable work |
| Lock | `k_mutex` |
| Interrupt test | `k_is_in_isr` |

If the chip reports no reset cause and the developer supplies no test, `iof_init` fails and every flag reads off. The LwM2M transport is as the protocol design describes it.

### Serial example transport

The worked example of the [custom protocol guide](../docs/custom-protocol.md) carries flag sets and reports over a UART, with framing and a checksum, for a device that has no IP (IOF-83, IOF-146). It changes nothing in the core: each transport calls the core as [the core's header](../agent/core/include/iof/core.h) says, and the firmware builds it beside the core and its platform's package or layer, not into them. The frames, and the connector on the other end of the link, are in the [serial connector](../connectors/serial/README.md).

| Part | Code | Tested by |
|---|---|---|
| The framing: encode a frame, and decode a stream of bytes into frames. C99 with no operating system, so every transport and sample on the link frames with it. It is not one of the core's sources (`agent/core/sources.cmake`), so a firmware builds it only beside a transport that uses it | [`iof/serial_frame.h`](../agent/core/include/iof/serial_frame.h) and `src/serial_frame.c` in `agent/core` | `agent/core/test/serial_frame_test.c`, on Linux |
| The transport on a Zephyr UART, with a thread to receive and one to send | [`iof/serial.h`](../agent/ports/zephyr/include/iof/serial.h) and `src/serial.c` in the [Zephyr package](../agent/ports/zephyr/README.md) | The end-to-end test on `native_sim`, `tests/end-to-end/serial-device` |
| The transport on FreeRTOS, on the FreeRTOS task, with one task for the link | [`iof/freertos_serial.h`](../agent/ports/freertos-common/include/iof/freertos_serial.h) and `src/freertos_serial.c` in [`agent/ports/freertos-common`](../agent/ports/freertos-common/README.md) | `agent/ports/freertos/test/serial_test.c`, on FreeRTOS's POSIX port |
| The transport on ThreadX, on the ThreadX port's transport, with one thread for the link | [`iof/threadx_serial.h`](../agent/ports/threadx/include/iof/threadx_serial.h) and `src/threadx_serial.c` in `agent/ports/threadx` | `agent/ports/threadx/test/serial_test.c`, on ThreadX's Linux port; the end-to-end test of `tests/end-to-end/threadx-serial-device` |
| The transport for a firmware with no operating system, polled from its main loop | [`iof/baremetal_serial.h`](../agent/ports/baremetal/include/iof/baremetal_serial.h) and `src/baremetal_serial.c` in the [bare metal layer](../agent/ports/baremetal/README.md) | `agent/ports/baremetal/test/serial_test.c`, on Linux |
| The transport on Linux and NuttX, over a file descriptor the firmware has opened, stepped from a thread of its choosing | [`iof/posix_serial.h`](../agent/ports/posix/include/iof/posix_serial.h) and `src/serial.c` in `agent/ports/posix` | `agent/ports/posix/test/serial_test.c`, on Linux; the end-to-end tests of the Linux sample and of `tests/end-to-end/nuttx-serial-device` on NuttX's simulator |
| The transport for Rust firmware, on the [Rust bindings](../agent/rust/README.md) and the C framing. It knows no chip and no executor: the [Embassy sample](../samples/embassy/serial/README.md) runs it in a task | [`agent/rust/serial-link`](../agent/rust/serial-link/src/lib.rs) | Its own tests, in the Rust agent's checks |

The ThreadX sample ([`samples/threadx/serial`](../samples/threadx/serial/README.md)) uses the ThreadX transport, and the Linux and NuttX samples the POSIX one.

Each C transport:

- Sends HELLO, and takes each ACK as server contact (`iof_core_contact()`).
- Does not call `iof_core_tick()`: its platform's package or layer does, with the link up or down, so a device that loses contact reverts its flags on trial (IOF-32). The POSIX platform layer ticks nothing, so the POSIX transport's step does, while its port works.
- Sends CHECKIN every `checkin_period_s`, so a flag change reaches the device at its next check-in at the latest.
- Sends the report `iof_serial_report_send()` took (on POSIX, `iof_posix_serial_report_send()`) as REPORT, and calls `iof_core_report_delivered()` when the ACK comes. When it does not come within `ack_timeout_ms`, the report stays pending for the next call.
- Gives each SET to the core. A set bigger than the transport takes is dropped like a damaged frame, and the next check-in offers it again.
- After a frame gets no ACK, sends HELLO again before the next one, in case the connector restarted.

Each port's README, or the POSIX transport's header, says how its transport differs: the threads or task it runs on, and who gives the set to the core.

## Alternatives considered

**Do nothing: ship each change as a firmware image and rely on MCUboot to revert it.** Already proven. It lost because behaviour couldn't be turned on per device without new firmware, and a revert undoes everything in the image.

**Write the core against Zephyr and port it later.** Less code now. It lost to IOF-127.

**Register flags with Zephyr's linker sections.** Flags could be declared in any file. It lost because the core would depend on Zephyr's build.

**Share the application's Zephyr settings.** No second flash area. It lost because the developer couldn't size IoF's storage separately, and large sets exceed one item.

**Confirm a flag that was never read once its time passes.** Matches the words "since the flag turned on" with less state. It lost because the first run of the behaviour would then have no revert.

**One record holding the powered-on time for every flag.** One write per interval instead of one per counting flag. It lost to the extra state: a count each flag starts from, which a damaged record or an update must keep right. The writes end once each flag is confirmed.

**Record every read mark in flash.** Works on every chip. It lost as the default to wear and a delay inside reads; it remains an option.

**A test platform that accepts or refuses every signature by a setting.** No library beyond the standard one. It lost because the shared signed vectors could then never be checked on Linux, and the bytes the core asks the platform to verify would be tested only against a fake. The core and the Zephyr package still have no OpenSSL.

**Generate the C message code.** Less handwritten parsing. It lost because generated lists need a maximum length.

**Start the agent automatically at boot.** One call fewer. It lost because firmware decides when storage and keys are ready.

**The Zephyr package in `agent/zephyr`.** No files move. It lost because Zephyr would be the one platform outside `agent/ports`, only because it came first.

**The serial transport under `samples/`.** It lost because it is not a sample: firmware builds it in, and several samples use it.

## Failure modes and risks

| Failure | Detection | Behaviour | Reach |
|---|---|---|---|
| Power cut while saving a set | Next report shows the held number | Old set stays | One device |
| Power cut after the commit | Reconcile at start | Records brought in line | One device |
| Power cut after a crash, before the revert is saved | **None** | The flag stays on trial; another crash reverts it | One device |
| A record or the stored set fails its check | Checksum or signature at start | All flags off, full report. IoF still leaves out known reverts | One device |
| Every store read fails at start | `iof_init` returns an error | All flags off; nothing is cleared, so the next start that can read keeps the records | One device |
| Set too large for flash or buffer | Size check | Refused as too large | One device |
| Chip reports no reset cause | `iof_init` returns an error | All flags off until a test is supplied | A build |
| Application clears the reset cause first | **None** | Watchdog crashes missed; the developer must replace the test | A build |
| Fatal handler halts, then power cycle | **None** | Counted as power loss; nothing reverts | A build |
| Chip clears memory on watchdog reset | Unreadable marks after a crash | Every trial flag reverts | A build, until the flash option is set |
| With marks in flash, a first read in an interrupt or whose mark can't be written | **None** | The read returns off | One read |
| Crash unrelated to a flag | Revert in the report | Read trial flags revert; an operator retries | One device |
| Fault while the agent applies flags | Startup mark after a crash | All flags off for that boot | One device |
| With marks in flash on a chip that clears memory, a fault while the agent applies flags | Boot record saved as starting | All flags off for that boot | One device |
| With marks in flash, no watchdog runs | **None** | A fatal error leaves the device stopped until it is power cycled, which counts as power loss; nothing reverts | A build |
| Firmware reads every flag at boot | Reverts of unused flags | Blame is too wide; read flags where they are used | A build |
| Restarts more often than the save interval | **None** | Contact limit never reached | One device |
| Restarts more often than the condition's save interval | Flag stays on trial in the report | A time condition never holds; a boots condition still does | One device |
| A condition shorter than the time a fault takes to appear | **None** | The flag is confirmed, and a later crash does not revert it; an operator disables it | A build |
| Agent downgrade finds newer records | Format version | All flags off, full report | One device |

## Privacy

The agent stores the flag set, flag names and states. It receives the device ID at startup and puts it in reports. It handles no location or user data.

## Security

**New entry point:** flag set bytes from the network, parsed in C. The core parses only the signature envelope before verifying, and the payload after. Public keys are compiled into the firmware. The stored set is verified again at each start. Flash records beyond the set are checksummed but not authenticated; someone who can rewrite flash can clear a revert, which is outside this design.

## Validation

- **Test platform:** every row of the protocol's state table, with a simulated power cut at each storage write and a crash at each step of startup and apply.
- **Coupling check:** the CI build and scan under Architecture (IOF-127).
- **Fuzzing** of the envelope and payload parsers.
- **Zephyr `native_sim`:** the same tests through the Zephyr port.
- **Fatal error with marks in flash:** a fatal error raised through Zephyr's fatal error handler ends in a watchdog reset that reverts the flags read as on, on the emulated Cortex-M board `mps2/an385` and on `native_sim`.
- **Real board:** watchdog, lockup and fatal error with a read trial flag (IOF-25), and power cuts that must revert nothing (IOF-26), on the board and rig below (IOF-50).

The hardware tests run on the **STM32L476 Discovery kit**, decided by Noah Grant on 2026-12-04: an STM32L476VG, a Cortex-M4F at 80 MHz with 1 MB flash, 96 KB SRAM1 and 32 KB SRAM2, a hardware RNG and no crypto accelerator. Zephyr 4.3 calls it `stm32l476g_disco`. It has no network of its own, so it runs Ethernet over its USB OTG port (CDC-NCM) to a Raspberry Pi 4, the test controller. The Pi flashes the board and reads its console through the board's ST-Link, runs the device server, and cuts the board's power by switching off its own USB ports. Nothing has to be bought. The end-to-end device builds for the board, and [the hardware tests guide](../docs/hardware-tests.md) says how to set up the rig and run its end-to-end happy path.
- **Footprint:** each release publishes, for every platform, flash and RAM, the time to check a flag set's signature and the flash writes per day with and without a change (IOF-288, IOF-289, IOF-290). `scripts/footprint.sh` measures them, with signature times from an emulator, a simulator or the measuring computer, and writes counted as the records the core writes to its store; each row of the table says which.

A release is blocked by any partly applied set, any missed revert on the board, or any revert caused by power loss alone.

## Rollout and back-out

1. Core and test platform.
2. Zephyr platform layer.
3. LwM2M transport.

Each step is testable alone. **Back-out:** an agent in the field changes only by the developer's firmware update, so a bad flag is handled by disabling it. A newer agent reads older records; an older agent that finds newer records starts with all flags off.

## Open questions

None.

## References

- [Roadmap](../research/2026-11-18-iot-feature-flags-roadmap.md)
- [Zephyr 4.3 source](https://github.com/zephyrproject-rtos/zephyr/tree/v4.3.0)
