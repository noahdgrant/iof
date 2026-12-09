+++
title = "What reading a flag costs in a hot path"
date = 2026-12-08
description = "A read takes no lock and needs no server contact. Confirming, ticking and writing flash are other calls, and they belong elsewhere."
draft = true
+++

You have a new filter, a new control loop or a new radio path, and you want it behind a flag. The code that picks between old and new runs thousands of times. Can it ask IoF every time?

It can. This post shows what that read does, and which calls to keep out of the loop.

## What a read does

This is the whole of `iof_flag_is_on`, from [`agent/core/src/iof.c`](../../agent/core/src/iof.c):

```c
bool iof_flag_is_on(enum iof_flag flag)
{
    if ((unsigned)flag >= IOF_FLAG_COUNT || value[flag] == 0)
        return false;
#ifdef IOF_READ_MARKS_IN_FLASH
    if (mark_due[flag] && !write_mark(flag))
        return false;
#endif
    read_mark[flag] = 1;
    /* A read is marked only when it returns on (design: agent v1, Crash detection). */
    retained[WORD_MARKS + flag] = MARK_READ;
    return true;
}
```

Leave `IOF_READ_MARKS_IN_FLASH` aside for now. It is off unless you set it.

- **A flag that is off** costs a bounds check and one byte read from RAM.
- **A flag that is on** costs the same, plus two stores: a byte, and a word in retained memory.
- There is no lock, no search by name, no flash and no server contact. The flag is an array index fixed at build time, and the value is already in RAM.

The [agent design](../../design/agent/v1.6.md) says such a read is safe in an interrupt. Before `iof_init` succeeds, every flag reads off.

The repository does not measure how long a read takes, so there is no figure here. If your loop is tight enough to care, time it on your chip.

### Why a read stores anything

The two stores are how the device knows which new behaviour was running. A flag that has just turned on is **on trial**. If the device then has a crash or watchdog reset, it reverts each flag on trial that the firmware read as on in that boot. The word in retained memory is that record.

So a read means "I am about to run this". Don't read a flag you will not act on. A debug loop that prints every flag marks every flag that is on, and a crash for any reason then reverts those on trial.

### Read once for each piece of work

A live flag can change between two reads, because nothing locks it. A reader that must treat one block of samples one way reads once and keeps the answer for that block:

```c
bool use_new = iof_flag_is_on(IOF_FLAG_NEW_FILTER);
```

Don't keep it longer than that. A live flag that was cached at startup stays on in your code after a kill or a revert has turned it off in the agent. A restart flag is different: its value holds for the whole boot.

## Confirming is a separate call

A read can't say the new behaviour worked. It happens before the behaviour runs. Only your firmware knows what "worked" means: one good block, a thousand of them, or an acknowledged transmission. So the verdict is its own call, `iof_flag_confirm` or `iof_flag_fail` ([`iof/iof.h`](../../agent/core/include/iof/iof.h)). A flag stays on trial until you confirm it or it turns off, however long that takes.

Neither call belongs in a hot path. Each takes the agent's lock, which [`iof_core_receive`](../../agent/core/src/iof.c) holds while it checks and stores a flag set, so a call can block for that long. A verdict on a flag on trial also writes flash. In the hot path, record what happened. Make the call from a thread that can block, or from the main loop where there is no operating system.

Make it once. After the first confirm, another one writes nothing, but it is not free. It takes the lock to check the state, then takes it again for each declared flag and once more, to make any callbacks that are waiting. With `n` flags that is `n + 2` lock and unlock pairs.

For a live flag:

```c
enum { UNJUDGED, WORKED, BROKE };
static atomic_int verdict; /* what the hot path saw in this trial */
static atomic_bool given;  /* the agent has been told */

void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    if (flag == IOF_FLAG_NEW_FILTER) {
        verdict = UNJUDGED; /* a new trial needs its own */
        given = false;
    }
}

/* The hot path. It records, and calls nothing that blocks. */
void process(struct block *b)
{
    bool use_new = verdict != BROKE && iof_flag_is_on(IOF_FLAG_NEW_FILTER);
    bool ok = use_new ? new_filter(b) : old_filter(b);

    if (use_new && verdict == UNJUDGED)
        verdict = ok ? WORKED : BROKE;
}

/* Call this at intervals from code that can block. */
void give_verdict(void)
{
    int seen = verdict;

    if (seen == UNJUDGED || atomic_exchange(&given, true))
        return;
    if (seen == WORKED)
        iof_flag_confirm(IOF_FLAG_NEW_FILTER);
    else
        iof_flag_fail(IOF_FLAG_NEW_FILTER);
}
```

