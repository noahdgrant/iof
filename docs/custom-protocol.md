# Carry IoF over a protocol of your own

<!-- group: Add to firmware -->

Write an agent transport and a connector for a device protocol IoF has no transport for, such as a serial link or a radio of your own. IoF's server, its agent core and its connector interface do not depend on how a device talks to its device server (IOF-82, IOF-83), so those two small pieces are all it takes: the agent transport on the device and the connector at the device server. This is for the firmware developer and the integrator who write them together. It says what the two pieces must do and what to decide, and points to where each rule is defined. The worked example, over a serial link, is in this repository.

## What you write

| Piece | Who | Where it runs | What it does |
|---|---|---|---|
| Agent transport | Firmware developer | In the firmware, beside the agent core | Carries the report to the device server and the flag set from it, and calls the core |
| Connector | Integrator | At the device server | Calls IoF at each check-in and passes the answer to the device |

Neither reads the other's messages. The flag set and the report are opaque bytes in transit: the agent core checks the flag set's signature and IoF checks the report, so neither piece needs a CBOR library or a key.

## 1. Choose how the bytes travel

Decide these first, because the transport and the connector must agree on each:

- **What a check-in is.** The connector calls IoF each time the device makes contact with the device server, so the device must make contact now and then, with nothing to report, or no flag change reaches it. How often is your product's decision; a change waits at most that long.
- **How a message is cut out of the stream.** A flag set can be larger than one packet or frame. The transport passes it to the core only when it is whole, and the connector passes it to the device as it came from IoF.
- **How damage is found.** The core refuses a damaged flag set and IoF refuses a damaged report, but a message lost to a link error should be dropped by the link and not reach either. A checksum on each frame does it.
- **What an acknowledgement means.** Once your device server acknowledges a report, the agent counts it as delivered and drops it, so the connector is the only one holding it. Acknowledge only after the connector has queued the report.
- **How the device is named.** The device ID the firmware gives the agent is the name IoF knows the device by. When the link does not carry it by itself, the device sends it first.

## 2. Write the transport

