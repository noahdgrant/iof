# Platforms: one struct per chip, one layer per operating system

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all what the chip supplies and how a fatal error ends |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | [`agent/ports/chip`](../agent/ports/chip/include/iof/chip.h), [`agent/ports/freertos`](../agent/ports/freertos/include/iof/freertos.h), [`agent/ports/freertos-common`](../agent/ports/freertos-common/include/iof/freertos_task.h), [`agent/ports/threadx`](../agent/ports/threadx/include/iof/threadx.h), [`agent/ports/baremetal`](../agent/ports/baremetal/include/iof/baremetal.h) |
| Related | [Agent design](agent.md); [Protocol design](protocol.md) |

## Summary

Zephyr has a driver model, so the Zephyr package can find flash, a watchdog and a reset cause by itself. FreeRTOS, ThreadX and bare metal have none. On them the firmware developer fills in one C struct for their chip, `struct iof_chip`, with storage, retained memory, reset cause, watchdog and signature check. IoF turns that struct into the core's platform interface, and each layer adds only a lock, a clock and, under an operating system, the way it stops interrupts. This version has the struct and the layers for FreeRTOS, ThreadX and bare metal, which has no operating system and needs no lock. It costs the developer one struct per chip, and IoF ships no drivers.

## Problem

The agent core needs the platform interface of the [agent design](agent.md) and nothing else. The Zephyr package fills it from Zephyr's drivers. Requirements v2 asks for FreeRTOS (IOF-60), ThreadX (IOF-147) and bare metal (IOF-148), where a chip's flash, reset cause and crypto are whatever its vendor's code makes them, and asks that a developer port to a chip by filling in one C struct (IOF-149) and that IoF ship no vendor drivers (IOF-169).

## Requirements

### Goals

- IOF-149: the developer fills in one C struct for a chip: storage, retained memory, reset cause, watchdog and signature check.
- IOF-60: the agent runs on FreeRTOS, and its tests pass in a FreeRTOS build.
- IOF-147: the agent runs on ThreadX, and its tests pass in a ThreadX build.
- IOF-148: the agent runs on bare metal, and its tests pass in a build with no operating system.
- IOF-155: the layers are C, on the agent core.
- IOF-127: the core stays free of every operating system.
- IOF-83: a transport reaches the core through its calls alone; one works on FreeRTOS and one on ThreadX.
- IOF-31, IOF-102 do not change: the build settings the agent already asks for still have no default.

### Non-goals

- **A worked example on the STM32L476** (IOF-150): it fills in the struct with ST's HAL, in `agent/ports/chip/examples/stm32l476`. Its record store is a log whose recovery is tested on the host with a RAM flash, apart from the board.
- **Vendor drivers** (IOF-169): the developer's own code fills the struct.
- **Transports of each protocol on these layers:** the message transports below carry any of them, and the MQTT and ThreadX serial ones are in the [transports design](transports.md).

## Constraints

