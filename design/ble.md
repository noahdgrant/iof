# Carry flag sets and reports to devices over BLE through a gateway

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all what a gateway in radio range can make a device do |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | [`agent/ports/zephyr/src/ble.c`](../agent/ports/zephyr/src/ble.c); [`agent/ports/esp-idf/iof/src/esp_idf_ble.c`](../agent/ports/esp-idf/iof/src/esp_idf_ble.c); [`connectors/ble-gateway`](../connectors/ble-gateway/README.md); [`connectors/ble-gateway/zephyr-radio`](../connectors/ble-gateway/zephyr-radio/README.md); [`connectors/ble-android`](../connectors/ble-android/README.md) |
| Related | [Protocol design](protocol.md); [Agent design](agent.md) |

## Summary

A device with no IP connection reaches IoF over Bluetooth Low Energy through a gateway. The device is a GATT peripheral with one IoF service. A gateway in radio range connects, passes the device's report to IoF through the connector interface, and writes the flag set IoF answers with. The gateway is the connector's side (IOF-82); the device's side is a transport for the agent that adds no call to its core (IOF-83). Three kinds of gateway speak the same service: a Linux computer with BlueZ, a Zephyr board, and a phone (IOF-142 to IOF-144). This design covers all three. Unlike the other two, a phone may meet a device where it has no network, so it holds what it carries.

## Problem

Requirements v2 asks that a device reach IoF over BLE through every kind of gateway, to reach as many devices as possible (IOF-142, IOF-143, IOF-144). A BLE device has no device server of its own: the gateway has to be both the device server and the connector, and it has to work with whatever radio it is built on. The protocol design says that anything that can carry bytes can carry a flag set and a report ([protocol](protocol.md)); this design says how bytes travel over GATT.

## Requirements

### Goals

- IOF-83: the transport is code beside the core, and the core's tests do not change.
- IOF-82: a gateway connector passes the conformance suite against an unchanged server.
- IOF-142, IOF-143, IOF-144: one GATT service, one set of rules, for a BlueZ gateway, a Zephyr gateway and a phone.
- IOF-144: a phone carries a report to IoF and IoF's answer to the device, even when it can never reach both at once.
- IOF-101: the firmware decides when a device's report goes.
- IOF-120: the connector key stays out of everything but the check-in call. On a Zephyr or phone gateway it need not reach the radio at all.
- IOF-4, IOF-18: a flag set or report of any size travels, as far as the firmware's buffers allow.

### Non-goals

- **Pairing and bonding.** Flag sets are signed by IoF and checked by the device, so a link needs no encryption for IoF's sake. A firmware developer who wants an encrypted link sets the characteristics' permissions in the Zephyr configuration.
- **A BLE gateway that is a device server for other things.** The gateway only relays IoF's two messages.
- **Mesh, Bluetooth Classic and BLE audio.**
- **An iOS library.** The phone library is for Android. An iOS one follows the same rules.
- **Publishing the phone library to a package repository.** IOF-168 covers the Leshan connector only.
- **Fetching a flag set for a device the phone has not met.** A check-in call tells IoF the device checked in, so the phone makes one only for a device that did.

## Constraints

| Constraint | Source |
|---|---|
| The core exchanges whole flag sets and reports with the transport, and a transport reassembles | [Protocol](protocol.md), "Agent core and transport" |
| A connector keeps a report until it gets 200 or 400, one request at a time per device, and passes bytes unaltered | Protocol design, "Connector interface" |
| Nothing in the agent core uses a Zephyr include | AGENTS.md; IOF-127 |
| The consumer sets budgets, such as buffer sizes and timeouts, and IoF has no default where a wrong one is unsafe | AGENTS.md, "The consumer decides" |
| A flag set is bigger than one ATT write | IOF-18 |

## Design

### The service

One primary GATT service. Its UUIDs are fixed, because every gateway has to find every device; a firmware developer does not choose them.

