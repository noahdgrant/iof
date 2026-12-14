# Add IoF to a ThreadX firmware

This guide is for the firmware developer who adds the IoF agent to a firmware on Eclipse ThreadX. It says how to build the agent in and what your chip gives it. [What every firmware does](firmware.md) says the rest: declaring flags, reading and confirming them, and the settings every build sets. The [platforms design](../design/platforms.md) says why the layer is shaped this way.

[`samples/threadx/serial`](../samples/threadx/serial/README.md) is a firmware to copy: on the STM32L476 Discovery kit it checks in with IoF over a serial link and lights an LED while a flag is on.

## 1. Add IoF to your build

Check out IoF at a [release tag](https://github.com/noahdgrant/iof/releases). The build takes the agent core, the chip layer, the ThreadX layer and its transport from the checkout, and [zcbor](https://github.com/NordicSemiconductor/zcbor), which `agent/zcbor.cmake` downloads. In CMake, with `firmware` as your own target and its ThreadX headers already on it:

```cmake
set(iof_agent ${CMAKE_CURRENT_LIST_DIR}/iof/agent)
include(${iof_agent}/zcbor.cmake)
include(${iof_agent}/core/sources.cmake)
include(${iof_agent}/core/iof_flags.cmake)

target_sources(firmware PRIVATE ${IOF_CORE_SOURCES}
  ${iof_agent}/ports/chip/src/chip.c
  ${iof_agent}/ports/threadx/src/threadx_port.c
  ${iof_agent}/ports/threadx/src/threadx_transport.c)
target_include_directories(firmware PRIVATE ${iof_agent}/core/include
  ${iof_agent}/ports/chip/include ${iof_agent}/ports/chip/src
  ${iof_agent}/ports/threadx/include)
target_link_libraries(firmware PRIVATE zcbor)
iof_declare_flags(firmware ${CMAKE_CURRENT_LIST_DIR}/flags)
```

`TX_TIMER_TICKS_PER_SECOND` must say the real tick rate, as the agent counts time by it.

## 2. Set the agent's settings

Define the [settings every build sets](firmware.md#set-the-settings) as compile definitions: `IOF_RECEIVE_BUFFER_SIZE`, `IOF_SET_SLOT_SIZE`, `IOF_SET_PIECE_SIZE`, `IOF_CONTACT_LIMIT_S` (or `IOF_CONTACT_LIMIT_NEVER`), `IOF_CONTACT_SAVE_S`, and `IOF_CONFIRM_SAVE_S` when a flag has a condition. The ThreadX transport adds three:

| Setting | What it decides |
|---|---|
| `IOF_THREADX_THREAD_STACK_BYTES` | The stack of the transport's thread, in bytes. The thread checks signatures, and your flag callbacks run on it. |
| `IOF_THREADX_TICK_S` | The seconds between the thread's `iof_core_tick` calls. Shorter than `IOF_CONTACT_SAVE_S` and `IOF_CONFIRM_SAVE_S`. |
| `IOF_THREADX_REPORT_SIZE` | The largest report the transport sends. A full report lists every declared flag, so it grows with them and their names. |

## 3. Give the agent your chip

ThreadX has no driver model, so you fill in a `struct iof_chip` ([`iof/chip.h`](../agent/ports/chip/include/iof/chip.h)) over your chip's HAL:

- a record store whose writes survive a power cut;
- the ECDSA P-256 signature check;
- memory a restart keeps, for the read marks;
- a test for whether the last reset was a crash, which must report a watchdog reset as one, and a way to clear it;
- a way to make the watchdog reset the device.

[The STM32L476 example](../agent/ports/chip/examples/stm32l476/src/chip_stm32l476.c) is the same struct FreeRTOS firmware fills in. It leaves the signature check refusing everything; [the samples' check](../agent/ports/chip/examples/p256m/src/p256m_verify.c) is in software, with Mbed TLS. Never use a check that accepts everything.

`iof_threadx_platform` from [`iof/threadx.h`](../agent/ports/threadx/include/iof/threadx.h) joins your chip with ThreadX's lock and clock into the platform that `iof_init` takes. Call it from a thread or `tx_application_define`, once, before `iof_init`. Call the agent from threads only: its lock is a mutex, which an interrupt or a timer cannot wait for.

## 4. Record a crash

Call `iof_threadx_record_fatal` from your fatal error handler: a failed assert, a fault handler or the stack error notification. It stops interrupts, has the watchdog reset the device and does not return. So your firmware must run a watchdog, which also turns a hang into a crash the next start sees.

```c
static void stack_overflowed(TX_THREAD *thread)
{
    (void)thread;
    iof_threadx_record_fatal();
}
```

## 5. Connect a transport

The ThreadX transport carries the bytes between the core and a link you supply. Start it with `iof_threadx_transport_start`, giving it a `struct iof_threadx_link` whose `send` returns 0 only once the server has the report. Hand each whole flag set to `iof_threadx_deliver`, call `iof_core_contact` at each server contact, and call `iof_threadx_report_send` when your policy says to send a report.

One link is ready, as an example: a serial link. For LwM2M, BLE, MQTT or a protocol of your own, the link is yours to write: see the [custom protocol guide](custom-protocol.md).

### Serial

The serial example transport, [`iof/threadx_serial.h`](../agent/ports/threadx/include/iof/threadx_serial.h), is for the [serial connector](../connectors/serial/README.md). Add `ports/threadx/src/threadx_serial.c` and `core/src/serial_frame.c` to the build, define `IOF_SERIAL_THREAD_STACK_BYTES` (the link thread's stack, in bytes) and `IOF_SERIAL_RX_QUEUE_BYTES` (the received bytes that can wait), and use `iof_serial_start` and `iof_serial_report_send` instead of the calls above.

Give `iof_serial_start` a function that writes to your UART, and hand it what arrives: each byte from the receive interrupt with `iof_serial_received_from_isr`, or what a thread read from a driver with `iof_serial_received`. Call `iof_serial_report_send` from `iof_app_report_ready`, and again now and then, as a report the connector did not acknowledge waits for the next call. [The sample](../samples/threadx/serial/src/main.c) does all of this.