| Constraint | Source |
|---|---|
| The core has no operating system | IOF-127 |
| The agent never restarts the device | IOF-86 |
| FreeRTOS has no driver model, and its ports differ in how they test for an interrupt | [FreeRTOS kernel 11.3.0](https://github.com/FreeRTOS/FreeRTOS-Kernel/tree/V11.3.0) |
| ThreadX has no driver model either; its tick count is 32 bits, its mutex lets its owner take it again, and its queues carry messages of a fixed size | [ThreadX 6.5.2](https://github.com/eclipse-threadx/threadx/tree/v6.5.2.202603b_rel) |
| With no operating system there is no mutex, no thread and no tick that is the same on every chip | IOF-148 |
| The consumer sets any value that depends on the product | AGENTS.md |

## Architecture

```mermaid
flowchart TD
    F[Firmware] --> C[Agent core]
    L[Link the firmware supplies] --> T[FreeRTOS task or ThreadX transport]
    T --> C
    C -->|platform interface| X[Chip layer]
    S[Firmware's struct iof_chip] --> X
    O[FreeRTOS or ThreadX layer: lock, clock, fatal error] --> X
    M[Main loop] --> B[Bare metal layer: clock, delivery, fatal error]
    B --> C
    B --> X
```

| Part | Folder | May depend on |
|---|---|---|
| Chip layer | `agent/ports/chip` | Core |
| FreeRTOS task | `agent/ports/freertos-common` | Core and FreeRTOS |
| FreeRTOS layer | `agent/ports/freertos` | Chip layer, FreeRTOS task, core and FreeRTOS |
| ThreadX layer and transport | `agent/ports/threadx` | Chip layer, core and ThreadX |
| Bare metal layer | `agent/ports/baremetal` | Chip layer and core |

### Shared folders and platforms

Each folder of `agent/ports` is either one platform's or shared by several:

| Shared folder | What it holds | Platforms that build it |
|---|---|---|
| `agent/ports/chip` | The chip struct and, in `examples`, the STM32L476's, a computer's, a signature check in software and the MQTT client the computer samples use | FreeRTOS, ThreadX, bare metal and ESP-IDF |
| `agent/ports/freertos-common` | The agent's task on a FreeRTOS kernel, and the serial example's transport on it | FreeRTOS and ESP-IDF |
| `agent/ports/posix` | The platform on POSIX calls and its transports ([POSIX design](posix.md)) | Linux and NuttX |

The platform the tests run on is no port, so it is in `agent/test-support/platform`: in memory, with a power cut and a crash a test can ask for. The core's tests and most ports' run on it, and no firmware does.

No platform builds a file out of another platform's folder, and a shared folder builds on no platform's: `scripts/check-platform-folders.py` fails a build file that does. Linux has no folder of its own, as all it needs is in `agent/ports/posix`. Each platform has its own part of the checks, which a change to another does not run, and the shared folders' own tests are the core part's ([decision](platforms/decisions/2026-12-14-shared-layers-and-platform-checks.md)).

## Design

### The chip struct

The developer fills in `struct iof_chip` once for a chip and keeps it for as long as the firmware runs. Each function takes the struct's `ctx` first.

| Member | Contract |
|---|---|
| `store_read`, `store_write`, `store_delete`, `store_record_max` | As the platform interface: numbered records, one write atomic across a power cut, `IOF_ERR_NOT_FOUND` for a missing record and only then |
| `verify_p256` | ECDSA P-256 over the parts in order; 0 only for a valid signature |
| `retained`, `retained_len` | Memory a restart does not clear, on a 4-byte boundary |
| `reset_was_crash`, `reset_handled` | The crash test, which the developer owns: it must report a watchdog reset as a crash. IoF cannot read a chip's reset cause for them |
| `watchdog_reset` | Makes the watchdog reset the device at once, usually by stopping the feed. Called with interrupts off; it may return, and the layer then waits |
| `in_interrupt` | Whether the caller runs in an interrupt. Optional; needed only with `IOF_READ_MARKS_IN_FLASH` |

All are required but `in_interrupt`. A layer supplies `lock`, `unlock` and `uptime_s` in `struct iof_chip_os`. `iof_chip_platform` joins the two into the core's `struct iof_platform`, refuses with `IOF_ERR_CONFIG` a struct with a required member missing, and leaves the platform zeroed.

### Fatal error

A fatal error in firmware on these systems has no default handler IoF can hook. The firmware calls the layer's `iof_freertos_record_fatal` or `iof_threadx_record_fatal` from its own handler, and it stops interrupts, calls `watchdog_reset` and waits for the reset. The reset cause is then the crash, so no fatal mark is needed and the same path serves a chip that clears memory on reset. The firmware must run a watchdog.

### FreeRTOS layer

`iof_freertos_platform` binds a chip: `lock` and `unlock` are a recursive mutex held in static memory, so the layer needs no heap; `uptime_s` is the tick count widened across wraps, so a device that runs for months counts right; the rest is the chip's. The firmware calls `iof_init` with the result, as on Zephyr.

### FreeRTOS task

The serial, MQTT and BLE transports carry the bytes; this is the one task the serial and MQTT ones use on a FreeRTOS kernel. It needs no layer of IoF's, so ESP-IDF builds it on its own kernel ([ESP-IDF design](esp-idf.md)). It passes flag sets and reports between the core and a link the firmware or a transport supplies, over whatever protocol that is. The task waits for a flag set and calls `iof_core_tick` at an interval, so the firmware's callbacks run on it. The link calls `iof_freertos_deliver` with a whole flag set and `iof_core_contact` at each server contact. The firmware calls `iof_freertos_report_send` when its policy says (IOF-101); that takes the report, passes it to the link's `send`, and marks it delivered only when `send` returns 0. A report not delivered stays pending. A set larger than the receive buffer, or one that arrives while the last waits, is refused to the link with an error. The task's stack size, its tick interval and the report buffer size are build settings with no default.

### ThreadX layer and transport

They are the FreeRTOS layer and task on ThreadX, with the same contracts apart from what follows. The task's part is named the transport here: `iof_threadx_transport_start`, in `iof/threadx.h`.

- **Lock:** a ThreadX mutex with priority inheritance. An interrupt or an application timer cannot wait for it, so the firmware calls the agent from threads. `iof_threadx_platform` refuses with `IOF_ERR_CONFIG` where ThreadX won't make the mutex.
- **Clock:** `tx_time_get`, widened across the wraps of its 32 bits, divided by `TX_TIMER_TICKS_PER_SECOND`, which the firmware sets to its real tick rate. The widening is the same code as FreeRTOS's, now in the chip layer's folder.
- **One set at a time:** ThreadX has no buffer for messages of any length, so the transport holds one set in one buffer of `IOF_RECEIVE_BUFFER_SIZE` bytes. A set that arrives before the thread has finished checking the last is refused with `IOF_ERR_BUSY`. The FreeRTOS task takes a second set while it checks the first, with twice the memory.
- **One send at a time:** guarded by a semaphore, as a mutex would let the sending thread in again.
- **Settings:** `IOF_THREADX_THREAD_STACK_BYTES` (bytes, as ThreadX counts stacks), `IOF_THREADX_TICK_S` and `IOF_THREADX_REPORT_SIZE`, with no default. The firmware chooses the thread's priority.

The STM32L476 example for ThreadX, in `agent/ports/threadx/examples/stm32l476`, builds the chip struct in `agent/ports/chip/examples/stm32l476`, as FreeRTOS's does, which is the check that the struct does not depend on the operating system.

### Bare metal layer

One file joins the chip to a main loop. The struct and the core do not change. The [bare metal guide](../docs/bare-metal.md) says when to call the agent, what each call costs and what an interrupt may do.

- **No lock:** `lock` and `unlock` do nothing, since only the main loop changes the agent's state. An interrupt may call only `iof_flag_is_on`, `iof_baremetal_deliver` and `iof_baremetal_record_fatal`.
- **Poll:** the main loop calls `iof_baremetal_poll(now_ms)` on every pass. It applies a waiting flag set, then calls `iof_core_tick` once each `IOF_BAREMETAL_TICK_S` seconds, so the firmware's callbacks run on the main loop. A poll made from one of them does nothing.
- **Clock:** `uptime_s` is the milliseconds from the first poll to the last, widened across the wraps of their 32 bits, so a count that does not start at 0 adds no time. The firmware supplies the count, which must run while the device sleeps, so the layer needs no timer.
- **Delivery:** `iof_baremetal_deliver` copies a whole set into one buffer of `IOF_RECEIVE_BUFFER_SIZE` bytes, from the link's interrupt or from the main loop, one caller at a time. The next poll hands it to the core. A set that arrives before that is refused with `IOF_ERR_BUSY`. The buffer and its length are `volatile`, which is enough on one core.
- **Reports:** the layer adds nothing. The main loop calls `iof_core_report_take`, sends, and calls `iof_core_report_delivered`.
- **Fatal error:** no way of stopping interrupts is the same on every chip, so the firmware turns them off before it calls `iof_baremetal_record_fatal`, which calls `watchdog_reset` and waits.
- **Settings:** `IOF_BAREMETAL_TICK_S`, with no default.

The STM32L476 example for bare metal, in `agent/ports/baremetal/examples/stm32l476`, builds the same chip struct.

## Alternatives considered

**One struct per operating system.** Each could match its system's idiom. It lost because ThreadX and bare metal would repeat the same chip code, and IOF-149 names one struct.

**Read the reset cause in the layer.** The developer writes less. It lost because reset registers differ by chip and a vendor's driver may clear them first, so only the developer can say what is a crash.

**A bare metal firmware calls the core itself, with no layer.** Nothing to add. It lost because each firmware would write the same empty lock, wrapping clock and hand-over from an interrupt, and the last is easy to get wrong.

**Interrupts off for a bare metal lock.** An interrupt could then call more of the agent. It lost because the lock is held across a signature check and flash writes, and a HAL's flash timeouts need an interrupt.

**A fatal mark in retained memory.** Works without a watchdog call. It lost because a chip may clear memory on reset, which the flash read-mark mode exists for; one watchdog path is the same everywhere.

**Allocate from the FreeRTOS heap.** Fewer build settings. It lost because many FreeRTOS builds have no heap, and the sizes depend on the product.

## Failure modes and risks

| Failure | Detection | Behaviour | Reach |
|---|---|---|---|
| A required member is missing | `iof_chip_platform` returns `IOF_ERR_CONFIG` | The platform is zeroed; the agent doesn't start and every flag reads off | A build |
| The crash test misses a watchdog reset | **None** | A crash reverts nothing | A build |
| No watchdog runs when `watchdog_reset` is called | **None** | The device waits, stopped, until power is cycled, which counts as power loss; nothing reverts | A build |
| Tick count is not read for a whole wrap | **None** | Uptime loses one wrap. The task reads it each tick interval, so this takes an interval longer than a wrap | A build |
| A link delivers a set while the last waits | Error to the link | The link tries again | One set |
| The agent is called from a ThreadX interrupt or timer | **None** | The lock is not taken, so the call may race a thread's | A build |
| A bare metal interrupt calls more than it may | **None** | It may race the main loop | A build |
| The bare metal millisecond count stops while the device sleeps | **None** | Powered-on time without contact is counted short | A build |
| A link's `send` fails | Non-zero return | The report stays pending | One report |

## Privacy

The layer handles flag sets and reports only, and stores nothing of its own.

## Security

**New entry point:** flag set bytes from a link the firmware supplies. The core checks the signature before it trusts any byte, so a link need not be trusted. The chip's `verify_p256` is security-critical: a function that returns 0 for every signature turns every flag set on, and the developer owns it.

## Validation

- **Chip layer, on Linux:** each missing member is refused, and each function reaches the developer's code with the struct's `ctx`.
- **FreeRTOS, on its POSIX port in CI:** the lock, the uptime across a wrap, a set delivered to the core through the FreeRTOS task and applied on it, a report sent and kept when `send` fails, the build settings with none refused, and the fatal error handler (IOF-60).
- **ThreadX, on its Linux port in CI:** the same list as FreeRTOS, with the uptime across a wrap read through the platform, a platform refused where the mutex can't be made, and a flag reverted by the thread's own count of time without contact (IOF-147). The core's own tests run on Linux with no operating system, as for FreeRTOS.
- **ThreadX on the same board:** the same five cases, as `scripts/test-board-crashes.sh <pi> threadx` runs them.
- **Bare metal, on Linux in CI:** a platform refused for an incomplete chip, the uptime across a wrap, a set delivered and applied by the next poll, the tick interval and a flag reverted by it, a poll inside a poll, the writes and signature checks the guide states, the build settings with none refused, and the fatal error call. The core's own tests run with no operating system too (IOF-148).
- **Bare metal on the same board:** the same five cases, as `scripts/test-board-crashes.sh <pi> baremetal` runs them.
- **STM32L476 Discovery kit through the Raspberry Pi rig:** the crash and power-cut tests of the agent design, with the struct filled in by the worked example (IOF-150): a watchdog reset, a lockup, a fatal error, a power cut and a confirmed flag, as `scripts/test-board-crashes.sh <pi> freertos` runs them. The example's record store is also tested on the host, on a RAM flash that fails or loses power at each step of a write and of a copy.

## Rollout and back-out

1. Chip layer, then FreeRTOS layer and transport.
2. The STM32L476 example, then ThreadX, then bare metal.

Each step is testable alone. **Back-out:** nothing in the core or the Zephyr package changes, so a firmware that does not use a layer is unaffected.

## Open questions

None.

## References

- [Agent design](agent.md)
- [FreeRTOS kernel](https://github.com/FreeRTOS/FreeRTOS-Kernel)
- [Eclipse ThreadX](https://github.com/eclipse-threadx/threadx)