| Characteristic | UUID | Properties | Holds |
|---|---|---|---|
| Service | `6f1f0001-5a3c-4c1e-9b7a-2d4e8c0a1f00` | | |
| Device ID | `6f1f0002-5a3c-4c1e-9b7a-2d4e8c0a1f00` | read | The device ID the firmware gave the agent, UTF-8 |
| Flag Set | `6f1f0003-5a3c-4c1e-9b7a-2d4e8c0a1f00` | write | A flag set, in chunks |
| Report | `6f1f0004-5a3c-4c1e-9b7a-2d4e8c0a1f00` | notify | A report, in chunks |
| Control | `6f1f0005-5a3c-4c1e-9b7a-2d4e8c0a1f00` | write | One opcode byte |

A device advertises the service's UUID while it wants contact. Whoever finds the UUID may connect.

### Chunks

A flag set or report is cut into chunks of at most the ATT payload (the MTU less 3 bytes). Each chunk is one byte of flags followed by up to that much of the message:

| Bit | Meaning |
|---|---|
| 0 | First chunk of a message |
| 1 | Last chunk of a message |
| 2 to 7 | Zero. A reader refuses a chunk with any of them set, so a later version can use them |

A message of one chunk has both bits set. A first chunk drops any partial message before it. A chunk that is neither first nor follows one, a message longer than the receiver's buffer, a chunk whose first byte is missing, or one that sets a bit this version does not define is dropped with the message it belongs to. A device answers such a Flag Set write with an ATT error, so the gateway ends the contact; the device reports nothing for the set, and IoF offers it again at the next contact. A write that arrives while the core still checks the last set is answered with an ATT error too, and the set it carried is dropped. ATT writes and notifications arrive in order, so chunks carry no sequence number. A Flag Set write is a write with response, so the gateway waits for each chunk to be taken; a message of zero length is one chunk holding only the flags byte.

### Control opcodes

| Opcode | Name | Sent by | Meaning |
|---|---|---|---|
| 1 | Delivered | gateway | IoF took the last report with 200. The device calls `iof_core_report_delivered` for it |
| 2 | Refused | gateway | IoF refused the last report with 400. The report stays pending |
| 3 | Contact | gateway | IoF answered with nothing to deliver. The device calls `iof_core_contact` |

A write of any other value, or of more or fewer than one byte, is refused with an ATT error.

### One contact

1. The device advertises, when the firmware calls `iof_ble_advertise`. This is the firmware's policy for when a device reaches IoF (IOF-101).
2. A gateway connects, reads Device ID and enables notifications on Report. This is the check-in.
3. The device notifies one message on Report: its pending report if it has one, otherwise a message of zero length. The pending report is taken from the core and stays pending until delivered.
4. The gateway makes the check-in call with the device ID and the report, if any, and waits for IoF to answer, retrying as the connector interface says.
5. For 200, the gateway writes Delivered when it sent a report, then writes the flag set if IoF answered with one, or Contact if it sent no report and IoF answered with none. For 400 it writes Refused, and nothing else.
6. The device gives a whole flag set to the core, on the system work queue, and reports the result in its next report. It counts the set as server contact only when the core holds it, because a set the core refuses may be anyone's. It counts Delivered and Contact as server contact, but not Refused.
7. The gateway keeps the connection for the time its operator set (the linger) for another report. When the firmware's policy sends one (`iof_ble_report_send`), the device notifies it, and the gateway repeats steps 4 and 5. After the linger passes with nothing, the gateway disconnects, and the device stops advertising when the firmware says.

The Linux and Zephyr gateways hold nothing between connections; "The phone" says what a phone holds. A report the device never got Delivered for stays pending on the device, so a dropped link, a gateway that restarts and an IoF that is down all end the same way: the report goes again at the next contact. This is why the gateway has no queue, and why the retry rule of the connector interface ends at the link: a gateway that gives up on a report because the link dropped has lost nothing.

### The agent's transport