The calls the transport makes into the agent core, and the rules for each, are in "Agent core and transport" in the [protocol design](../design/protocol.md#agent-core-and-transport); [`core.h`](../agent/core/include/iof/core.h) says what each returns. In short, the transport:

- gives each whole flag set to the core, and lets the report carry the result;
- calls the core for server contact whenever your protocol says the device server was reached;
- calls `iof_core_tick()` at intervals when the platform does not, with the link up or down, or lost contact never reverts a flag (IOF-32) and a [condition](../design/agent.md#confirming-by-condition) on time never confirms one (IOF-292). A repeated call is harmless, because the core counts time from the uptime. A Zephyr transport need not call it, because the [Zephyr package does](zephyr.md#4-declare-flags-start-the-agent-and-read-a-flag);
- takes the pending report when the firmware's policy says to send it (IOF-101), sends it, and tells the core it was delivered only when the device server acknowledged it;
- never takes a report behind the firmware's back, and never restarts the device (IOF-86).

Your link may delay, reorder, repeat and lose messages: [Over a poor link](poor-links.md) says what IoF then guarantees.

The core has no operating system in it. Everything your transport needs from one, such as threads or a UART, stays in the transport, so the same core builds for any platform.

## 3. Write the connector

Follow the [connector guide](connector.md): the one call a connector makes, what to do with each answer, and the rules it keeps. Your protocol decides only how the connector hears of a check-in and how it passes an answer on.

## 4. Prove both

- **The connector** passes the [connector conformance suite](../tests/conformance/README.md) against an unchanged `iof-server`, through an adapter you ship with it. The adapter plays the devices over your protocol.
- **The transport** is tested against your connector and `iof-server` with the device's real build, on an emulated link where you can. Drop and damage each message in turn, so that every retry in the transport runs.

## The worked example: a serial link

| Piece | Folder | Language |
|---|---|---|
| Agent transport over a Zephyr UART, on FreeRTOS or on ThreadX, and its framing | [Serial example transport](../design/agent.md#serial-example-transport): a transport in each of [`agent/ports/zephyr`](../agent/ports/zephyr/README.md), [`agent/ports/freertos-common`](../agent/ports/freertos-common/README.md) and [`agent/ports/threadx`](../agent/ports/threadx/include/iof/threadx_serial.h), and the framing in `agent/core` | C |
| FreeRTOS firmware for the STM32L476 Discovery kit | [`samples/freertos/serial`](../samples/freertos/serial/README.md) | C |
| ThreadX firmware for the STM32L476 Discovery kit | [`samples/threadx/serial`](../samples/threadx/serial/README.md) | C |
| ESP-IDF firmware for the ESP32, run on QEMU with no board | [`samples/esp-idf/serial`](../samples/esp-idf/serial/README.md) | C |
| Connector for devices on serial ports, and its adapter | [`connectors/serial`](../connectors/serial/README.md) | Python |
| The same transport for a main loop with no operating system, in [`agent/ports/baremetal`](../agent/ports/baremetal/README.md), and a firmware on it that lights an LED from a flag | [`samples/baremetal/serial`](../samples/baremetal/serial/README.md) | C |
| The same protocol in a Linux program, whose greeting changes with a flag, run with no hardware | [`samples/linux/serial`](../samples/linux/serial/README.md) | C |
| End-to-end test on `native_sim` | `tests/end-to-end/serial-device`, run by `scripts/test-end-to-end-serial.sh` | C, shell |

Its choices, for the questions in step 1:

- **Check-in:** the device sends a CHECKIN frame at a period the firmware sets.
- **Cutting messages out:** each frame starts with a delimiter byte, which is escaped inside a frame, and carries its length. A receiver that loses its place waits for the next delimiter.
- **Damage:** a CRC-16 on every frame. A frame that fails it is dropped, and the sender's missing acknowledgement makes it send again.
- **Acknowledgement:** one frame at a time, each answered by an ACK with its number. The connector sends the ACK after it has queued the check-in or report.
- **Naming:** a HELLO frame with the device ID comes first, and again after a frame gets no ACK.

The frames are defined in the connector's README, and the transport's behaviour in the [agent design](../design/agent.md#serial-example-transport).

`scripts/test-end-to-end-serial.sh` runs the agent on `native_sim`, with its serial link a pair of pseudo terminals, against the connector and `iof-server`. A relay between the two drops each frame in turn, and passes each in turn with a bit changed, and the flag change must still reach the device and its confirmation reach IoF. It needs a Zephyr workspace, as the [Zephyr guide](zephyr.md) describes.

## Run it on the board

On the STM32L476 Discovery kit, the link is USART2, the ST-Link's serial port, to the Raspberry Pi of the [hardware tests](hardware-tests.md). Set the rig up as that guide says first. These steps have been run on the kit with the rig of that guide: the flag went from off to confirmed over the ST-Link's port, with the connector on the Raspberry Pi.

1. On the Linux machine, build the device for the kit:

   ```sh
   cmake -GNinja -S tests/end-to-end/serial-device -B build-serial -DBOARD=stm32l476g_disco
   cmake --build build-serial
   ```

2. Start `iof-server` with the flag `e2e-flag` created and set off for every device, as `start_server` in `scripts/end-to-end-lib.sh` does, and give the Raspberry Pi its URL, for example with `ssh -R`.
3. Flash `build-serial/zephyr/zephyr.elf` with OpenOCD, as `scripts/test-board.sh` does.
4. Copy `connectors/serial` and `connectors/tcp` to the Raspberry Pi in that layout, since the connector imports `iof_connector` from the second. There, run the connector on the ST-Link's port. Started over `ssh`, give it `setsid -f` and `ssh -n`, or the session does not return:

   ```sh
   IOF_CONNECTOR_KEY=iof_connector_... connectors/serial/serial_connector.py \
     --port /dev/ttyACM0 --baud 115200 --iof-url http://127.0.0.1:8080 \
     --retry-ms 1000 --retry-max-ms 60000 --timeout-ms 10000 --max-payload-bytes 512
   ```

5. Turn the flag on with `iof flag set e2e-flag on`. Within the check-in period `iof device show dev-1` shows the flag confirmed with nothing pending.

The kit has no console in this build, so IoF is where you read the result.
