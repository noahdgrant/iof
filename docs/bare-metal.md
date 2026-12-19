# Run the agent with no operating system

<!-- group: Add to firmware -->

Give the IoF agent what it needs and call it from a main loop, with no RTOS (IOF-148). This is for the firmware developer, and says what the firmware gives the agent, when to call it, how long a call can take and what an interrupt may do. [What every firmware does](firmware.md) says the rest: declaring flags, reading and confirming them, and the settings every build sets. The [platforms design](../design/platforms.md) says why.

[`samples/baremetal/serial`](../samples/baremetal/serial/README.md) is a firmware to copy: on the STM32L476 Discovery kit it checks in with IoF over a serial link and lights an LED while a flag is on. [`samples/baremetal/mqtt`](../samples/baremetal/mqtt/README.md) checks in over MQTT from a main loop on Linux, so it needs no board.

[`agent/ports/baremetal/examples/stm32l476`](../agent/ports/baremetal/examples/stm32l476) is a complete main loop on the STM32L476 Discovery kit with ST's HAL. It is also the application of the agent's [crash and power-cut tests](hardware-tests.md) on that board, so its flag set is unsigned and its signature check accepts everything. A product must not copy that part.

## What the firmware gives the agent

- **A chip struct.** Fill in `struct iof_chip` ([`iof/chip.h`](../agent/ports/chip/include/iof/chip.h)) over your chip's HAL: storage, retained memory, reset cause, watchdog and signature check. It is the struct FreeRTOS and ThreadX firmware fills in, so [the example for the STM32L476](../agent/ports/chip/examples/stm32l476/src/chip_stm32l476.c) serves all three.
- **A millisecond count.** A count wrapping at 32 bits, such as ST's `HAL_GetTick()`. It need not start at 0: the agent counts from your first `iof_baremetal_poll`. It must keep counting while the device sleeps: if your sleep stops the timer behind it, add the time slept when the device wakes. A count that stops makes the limit on time without server contact take longer than you set.
- **Build settings.** The [agent core's](firmware.md#set-the-settings), the same on every platform: `IOF_RECEIVE_BUFFER_SIZE`, `IOF_SET_SLOT_SIZE`, `IOF_SET_PIECE_SIZE`, `IOF_CONTACT_LIMIT_S` (or `IOF_CONTACT_LIMIT_NEVER`), `IOF_CONTACT_SAVE_S`, and `IOF_CONFIRM_SAVE_S` when a flag has a condition. Plus `IOF_BAREMETAL_TICK_S`, the seconds between the core's ticks, which should be shorter than `IOF_CONTACT_SAVE_S`, and than `IOF_CONFIRM_SAVE_S` when a flag has a condition. IoF has no default for it.
- **Its flags, as files.** One file for each flag in a folder of your firmware, such as `flags/`: the file's name is the name the operator gives the flag in IoF and its extension is the kind, `live` or `restart`, as in `flags/new-filter.live`. In CMake, `include(agent/core/iof_flags.cmake)` and call `iof_declare_flags(<target> <folder>)`: it writes the header and names it to the build. The build fails, naming the files, when a name is invalid, an extension is not a kind, or two names make one C name, such as `a-b` and `a_b`. [`samples/baremetal/serial`](../samples/baremetal/serial/CMakeLists.txt) does it. A flag's file may also state a condition on which the agent confirms it, `confirm-after-seconds` or `confirm-after-boots`, with the build setting `IOF_CONFIRM_SAVE_S`; [`iof/iof.h`](../agent/core/include/iof/iof.h) says what each counts. A firmware may still write its own header and name it `IOF_FLAGS_HEADER`, as [`iof/flags.h`](../agent/core/include/iof/flags.h) shows.
- **The firmware's functions** of [`iof/iof.h`](../agent/core/include/iof/iof.h): `iof_app_flag_changed`, `iof_app_report_ready`, and `iof_app_restart_pending` if it declares a restart flag.

Build the core's sources (`agent/core/sources.cmake`) and zcbor (`agent/zcbor.cmake`) with `agent/ports/chip/src/chip.c` and `agent/ports/baremetal/src/baremetal.c`, with `agent/ports/chip/src` on the include path, as the example's `CMakeLists.txt` does.

## When to call it

```c
/* Once, at the start. Enable the link's interrupt only after iof_baremetal_platform. */
if (iof_baremetal_platform(&chip, &platform) != 0 || iof_init(&config) != 0)
    /* Every flag reads off. Carry on without the new behaviour. */;

for (;;) {
    watchdog_feed();
    iof_baremetal_poll(HAL_GetTick()); /* every pass */
    /* The firmware's own work. */
}
```

| Call | When |
|---|---|
| `iof_baremetal_platform`, then `iof_init` | Once, after your HAL and your storage are ready |
| `iof_baremetal_poll` | On every pass of the main loop. It applies a waiting flag set and ticks the core when `IOF_BAREMETAL_TICK_S` has passed; otherwise it does next to nothing. A device that sleeps wakes at least that often |
| `iof_baremetal_deliver` | When the link has a whole flag set, no longer than `IOF_RECEIVE_BUFFER_SIZE`. The next poll applies it. `IOF_ERR_BUSY` means the last one is still waiting, so deliver again later |
| `iof_core_contact` | At each server contact |
| `iof_core_report_take`, then `iof_core_report_delivered` | When your policy says to send a report (IOF-101). `iof_app_report_ready` says one is waiting: set a mark there and send from the main loop |
| `iof_flag_confirm`, `iof_flag_fail` | When the firmware knows whether the new behaviour worked |
| `iof_baremetal_record_fatal` | From your fatal error handler, such as a failed assert or a HardFault, with interrupts off. It has the watchdog reset the device and does not return |

The firmware's functions run inside these calls, on the main loop. They may call the agent; a poll made from one does nothing.

## How long a call can take

Nothing in the agent waits for a link, a server or a timer: every call but `iof_baremetal_record_fatal` returns once its work is done. The time is your chip's: its signature check, its flash and the firmware's own functions. A write below is one `store_write` or `store_delete` of your chip struct.

| Call | Signature checks | Writes, at most |
|---|---|---|
| `iof_init` | 1 when a set is held | None at an ordinary restart with no condition. After a crash, 2 for each flag it reverts. After a firmware update, 1 or 2 for each flag it changes. A damaged store is cleared: a delete for each record. With a condition, 1 for each flag whose boot count changes, 1 for each it confirms by it, and after a firmware update 1 for each trial flag. `IOF_READ_MARKS_IN_FLASH` adds 2 at every start |
| `iof_baremetal_poll`, a set waiting | 1 | One for each `IOF_SET_PIECE_SIZE` bytes of the set, 1 to commit it, 1 for each flag that changes, and 1 when it asks for a full report. A refused set, or the one already held, writes no set |
| `iof_baremetal_poll`, a tick | None | The saved time without contact, every `IOF_CONTACT_SAVE_S`; 1 for each trial flag first read since the last tick; 2 for each flag it reverts. None of those with `IOF_CONTACT_LIMIT_NEVER`. With a condition, also 1 for each flag it starts counting, each `IOF_CONFIRM_SAVE_S` of counted time and each flag it confirms |
| `iof_baremetal_poll`, otherwise | None | None |
| `iof_baremetal_deliver` | None | None: it copies the set |
| `iof_core_contact` | None | 1, and only when the saved time is not already zero |
| `iof_flag_confirm` | None | 1 |
| `iof_flag_fail` | None | 2 |
| `iof_core_report_take` | None | 1 at the first report of a boot, and 1 when the report says field values other than IoF last took |
| `iof_core_report_delivered` | None | 2, 1 more when the report said field values other than IoF last took, and 2 for each flag record it carried |
| `iof_flag_is_on` | None | None. With `IOF_READ_MARKS_IN_FLASH`, 1 at the first read of a trial flag in a boot |

One poll can both apply a set and tick, so add the two rows. Calls also read the store, more as the number of flag records grows.

What this means for the rest of the firmware:

- **The watchdog.** Its period must be longer than your longest pass, which is usually the poll that applies a set: a signature check in software and a write that makes the store erase flash. Measure it on your chip with your largest set and your number of flags.
- **Flash.** A write may erase and copy first, as the example's record store does when a half fills. Many chips stall while they write or erase the flash they run from, which delays interrupts too. Don't call the agent with interrupts off or from a critical section: a HAL's flash timeouts may count an interrupt, as ST's do.
- **Time-critical work** belongs in an interrupt, since the main loop does nothing else until a call returns.

## What an interrupt may do

The layer has no lock, because only the main loop changes the agent's state. Of everything in `iof/iof.h`, `iof/core.h` and `iof/baremetal.h`, an interrupt may call only:

| Call | Limits |
|---|---|
| `iof_flag_is_on` | With `IOF_READ_MARKS_IN_FLASH` a read can't write flash from an interrupt, so a flag on trial reads off there until the main loop has read it once in this boot. Your chip struct then needs `in_interrupt` |
| `iof_baremetal_deliver` | From one context only: it must not interrupt another call of itself. It copies the whole set, so it takes longer for a larger one |
| `iof_baremetal_record_fatal` | With interrupts off |

An interrupt that wants anything else sets a mark that the main loop reads. The layer is for one core: a chip whose second core reads flags or delivers sets needs memory barriers the layer does not have.

## Connect a transport

Your link hands each whole flag set to `iof_baremetal_deliver`, calls `iof_core_contact` at each server contact, takes the report with `iof_core_report_take` and calls `iof_core_report_delivered` only when the server acknowledged it.

Two links are ready: MQTT, and a serial link as an example.

### MQTT

[`iof/baremetal_mqtt.h`](../agent/ports/baremetal/include/iof/baremetal_mqtt.h) is the transport for the [MQTT connector](../connectors/mqtt/README.md). It rides on your application's own MQTT client, whatever library it is, which you connect, secure and keep connected. Add `ports/baremetal/src/baremetal_mqtt.c` and `core/src/mqtt_link.c` to the build. After `iof_baremetal_platform` and `iof_init`:

```c
static uint8_t report[512];
static char topics[128]; /* at least IOF_MQTT_LINK_TOPICS_SIZE of your root and device ID */

const struct iof_baremetal_mqtt_config transport = {
    .publish = publish,     /* yours: a QoS 1 publish, not retained; 0 once the client has it */
    .root = "iof",          /* the connector's --topic-root */
    .device_id = device_id, /* the one in struct iof_config */
    .report_buf = report,
    .report_cap = sizeof report,
    .topic_buf = topics,
    .topic_cap = sizeof topics,
};
iof_baremetal_mqtt_start(&transport);
```

The topic root, the device ID and the two buffers have no default. Then, from the main loop, which keeps calling `iof_baremetal_poll` on every pass:

| When | Call |
|---|---|
| On every connection, before a check-in | Subscribe at QoS 1 to `iof_baremetal_mqtt_flag_set_topic()` and `iof_baremetal_mqtt_refusal_topic()` |
| A message arrives on either topic | `iof_baremetal_mqtt_receive`, with the whole message. The next poll applies a flag set |
| The broker acknowledges (PUBACK) the latest message `publish` handed the client | `iof_baremetal_mqtt_published` |
| The connection is lost, or the client gives that message up | `iof_baremetal_mqtt_gave_up` |
| Your policy says, such as after `iof_app_report_ready` and at intervals to collect a change | `iof_baremetal_mqtt_check_in` |

- Make every one of these calls from the main loop, never from an interrupt: the transport has no lock. A client or network stack that receives in an interrupt hands the message to the main loop first.
- A report is delivered only when the broker acknowledges it.
- Pass `iof_baremetal_mqtt_published` only the PUBACKs of the transport's messages, by their packet ID, never those of your own publishes.
- Give the client a receive buffer that holds a flag set of `IOF_RECEIVE_BUFFER_SIZE` bytes and its topic. The connector's `--max-packet-bytes` must cover your report buffer.
- A client call that waits, such as a connect, holds up the loop. Keep it shorter than your watchdog's period.

[The sample](../samples/baremetal/mqtt/src/main.c) wires these calls to coreMQTT on a socket of the computer. On a device, coreMQTT's network functions are your network stack's and your TLS's, and the calls above stay as they are. It has not been run on a board.

### Serial

The serial example transport, [`iof/baremetal_serial.h`](../agent/ports/baremetal/include/iof/baremetal_serial.h), for the [serial connector](../connectors/serial/README.md). Add `ports/baremetal/src/baremetal_serial.c` and `core/src/serial_frame.c` to the build, define `IOF_SERIAL_REPORT_SIZE`, the largest report it sends, and call `iof_serial_start`, `iof_serial_receive`, `iof_serial_poll` and `iof_serial_report_send` as the header says.

For LwM2M, BLE or a protocol of your own, the link is yours to write: see the [custom protocol guide](custom-protocol.md).