`agent/ports/zephyr/src/ble.c`, in the Zephyr package, declared in `iof/ble.h`, with the framing and the contact rules in the core's [`iof/ble_link.h`](../agent/core/include/iof/ble_link.h) and `src/ble_link.c`, which use no Zephyr API, so tests can drive them without a radio, and other ports' BLE transports can share them ([Shared BLE framing](transports.md#shared-ble-framing)). They are not one of the core's sources (`agent/core/sources.cmake`). It adds no call to the core. The application owns the Bluetooth stack and calls `bt_enable`, as it owns the LwM2M client for the LwM2M transport.

| Call | Meaning |
|---|---|
| `iof_ble_init(device_id)` | Keep the device ID that Device ID returns. Called once, after `iof_init` and `bt_enable` |
| `iof_ble_advertise(param)` | Start advertising the service, connectable, with the advertising parameters the firmware passes. IoF sets none, because the interval is the firmware's trade of battery against delay |
| `iof_ble_advertise_stop()` | Stop advertising |
| `iof_ble_report_send()` | Notify the pending report on the open connection. `IOF_ERR_BUSY` while one waits for Delivered or Refused; `IOF_ERR_SEND` when no gateway is subscribed; a code of `iof_core_report_take` such as `IOF_ERR_NO_REPORT` when none waits, which sends nothing |

The transport sizes its report buffer from `CONFIG_IOF_BLE_REPORT_SIZE` and holds a flag set in a buffer of `CONFIG_IOF_RECEIVE_BUFFER_SIZE`, so a larger flag set is dropped with its message. The firmware developer sets both; neither has a default. The connection's MTU is the radio's: the firmware developer sets the stack's buffers as for any GATT service. The transport serves one gateway at a time and disconnects any other that connects. `CONFIG_IOF_BLE_REQUIRE_ENCRYPTION` makes every characteristic need an encrypted link, so a gateway must pair and bond first; it is off unless the firmware developer sets it, because bonding is the product's choice.

The device trusts what a connected gateway writes to Control, and no more: a gateway that lies about Delivered makes the device forget a report that never reached IoF, which IoF recovers from by the sequence gap rule of the protocol design, and one that writes Contact restarts the device's limit on time without server contact, so a trial flag the firmware has read does not revert for lost contact while a stranger keeps writing it. A firmware developer who cannot accept that sets `CONFIG_IOF_BLE_REQUIRE_ENCRYPTION`.

### The gateways

All three speak the service above and make the connector interface's check-in call, so IoF cannot tell them apart.

| Gateway | Where the connector runs | How it reaches the radio |
|---|---|---|
| Linux with BlueZ | On the Linux computer. It holds the connector key | BlueZ over D-Bus, as a GATT client |
| Zephyr | On a host computer, which holds the connector key. The Zephyr board is the radio | A Zephyr application is the GATT client and relays chunks to the host over a byte stream (a UART, or a socket in tests) |
| Phone | In the phone's app, through a library | The phone's Bluetooth API, behind an interface the app or the library's Android binding fills in |

**Linux.** The gateway program, `connectors/ble-gateway`, finds devices advertising the service, connects to each, and runs the contact above. Its operator gives it IoF's URL and its connector key, the retry waits, the timeout and the linger. It handles one contact per device at a time and several devices at once.

**Zephyr.** The Zephyr gateway's radio, `connectors/ble-gateway/zephyr-radio`, is a GATT client. It scans for the service, connects, reads Device ID, subscribes to Report, and relays between the radio and a byte stream in frames: a 16-bit big-endian length of what follows, a type, and a body.

| Type | Direction | Body |
|---|---|---|
| 1 Connected | board to host | The largest payload of a chunk the radio carries, as 16 bits big-endian, the connection's number (one byte, which the board raises by one for each device it connects to), then the device ID, UTF-8. The board sends it before it subscribes, so the host knows the device before its first message |
| 2 Report chunk | board to host | One chunk of the device's report, as notified |
| 3 Disconnected | board to host | none |
| 4 Done | board to host | The last frame of type 129 or 130 was written to the device |
| 5 Failed | board to host | It was not: the device refused the write or the link failed. The host ends the contact |
| 129 Flag set chunk | host to board | The connection's number, then one chunk, to write to Flag Set |
| 130 Control | host to board | The connection's number, then one opcode |
| 131 Disconnect | host to board | The connection's number |

The host sends one frame of type 129 or 130 at a time and waits for Done or Failed, so the board holds no more than one chunk. The board drops, without an answer, a frame whose number is not the current connection's, so a frame the host sent for a device that has gone, such as a late Disconnect, never reaches the next device. The board has one connection at a time, so a second device waits until the first disconnects. The connector key never reaches the board, which only relays bytes it cannot read. The host side is the same program as the Linux gateway, given a stream in place of BlueZ.

### The phone

`connectors/ble-android` is a Java library (Java 8 language level, so any Android app can use it, in Java or Kotlin). It has two parts: the gateway, which uses no Android API and so is tested in CI against emulated GATT peers; and `AndroidGattLink`, which fills in the gateway's `GattLink` interface with Android's Bluetooth API. The app scans for the service, connects, and gives the link to the gateway. The check-in call is the library's only network use.

A phone differs from the other gateways in one way: it can be in range of a device with no way to IoF, and reach IoF only after it has left. So it holds, on the phone's storage, for each device:

| Held | Until |
|---|---|
| A check-in IoF has not answered, with the newest report the device sent if it sent one | IoF answers 200 or 400. The report is also dropped when the device next sends a message with no report; a sync cannot learn that another gateway has delivered it since |
| A report IoF answered whose answer the device has not been told | The device next sends a message, or the answer grows too old |
| The flag set of IoF's last answer, not yet written to the device | It is written whole, a newer answer replaces it, or it grows too old |

**In contact.** For each message the device notifies, the phone holds it, then makes the call. When IoF answers, the contact goes as above. When IoF cannot be reached, the phone writes what it holds from an earlier answer: Delivered or Refused only when the message is byte for byte the report IoF answered, because the device acts on either for the report it has just sent, and then the flag set. It never writes Contact from memory.

**Sync.** The app asks the gateway to sync when the phone gets a network. For each held check-in, one device at a time, the gateway makes the call, with the report if one is held and `{}` if not, and holds the answer. This is how a flag set reaches a phone before the device is in range again. It stops at the first call that cannot reach IoF, and passes over a device whose call IoF answers with 413 or 414.

**Only the newest report** of a device is held. A report the device was not told was delivered is still pending on it, and the next one carries its changes too ([protocol](protocol.md), "Report"), so the older copy adds nothing. A message with no report means the device has none pending, so the phone drops the one it holds: it reached IoF another way, and sending it now could replace newer state.

**Age.** The app sets how long after IoF's answer the phone may hand it on without asking IoF again. It has no default: a held set can be from before a flag was disabled, and a late Delivered restarts the device's limit on time without server contact. An answer IoF has just given is always handed on.

**Compared with the connector interface.** The protocol design has a connector store no flag set, because the next check-in fetches the current one. The phone stores one only until it is written, and any call that reaches IoF replaces it.

### Versions

The service's UUID is the version: an incompatible change gets a new service UUID, which an old device does not advertise and an old gateway does not look for, so old and new can share a radio. A change that adds an opcode or a flags bit is compatible, because an old device refuses what it does not know and an old gateway does not send it.

### State and data

The device holds nothing new: the pending report is the core's, and whether one waits for Delivered is a flag in RAM, lost at a restart, after which the report is sent again. A Linux or Zephyr gateway holds nothing between connections. A phone holds what "The phone" lists, one file per device, named for a hash of the device ID, since anyone in radio range chooses that ID.

## Alternatives considered

**The Zephyr radio in `gateways/zephyr`.** It lost because only the gateway program uses the Zephyr radio, so the radio sits inside `connectors/ble-gateway` rather than in a top-level folder of its own.

**The gateways in `connectors/ble-gateway-example` and `connectors/phone`.** It lost because every connector is one to copy, so an `-example` suffix says nothing, and `phone` says neither what the library carries nor where it runs. The folders are named for the protocol and the implementation, as the [protocol design](protocol.md) says under "Connector interface".

**Write the flag set to a Flag Set characteristic with a long write.** One call for the gateway. It lost because the stack must hold the whole set before it hands anything to the transport, and whether a long write is cut off at the end of the message differs by stack.

**Carry the report on a read.** The device would not need notify. It lost because the device would not know the report was read, and the gateway would poll.

**L2CAP connection-oriented channels.** A byte stream with flow control and no chunks. It lost because phones' support differs, and it is another thing every gateway has to get right.

**The gateway keeps a queue of reports.** The MQTT connector does. It lost because a BLE device that is in range is the one that holds the report, and the device keeps it until Delivered, so a queue would repeat that state in a place that loses it at a restart.

**The Zephyr gateway calls IoF itself.** One program fewer. It lost because it puts the connector key on a board that has no safe place for it, and needs an HTTPS client and its certificates on the board.

**The phone writes Delivered as soon as it holds a report.** The device would stop sending it. It lost because the device would count server contact that has not happened, and a lost phone would lose the report.

**The phone fetches sets ahead for every device it has met.** A set that disables a flag would reach a phone before it went out of coverage. It lost because each call tells IoF the device checked in.

**One mobile library for every platform, from the Rust gateway.** One implementation of the contact. It lost because it adds cross-compilation and generated bindings to every app's build, for one platform today.

**Pairing and encryption for every link.** It lost because the flag set is signed, and the cost lands on every phone, gateway and device, for no protection IoF's messages lack.

## Failure modes and risks

| Failure | Detection | Behaviour | Reach |
|---|---|---|---|
| The link drops during a report | The gateway sees a disconnect with no complete report | Nothing reaches IoF. The report stays pending and goes at the next contact | One device |
| The link drops during a flag set | The device has no last chunk | It drops the partial set. IoF offers the set at the next check-in | One device |
| IoF is down | The check-in call fails | The gateway retries within the linger. If the linger passes, it disconnects. The device keeps its report | Devices in range |
| The gateway writes Delivered for a report IoF did not take | None on the device | The device forgets it. The sequence gap makes IoF ask for a full report | One device |
| A second gateway connects at once | The radio allows one central unless the firmware allows more | The second waits. Devices are not harmed | One device |
| A flag set is larger than the device's buffer | A chunk goes past the buffer | The device drops the set and answers the write with an ATT error; the gateway ends the contact. IoF shows no refusal, because no report names the set, and offers it again at each contact, so the set stays pending until the firmware's buffer is raised | One device |
| A gateway runs out of range | No connect | Nothing changes on either side | One device |
| A phone cannot reach IoF | The check-in call fails | It holds the check-in and the report, and sends them at the next sync or contact | Devices that phone meets |
| The app is removed or the phone lost | None | What it held is gone. The device still has every report it was not told was delivered. A report IoF had not taken goes at a later contact | Devices that phone met |
| A device delivers newer reports through another gateway while a phone holds an older one | None, until the device next sends the phone a message | A sync before then sends the older report. IoF ignores it, as [Over a poor link](protocol.md#over-a-poor-link) says. An agent that sends no take number is the exception, for a report under the last sequence number: IoF applies it and may show older states | One device |
| A flag is disabled after a phone fetched a set that turns it on | None on the phone | A phone with no network may write the older set, until the age the app set. The device turns the flag off at its next contact with IoF reachable | Devices that phone meets |

## Privacy

The device ID is readable by anyone in radio range who connects, and so is the advertisement. An operator who treats a device ID as personal data should not use a device ID that names a person. A device does not advertise unless the firmware asks, so the exposure is as long as the firmware chooses.

## Security

**New entry point:** the GATT service, writable by anyone in radio range unless the firmware developer requires an encrypted link. A write can only be a chunk of a flag set, which the core refuses unless signed by the operator's key for this device with a rising number, or a control opcode. A forged Delivered, Refused or Contact has the effects in "The agent's transport" and no more. A forged flag set can't turn a flag on, and a refused one is not server contact. A connection held open by a stranger keeps a legitimate gateway from connecting, which stops flag sets reaching the device until the stranger leaves; the firmware can disconnect it after a time of its choosing.

**New secret:** none on the device. The connector key is on a Linux gateway's computer, the Zephyr gateway's host or the phone's app, and the check-in call carries it to nothing else (IOF-120). A phone is easier to lose than either: the app keeps the key where its platform keeps secrets, and the operator revokes a lost phone's key (IOF-73). One key may act for any device ([protocol](protocol.md)), so a fleet gives each phone its own.

**A phone's storage:** it holds device IDs, reports and signed flag sets, whose flag names are readable. It belongs in the app's private storage. A stranger in range who uses a device's ID can be given the set held for it, which the real device then gets again from IoF, and can replace the report held for it, which the real device still has. Neither changes a flag.

**Threats:** a stranger can read the device ID, hold a device's one connection so a legitimate gateway can't connect, and, without an encrypted link, keep a device's limit on time without server contact from passing. They can't change a flag.

## Validation

- **Framing and contact rules** (`ble_link.c`): a test on Linux with no Zephyr (`agent/core/test/ble_link_test.c`) and a Zephyr test on `native_sim`, each with no radio and the real core, drive every chunk and opcode case, a set across chunks, a drop in the middle, and each Delivered, Refused and Contact (IOF-83, IOF-127). The transport's GATT code builds on `native_sim` with the Bluetooth host, with and without the encrypted link.
- **Conformance:** the gateway's adapter, whose devices are simulated GATT servers speaking this design's chunks and opcodes, passes the suite against an unchanged server (IOF-82). The gateway's own tests cover each way a contact ends against a stub of IoF's check-in call, and the frames against a board played by the test.
- **End to end:** `scripts/test-ble-end-to-end.sh` runs the agent on `native_sim`, the gateway program and the real server, joined by a simulated gateway board that speaks the Zephyr gateway's frames over a socket: a flag change reaches the device, which confirms it, and its report comes back. It then stops the gateway program and sends the board frames with an old connection number, which it must answer with nothing. It leaves out the radio and the GATT service.
- **Phone:** the library's tests run its gateway against emulated GATT peers and a stub of the check-in call, with no phone: each way a contact ends, and holding a report and a flag set across a restart of the app. Its adapter passes the conformance suite against an unchanged server (IOF-82). The Android binding and an example app build into an APK; no test runs them. A person should run the example app against a real device (IOF-144).
- **Radio:** `scripts/test-ble-radio.sh` runs the agent with its GATT service (`ble.c`) and the Zephyr gateway on `nrf52_bsim`, Zephyr's BLE simulation, over BabbleSim's simulated radio, with the gateway program on the gateway board's UART (a pseudo-terminal) and the real server: a flag change reaches the device over the radio, which confirms it, and its report comes back (IOF-142, IOF-143). It does not run the BlueZ radio, which needs an adapter and runs on hardware.
- **The BlueZ radio** builds in CI as a feature of the gateway; the Zephyr gateway builds on `native_sim`, `nrf52_bsim` and the nRF52840 DK.

## Rollout and back-out

1. This design.
2. The transport and its tests.
3. The Linux gateway and its adapter.
4. The Zephyr gateway.
5. The phone's library.

**Back-out:** the transport is off unless the application sets `CONFIG_IOF_BLE`; turn it off and the device's flags are unaffected. Stop the gateway and devices keep their flags and turn nothing off, so disable flags first.

## Open questions

None.

## References

- [Protocol design](protocol.md): the messages, the connector interface and the core's transport calls.
- [Bluetooth Core Specification, volume 3, part G](https://www.bluetooth.com/specifications/specs/core-specification-6-0/): GATT and ATT.