This one judges the filter by a single block. Yours may need more. A filter that broke stops being used at once, without waiting for the agent to be told.

Confirm late enough. A crash no longer reverts a confirmed flag, and `iof_flag_fail` is ignored on one. The operator can still set it off, or kill it. A firmware update puts confirmed flags back on trial.

## When the agent writes flash

With default settings, never on a read. It writes when something changes:

| When | What is written |
|---|---|
| A new flag set arrives | The set in pieces, a commit record, and each flag whose state changes |
| You confirm or fail a flag on trial | That flag's record. A failure also writes a revert counter |
| `iof_core_tick` runs | The time without server contact when a save is due, a record for each flag on trial first read since the last tick, and any revert |
| Server contact | The time without contact, only when the saved time is not zero |
| A report is delivered | Counters, and the records the report carried |
| A start | Nothing at an ordinary restart. After a crash or a firmware update, the flags it changes |

The [bare metal guide](../../docs/bare-metal.md#how-long-a-call-can-take) counts the writes call by call.

Reads take no lock, but a write can still reach your hot path through the hardware. Many chips stall while they write or erase the flash they run from, and that delays interrupts too.

The long work happens when a flag set arrives. The agent checks its signature, and on the STM32L476 Discovery kit one check [measured 4.5 s](../../research/2026-12-04-signing-cost-spike.md) with Zephyr's default mbedTLS and 0.53 s with the p256-m driver. A start that holds a set checks its signature once too. Where the check runs decides what waits for it:

- **Zephyr, with the LwM2M, MQTT or BLE transport:** on the [system work queue](../../docs/zephyr.md). By Zephyr's default that queue's thread is cooperative, so no other thread preempts the check once it has started, and raising your thread's priority does not by itself help. Interrupts still run. `CONFIG_SYSTEM_WORKQUEUE_PRIORITY` sets the queue's priority, for all the work on it. The repository does not test the agent with a preemptible one.
- **FreeRTOS and ESP-IDF:** on the transport's task, at the priority you give [`iof_freertos_transport_start`](../../agent/ports/freertos/include/iof/freertos.h). Give a hot path a higher one.
- **ThreadX:** on the transport's thread, at the priority you give [`iof_threadx_transport_start`](../../agent/ports/threadx/include/iof/threadx.h). Give a hot path a higher one.
- **Bare metal:** inside [`iof_baremetal_poll`](../../docs/bare-metal.md#how-long-a-call-can-take), so a hot path in the main loop waits for it.
- **Linux and NuttX, with the MQTT transport:** in the thread that calls [`iof_mqtt_receive`](../../agent/ports/posix/include/iof/mqtt.h).
- **A link of your own:** wherever it calls `iof_core_receive`.

### What `IOF_READ_MARKS_IN_FLASH` changes

Some chips clear RAM on a watchdog reset, which would lose the record of reads. For those, you set `IOF_READ_MARKS_IN_FLASH` (`CONFIG_IOF_READ_MARKS_IN_FLASH` on Zephyr), and a read is no longer always cheap:

- **The first read of a flag on trial in a boot writes flash**, and may block. It takes the agent's lock, which is also held while a flag set is checked and stored. A new trial of a live flag in the same boot needs a new mark.
- **Later reads** write no flash. They add one byte check to the default path.
- **In an interrupt, that first read returns off.** Flash can't be written there. The flag reads on in the interrupt once a thread or the main loop has read it.
- **If the write fails, the read returns off**, and the next read tries again. A crash never follows a read that went unrecorded.
- Each start also writes flash twice.
- A fatal error no longer restarts the device by itself: on Zephyr, `iof_record_fatal` locks interrupts and waits for the watchdog, so you must run one.

Confirmed flags are not marked, so confirming ends the extra cost for that flag. If your first read would land somewhere that can't block, read the flag earlier from somewhere that can. Remember that this counts as a read: a crash after it reverts the flag.

## What `iof_core_tick` does

The tick drives the limit on time without server contact. You set that limit, or say "never". Each call:

1. Adds the uptime since the last call to the powered-on time without contact, and saves that time every `IOF_CONTACT_SAVE_S` seconds.
2. Saves which flags on trial have been read since they turned on.
3. Once the time passes `IOF_CONTACT_LIMIT_S`, reverts those flags and calls your callbacks.

It takes the lock and may write flash, so it does not belong in a hot path. With `IOF_CONTACT_LIMIT_NEVER` it does nothing.

How often to call it depends on your platform:

- **Zephyr:** don't. The [package calls it](../../docs/zephyr.md) on the system work queue, every half `CONFIG_IOF_CONTACT_SAVE_S`.
- **Bare metal:** call `iof_baremetal_poll` on every pass of the main loop. It ticks every `IOF_BAREMETAL_TICK_S` seconds, which [should be shorter](../../docs/bare-metal.md) than the save interval.
- **FreeRTOS and ESP-IDF, with the transport started:** don't. Its task calls it every [`IOF_FREERTOS_TICK_S`](../../agent/ports/freertos/include/iof/freertos.h) seconds, which ESP-IDF sets as `CONFIG_IOF_TRANSPORT_TICK_S`. You choose the value.
- **ThreadX, with the transport started:** don't. Its thread calls it every [`IOF_THREADX_TICK_S`](../../agent/ports/threadx/include/iof/threadx.h) seconds. You choose the value.
- **Linux and NuttX:** your code must call it, with the MQTT transport too. Neither the POSIX platform layer nor that transport does. The serial samples show where: in the link on [Linux](../../samples/linux/serial/src/serial_link.c), and in the link's step on [NuttX](../../samples/nuttx/serial/src/serial_link.h).
- **Rust:** your code calls `iof_agent::tick`, as the [Embassy example](../../agent/rust/examples/stm32l476-disco/src/main.rs) does.
- **Your own port:** call it at intervals, [with the link up or down](../../docs/custom-protocol.md). A repeated call is harmless, because the core counts from the uptime.

Choose an interval shorter than `IOF_CONTACT_SAVE_S`, and think about how long your device stays up. A restart loses the time not yet saved, and any read that no tick has saved. So a device that always restarts sooner than the save interval never reaches the limit.

## Flash and RAM

These are what the agent adds to a firmware, not what a read costs. [`scripts/footprint.sh`](../../scripts/footprint.sh) builds a small application with one live flag, without the agent and then with it, and takes the difference. The agent here is the core, the Zephyr platform layer and the cryptography it selects, with no transport.

| Board | Slot size (example) | Flash | RAM |
|---|---|---|---|
| `mps2/an385` (Cortex-M3, emulated) | 1024 bytes | 41384 bytes | 5700 bytes |
| `mps2/an385` (Cortex-M3, emulated) | 4096 bytes | 41384 bytes | 8772 bytes |
| `stm32l476g_disco` (Cortex-M4) | 1024 bytes | 40868 bytes | 5764 bytes |
| `stm32l476g_disco` (Cortex-M4) | 4096 bytes | 40868 bytes | 8836 bytes |

Built with Zephyr 4.3.0, Zephyr SDK 0.17.0 (`arm-zephyr-eabi-gcc` 12.2.0) and `tests/footprint/iof.conf`, at commit `617f21fe6fc3`. The slot size bounds the largest flag set the device takes, and each build gives the receive buffer the same size. These are examples, not defaults: you set it. The flag set also takes flash in the storage partition, which this table leaves out.

Each further flag needs four bytes of retained memory for its read mark, on top of a twelve byte header, as well as some of the agent's own RAM.

## In short

- Read the flag where the choice is made, once for each piece of work.
- Record the verdict in the hot path. Confirm or fail once for each trial, from code that can block.
- Leave the tick to its own interval.
- With read marks in flash, plan where the first read happens.

To see a flag turn on and a device confirm it, with no hardware, run the [quickstart](../../docs/quickstart.md).
