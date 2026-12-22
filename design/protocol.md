# Deliver signed flag sets through a fleet's own device server

| | |
|---|---|
| Author | Noah Grant |
| Team | IoF |
| Reviewers | Noah Grant: every decision, above all report delivery, retry and connector keys |
| Kind | Proposal |
| Google Doc | None yet |
| Requirements | [IoF requirements](../requirements/iof.md) |
| Code | None yet |
| Related | [Research](../research/2026-11-18-iot-feature-flags.md), [follow-up research](../research/2026-11-18-iot-feature-flags-followups.md) |

## Summary

IoF signs a complete flag set for each device, and a small connector in the fleet's device server carries it down and carries reports back. This comes first because the server and the device agent both build on it, and devices in the field will run it for years. It costs every fleet a connector, trusts that connector for device status, and ties each released protocol version to the server for good.

## Problem

The research found no feature flag product designed for IoT devices, only general flag platforms whose C++ SDKs assume larger systems, and device platforms that move configuration without flag behaviour ([research](../research/2026-11-18-iot-feature-flags.md), a negative finding). IoF's requirements ask for flags that reach sleeping devices through a server IoF doesn't control, and that a device can undo by itself.

Nothing is built yet. The bytes a device accepts are the hardest thing to change later (IOF-108), so they are settled before the server or agent.

## Requirements

### Goals

- IOF-45, IOF-46, IOF-82, IOF-83: the IoF server and the agent core exchange two opaque messages, a flag set and a report. Anything that can carry bytes can carry them.
- IOF-15, IOF-113, IOF-114, IOF-19: IoF returns the current flag set at each check-in until a report shows the device holds or refused it. A device with nothing new sends nothing, apart from the LwM2M 1.0 subscription IOF-19 allows.
- IOF-17, IOF-18: a device verifies and stores a whole flag set before any flag changes, however many messages carried it.
- IOF-36 to IOF-39, IOF-90: each set is signed, names one device, carries an increasing number and verifies against one of two keys.
- IOF-134 to IOF-136: IoF signs with a key its signer offers and the device reports holding, whether the key is a file or in a service the operator runs.
- IOF-76 to IOF-80, IOF-98, IOF-99: version limits travel in the set so the device enforces them offline. IoF applies hardware limits before signing.
- IOF-23 to IOF-30, IOF-32, IOF-116, IOF-117: reports carry each flag's state, and a retry names the one revert it clears.
- IOF-294: a report says that the agent confirmed a flag by the condition the firmware developer set, as the [agent design](agent.md#confirming-by-condition) has it.
- IOF-85, IOF-88, IOF-89, IOF-105, IOF-107: reports and sets carry enough to run restart flags and name why a change is waiting.
- IOF-111, IOF-112: a refusal is reported with its reason.
- IOF-126: an operator's request for a full report travels in the next flag set.
- IOF-279 to IOF-282: over a link that delays, reorders, duplicates and drops messages, a device ends on the last set, late reports change nothing, and the docs say what is guaranteed.
- IOF-108 to IOF-110: messages and the connector interface are versioned.
- IOF-47, IOF-84, IOF-101 to IOF-103: an LwM2M transport and a reference connector, with the object ID and report timing chosen by the consumer.
- IOF-120: connector keys reach the check-in call and nothing else.
- IOF-121, IOF-122: the platform is Rust and the Zephyr agent is C.
- IOF-127: the agent core depends on no Zephyr API.
- IOF-123: the LwM2M transport follows the LwM2M version the application already uses.

### Non-goals

- **Server internals** (storage, targeting resolution, change log, API and CLI): the server design.
- **Agent internals** (flash layout, detecting reset causes, the firmware API, and whether the C message code is generated or handwritten): the agent design. This doc fixes only what the other side can observe.
- **Signed reports** (IOF-115): they need a key on every device.
- **A registered LwM2M object ID** (IOF-104): consumers pick their own.
- **MQTT and other transports** (IOF-62): the interfaces leave room; none is built now.
- **A Rust embedded agent** (IOF-124): planned after the MVP.
- **A Rust LwM2M server** (IOF-125): planned after the MVP.

## Constraints

| Constraint | Source |
|---|---|
| A flag set applies whole or not at all | IOF-17 |
| IoF adds no message when nothing has changed | IOF-19 |
| The agent never restarts a device | IOF-86 |
| Devices run old agent code for years | IOF-108 |
| A sleeping LwM2M device is reachable only briefly after it contacts its server | LwM2M Queue Mode ([follow-up research](../research/2026-11-18-iot-feature-flags-followups.md), section 3.5) |
| The consumer chooses the LwM2M version. Send exists only from 1.1, and Zephyr's client defaults to 1.0.2 | Noah Grant, 2026-12-01; follow-up research section 3.7 |
| Zephyr marks outgoing block-wise transfer experimental | [Zephyr 4.3 `Kconfig`](https://github.com/zephyrproject-rtos/zephyr/blob/v4.3.0/subsys/net/lib/lwm2m/Kconfig), `LWM2M_COAP_BLOCK_TRANSFER` |
| A device may have no trusted clock | Research, section 5.15 |

## Architecture

```mermaid
sequenceDiagram
    participant D as Device (transport + agent core)
    participant C as Device server + connector
    participant I as IoF server
    D->>C: check-in
    C->>I: POST check-ins {}
    I-->>C: {flag_set}
    C->>D: flag set
    Note over D: verify, store, apply
    D->>C: report (when the firmware sends it)
    C->>I: POST check-ins {report}
    I-->>C: {}
```

| Part | Responsible for | Talks to |
|---|---|---|
| IoF server | Flags, targeting, device state, signing | Operators, connectors |
| Connector | Relaying bytes and reporting check-ins | IoF server; lives in or beside the device server |
| Device server | The device connection, unchanged | Connector, devices |
| Transport | Moving bytes over the device's protocol; noticing server contact | Device server, agent core |
| Agent core | Verifying, storing, applying, reverting, building reports | Transport, platform layer, firmware |
| Platform layer | Storage, signature check and reset cause on one platform | Agent core |
| Firmware | Declaring, reading and confirming flags; restart and report timing | Agent core |

## Design

### How it works

1. A device checks in. The connector calls IoF with the device ID.
2. IoF resolves what that device should have. A set lists only flags the device declared (IOF-13) and leaves out flags that are disabled, reverted on that device or excluded by hardware revision. If the result differs from the last set it built, ignoring any full-report request, it builds a new one with a new number. It returns the set unless the latest report shows the device holds or refused that number.
3. The connector passes the bytes to the device while it is reachable. It doesn't store them; the next check-in fetches the current set.
4. The core checks, in order: signature, protocol version, device ID, number, and that the set fits the storage the firmware allotted (IOF-51, IOF-52). A failure produces a refusal. A refusal names the refused set's number only when the set's signature is valid; for a refusal on signature, or an envelope that can't be read, it names set 0, because anyone who can write to the device link can write a number, and IoF would stop offering the set it names. IoF records a refusal on signature naming set 0 against the device's current set, so it shows the reason (IOF-112), unless the same report holds that set. It keeps offering that set, because anyone who can write to the device link can cause one, and clears the refusal once a report holds the set. A set with the number already held changes nothing and produces a report. A lower number is refused.
5. The core stores the set atomically, then updates flags.
6. The core marks a report ready. The firmware decides when to send it (IOF-101).
7. The connector forwards the report. IoF records it and stops offering that set.

A device IoF has never seen gets an empty set that asks for a full report. When an operator asks for one, IoF builds a new set carrying the request, even if nothing else changed.

**Choosing the key.** IoF signs with the newest key ID that its signer offers and the device last reported holding. For a device it hasn't heard from, it uses the newest the signer offers. If that device refuses on signature, its report lists the keys it holds. When they leave out the key the current set is signed with, IoF signs it again with one of them, unless the set was refused for another reason; when the signer offers none of them, IoF offers the device no set and the refusal stays shown.

**Set numbers** only increase. On SQLite each is the larger of the last number plus one and the server's Unix time in milliseconds. On PostgreSQL they come from a sequence, which starts at the larger of the last number and the clock when it is made and at each move or restore, and rises by one for each set ([decision](server/decisions/2026-12-21-turns-by-project-and-refusing-overload.md)). Either way numbers keep rising after a reinstall or restored backup if the server's clock is right. IoF takes no number from a report, so a false report can't push numbers ahead. A set refused as older is rebuilt once IoF's numbers have passed the one the device holds.

### Flag states

The core keeps one state per declared flag.

| From | To | When |
|---|---|---|
| off | on trial | The held set lists the flag, the firmware version is within its limits, and it isn't reverted |
| on trial | confirmed | The firmware confirms it, or its condition holds |
| on trial | reverted | A crash or watchdog reset after a read in that boot; a reported failure; or the contact limit passes after a read since it turned on |
| confirmed | on trial | The firmware version changes |
| on trial or confirmed | off | The set no longer lists it, lists it as disabled, or the version leaves its limits |
| reverted | off, then on trial if still listed | The set carries a retry for this revert |

Turning off and on again starts a new trial. For a **restart flag**, the state changes at once but the value firmware reads changes at the next restart; the report marks it as waiting, and the core calls the restart handler with `change`, `disable` or `revert`.

Each revert gets a **revert number** from a counter on the device. A retry in a flag set names that number, so an old or repeated retry clears nothing newer. IoF also leaves a flag it knows to be reverted out of that device's set until an operator retries it. This covers a factory-reset device, which has lost its own record.

### Languages

| Part | Language | Why |
|---|---|---|
| IoF server and CLI | Rust | IOF-121 |
| Zephyr agent: core and LwM2M transport | C | IOF-122 |
| Reference connector for Leshan | Java | Leshan is a Java library (Noah Grant, 2026-12-01) |

The agent core is portable C with no Zephyr API (IOF-127). It handles messages with [zcbor](https://github.com/NordicSemiconductor/zcbor), whose library works without Zephyr, and reaches storage, signature checks and reset causes through the platform layer. On Zephyr, that layer verifies signatures with PSA Crypto. A port writes a platform layer and a transport, and reuses the core.

One CDDL file defines both messages. The Rust and C code each implement it, and tests check both against that file and the same test vectors.

### Interfaces and contracts

Nothing exists today, so every interface below is new.

#### Flag set

A COSE_Sign1 message ([RFC 9052](https://www.rfc-editor.org/rfc/rfc9052)) with algorithm ESP256, P-256 with SHA-256 (`-9`, [RFC 9864](https://www.rfc-editor.org/rfc/rfc9864)). The protected header holds the algorithm and a key ID that selects one of the two firmware keys. The external authenticated data is `iof-flag-set`, so no other signature by the same key passes as one. The payload, in CDDL:

```cddl
flag-set = {
  0: [major: uint, minor: uint],   ; protocol version
  1: tstr,                         ; device ID
  2: uint,                         ; set number, 64-bit
  3: [* flag],                     ; flags targeted on
  4: [* tstr],                     ; names of disabled flags
  ? 5: bool,                       ; send a full report
}
flag = {
  0: tstr,                         ; name
  ? 1: [+ limit],                  ; allowed firmware versions
  ? 2: uint,                       ; revert number to retry
}
limit = tstr / [min: version / null, max: version / null]   ; exact, or inclusive range
version = [+ uint]                                           ; three numbers to an older agent, below
```

A flag that isn't listed is off. Deleting a flag therefore needs nothing extra (IOF-94). A disabled name is listed under key 4 so the device can give `disable` as the reason. A range matches a firmware version written as one or more dot-separated numbers, each of 64 bits at most, such as `38.30` or `1.2.3.4`. The agent compares them number by number from the left, and a missing number counts as 0, so `2.3` is `2.3.0` (IOF-98). Any other form, a pre-release such as `1.2.3-rc.1` included, matches only an exact string (IOF-99).

A `version` of other than three numbers is an addition to major version 2: an agent that reads one reports a higher minor number than one that does not. To an agent that last reported a lower one, IoF sends a shorter one padded with zeros, and leaves out a flag whose limits hold a longer one, which keeps it off there ([decision](../requirements/iof/decisions/2026-12-16-dotted-versions.md)). Such an agent still matches a range only to a firmware version of three numbers.

#### Report

Unsigned CBOR:

```cddl
report = {
  0: [major: uint, minor: uint],
  1: tstr,                         ; device ID
  2: uint,                         ; report sequence number
  ? 3: uint,                       ; held set number, present when the device holds a set
  ? 4: full,                       ; present in a full report
  ? 5: [* state],                  ; every flag if full, otherwise changed ones
  ? 6: [set: uint, reason: uint],  ; set 0 unless its signature was valid; 1 signature, 2 device, 3 older, 4 too large, 5 version, 6 malformed
  ? 7: [* uint],                   ; key IDs the firmware holds: in a full report, and with reason 1
  ? 9: uint,                       ; take number: of two reports under one sequence number, the
                                   ; one with the higher was taken later
}
full = { 0: tstr, 1: tstr, 2: [* [name: tstr, restart: bool]] }   ; firmware version, hardware revision, declared flags
state = {
  0: tstr,                         ; name
  1: uint,                         ; 0 off, 1 on trial, 2 confirmed, 3 reverted
  ? 2: bool,                       ; waiting for restart
  ? 3: uint,                       ; revert reason: 1 reset, 2 failure, 3 lost contact
  ? 4: uint,                       ; revert number
  ? 5: bool,                       ; the agent confirmed it by its condition, in state 2
}
```

**Confirmed by condition** (key 5 of a state) is true only for a confirmed flag whose condition ended the trial, and is left out otherwise, so the firmware's confirm and an earlier agent say nothing. An earlier server skips it and shows the flag confirmed.

A device sends a full report on first start, after a firmware version change and when a set asks for one, and keeps it due across restarts until one is delivered. A request in a set is saved before the set, so no power cut leaves the set held and the request lost; a device that cannot save the request does not take the set. This addition came before the first release, so the version stays `[1, 0]`. Otherwise it sends changes. Changes stay pending, and accumulate, until the transport confirms delivery of a report that carried them. That includes the change of a flag the running firmware no longer declares, such as a revert before a firmware update removed the flag. A gap in sequence numbers makes IoF ask for a full report. [Over a poor link](#over-a-poor-link) says how IoF applies reports that come late or twice.

#### Over a poor link

A link may delay, reorder, repeat and lose messages for any length of time. One thing is asked of it: a transport calls `iof_core_report_delivered()` only once the report is where it can't be lost, which is with the device server and its connector (see [Connector interface](#connector-interface)). A report gains one key, the take number (9), and IoF's rules for reports change. An older server ignores the key, and an older agent sends none, so the version stays `[2, 0]`.

**The take number.** The agent sends a report again under the same sequence number until it is told it arrived. A take that says something else than an earlier one under that number has a higher take number, restarts included, and one that says the same in the same boot is the same bytes. The core makes it from a number for the boot, one higher than that of the last boot that took a report, and a count of the takes in this boot that said something new (`boot << 16 | count`). The boot's number is saved before its first report leaves, one write for each boot that reports, and a take that can't save it fails. When the saved number is damaged, that boot's reports carry no take number.

| A message that is | Does |
|---|---|
| A set lost, however many times | Offered again at each check-in until the device holds or refuses it |
| A set older than the one held | Refused as older; nothing changes |
| The held set again | Changes nothing, and is reported (IOF-114) |
| A report lost before the device heard it arrived | Taken again, under the same number, with every change since and a higher take number if it says more |
| The last recorded report again | Ignored: it answers no request made since |
| A changes-only report older than the last recorded | Ignored |
| A full report older than the last recorded, with no newer set held | Ignored; from number 0, a full report is asked for and its key IDs are added to the record |
| An older report refusing the current set, while a full report is asked for | Its key IDs are recorded, and the refusal, one on signature only if they leave out the set's key; nothing else of the report |
| A full report older than the last recorded, holding a set newer than the recorded one | Applied: the device started its numbers again |
| A report with the same number as the last and a lower take number | Taken before the last: treated as an older report |
| Any other report with the same number as the last | Applied, except that a changes-only one takes no flag out of reverted |
| A number skipped | IoF asks for a full report |

**A device that starts its numbers again.** A factory reset, or a sequence number that can't be read, makes the device report in full from 0. That report holds no newer set, so it reads as a late copy of the device's first report: IoF applies nothing and asks for a full report. The set that carries the request has a new number, so the full report that answers it holds a set newer than the recorded one and is applied. A late copy of the first report therefore costs one request, and changes no version or state.

The set that carries the request must be one the device accepts, and its firmware may hold other keys than the record does (IOF-135). So IoF adds the key IDs of that report from 0 to the recorded ones, which widens what it may sign with and still picks the newest key the signer offers. When the device refuses the set, its report is numbered below the recorded one too. IoF takes from it the refusal and the key IDs, only while it asks for a full report, and only when it refuses the current set: by number, or on signature, which names set 0, from a device that holds no set. A refusal on signature may be a late copy about an earlier set, so IoF marks the current set refused only when the keys it lists leave out the one that set is signed with. A late copy of a signature refusal taken before the device's keys changed can still put old key IDs on record, and mark the set refused if the signer offers none of them, until the device's next report that lists its keys.

**An agent that sends no take number.** Of two takes under one number IoF can't tell which is the older, so it applies each as it arrives, and only an exact repeat of the last is ignored. A flag that changed between the takes is sent again under the next number, which puts IoF right, unless the device restarted between them. No changes-only report takes a flag out of reverted without a retry. A full one can change the state shown, but the revert record stays, so IoF still leaves the flag off.

#### Connector interface

```
POST /connector/v1/devices/{device_id}/check-ins
Authorization: Bearer <connector key>

{"report": "<base64>", "fields": {"<name>": "<value>"}}   each member optional
200 {"flag_set": "<base64>"}  or  200 {}
```

`fields` carries the values of the device's fields defined as set by the connector, which the device server knows and the device does not (IOF-348). It is JSON beside the device's messages, which do not change. The [fields design](fields.md#fields-the-connector-sets) says what IoF takes from it; nothing in it makes IoF answer 400.

| Answer | Connector does |
|---|---|
| 200 | Delivers any flag set |
| 400 | Drops the report: it is malformed or names another device |
| 401, 403 | Stops and alerts its operator |
| 429, 5xx, no answer | Keeps the report and tries again, at the next check-in at the latest, and no sooner than an answer's `Retry-After` says |

A server past what it can serve answers 503 with `Retry-After`, a whole number of seconds ([server decision](server/decisions/2026-12-21-turns-by-project-and-refusing-overload.md)). Every connector IoF includes, and `iof-client`, waits at least that long before it sends the check-in or request again, so a fleet that is turned away does not add to the overload. An HTTP date in `Retry-After`, which IoF never sends, is ignored.

A connector must:

1. Call at each check-in and for each report.
2. Keep a report until it gets 200 or 400.
3. Send one device's reports in order, one request at a time.
4. Pass both messages unaltered.

The device ID is the string the firmware gives the agent. It must equal the ID in the URL.

The connectors IoF includes live under `connectors/`, each in a folder named `<protocol>-<implementation>`, or for the protocol alone where it has one implementation, such as `lwm2m-leshan`, `ble-android` or `mqtt`. Every one is an example for an integrator to copy or adapt, so no name marks one as an example or as the one to run.

#### Agent core and transport

| Call | Direction | Meaning |
|---|---|---|
| `iof_core_receive(buf, len)` | Transport to core | A whole flag set arrived. The transport reassembles it |
| `iof_core_contact()` | Transport to core | Server contact succeeded; restarts the contact limit |
| `iof_core_tick()` | Platform to core | Called at intervals the platform chooses; counts powered-on time without server contact, and what each flag's condition waits for |
| `iof_core_report_take(buf, cap, len, sequence)` | Transport to core | Write the pending report into `buf`, up to `cap` bytes, with its length and sequence number; it carries a take number. Returns `IOF_ERR_NO_REPORT` when nothing waits, `IOF_ERR_TOO_SMALL` when it does not fit and `IOF_ERR_STORE` when the store can't be read or can't save the boot's take number |
| `iof_core_report_delivered(sequence)` | Transport to core | The device server acknowledged it |

The core signals when a report is ready. The firmware chooses when the transport takes and sends it.

#### LwM2M transport and reference connector

One object, instance 0, with the ID set by `CONFIG_IOF_LWM2M_OBJECT_ID`. It has no default, and the build fails without it.

| Resource | Type | Access | Use |
|---|---|---|---|
| 0 Flag Set | Opaque | Write | Large sets arrive block-wise; Zephyr's write callback gives offset, total size and last block |
| 1 Report | Opaque | Read, observable | The pending report |

A connector that writes a set block-wise gives the set's whole size in Size1 on the first block. Zephyr 4.3 keeps only the first block of a block-wise write without it, and still answers success. A write answers success once the bytes arrive; acceptance or refusal comes in the report. Registration and registration-update completion call `iof_core_contact()`.

How the report travels follows the application's LwM2M version:

| Build | Report sent by | Delivered when | Cost |
|---|---|---|---|
| LwM2M 1.1 | Send | The Send reply is successful | No message unless there is a report |
| LwM2M 1.0 | Notify on resource 1, which the connector observes after each registration | The notification is acknowledged | One extra exchange at each registration, even with nothing to report. IOF-19 allows it |

Either acknowledgement calls `iof_core_report_delivered()`. The application owns Zephyr's client and observe callbacks, so it passes those events to the transport. The connector must not set a maximum notify period on resource 1, which would send reports on a timer. Zephyr's default is none.

The reference connector is built on [Eclipse Leshan](https://github.com/eclipse-leshan/leshan) 2.0.0-M18, a milestone release. It calls IoF only for devices whose registration lists the configured object, on registration, update and each report received by Send or Notify.

#### Versions

The version is `[major, minor]`, starting at `[1, 0]`. An addition raises the minor number and uses a new map key, which older readers ignore (IOF-109). A breaking change raises the major number. IoF builds each set in the version the device last reported, `[1, 0]` before any report, and reads every released version. If an addition narrows when a flag may be on, IoF leaves that flag out for agents too old to understand it. Connector interface additions are optional fields; a breaking change gets a new path.

### State and data

| Where | Holds |
|---|---|
| Device | The held set, flag states and revert numbers, which flags were read, powered-on time since contact, report sequence and pending changes, the boot number of the last report taken, two public keys |
| IoF server | The last set number, the signing key if held as a file, the key IDs each device reported, each device's last set, held number, report sequence, take number and a digest of the last report, declared flags, versions and flag states |
| Connector | Reports not yet accepted |

No existing data moves.

## Alternatives considered

**Do nothing: use a device platform's configuration sync and write flags by hand.** No new protocol or connector. It lost because revert, retry and offline version limits would still need building, separately for each platform.

**IoF runs a device server that devices connect to.** One integration fewer. It lost because devices already have a server, and a second connection buys nothing (IOF-67).

**IoF pushes sets to the device server.** Faster for devices that stay connected. It lost because every delivery requirement is "at the next check-in", and push needs a route into each device server.

**One LwM2M resource per flag**, as the follow-up research suggested. Readable with standard tools. It lost because it ties flags to LwM2M and has no single signed unit to apply whole.

**Connector folders named by language, or ending in `-example`.** A folder such as `python-example` or `mqtt-example` said what to copy. It lost because the serial connector is Python too, so the language told the two apart by nothing, and every connector is one to copy, so the suffix said nothing either.

**Flags identified by number.** Smaller messages. It lost because a mistyped number controls the wrong flag.

**Every report is complete.** No sequence numbers, and any lost report heals itself. It lost to the bytes spent on metered links. Revisit if sequence handling proves fragile.

**Require LwM2M 1.1 and report only with Send.** One mechanism and no observation to set up. It lost because the LwM2M version is the consumer's choice.

**A Rust connector over the Leshan demo server's REST API.** No Java. It lost because that API serves a demo, and the [Leshan FAQ](https://github.com/eclipse-leshan/leshan/wiki/F.A.Q.) says it can change in any release.

**A Rust agent core with a C interface.** One implementation of the formats, shared with the server. It lost because the Zephyr package is C (Noah Grant, 2026-12-01). A Rust embedded package comes later (IOF-124).

**Ed25519 signatures.** Dropped because [Mbed TLS doesn't list it as supported yet](https://mbed-tls.readthedocs.io/en/latest/_downloads/0c1fd128629196a40330b1cf10fbe98d/20251125-psa-spec-vs-implementation.pdf).

**Sign every set with every key.** A COSE multi-signature message would carry one signature per key, and devices would need no key reports. It lost because it adds a signature to every set on a metered link, and the operator couldn't see which devices still hold an old key.

**The operator tells IoF which keys each firmware holds.** No new report field. It lost because it asks the operator to keep a table that devices can report themselves.

**Signed reports.** Stops a connector faking status. It lost to the cost of a key on every device.

**Retry whenever a setting changes.** One action fewer. It lost because an unrelated change could re-enable a crashing flag.

**Protocol Buffers for both messages.** One `.proto` file generates the Rust and C message code. It lost because Zephyr's LwM2M 1.1 option already enables a CBOR library by default, and CBOR keeps the standard COSE signature (Noah Grant, 2026-12-01). On other platforms neither format has a clear advantage.

**One shared engine in the server and every agent.** Behaviour would be written once. It lost because the server is Rust and the agent is C, and little logic is duplicated: the messages and version matching.

## Failure modes and risks

| Failure | Detection | Behaviour | Reach |
|---|---|---|---|
| IoF unreachable | Connector gets 5xx or no answer | Devices keep their flags; the connector retries | All devices, until it returns |
| Flag set lost on the way | No report shows its number | Offered again at the next check-in | One device |
| Report lost after delivery to the device server | Sequence gap at the next report | IoF asks for a full report. With no later report, IoF stays stale until an operator asks for one | One device |
| Power cut while applying | Next report shows the held number | Old or new set, never a mix | One device |
| Device refuses a set | Refusal in the report | IoF shows the reason and stops offering that set, unless the refusal is on signature | One device |
| IoF restored from an old backup | The operator performs the restore | Devices accept the restored state. Operator actions since the backup, **disabling a flag included**, are lost and must be redone | All devices |
| IoF's clock is behind after a reinstall or restore | "Older" refusals | Devices keep their flags until the clock is corrected, then IoF rebuilds the sets | All devices |
| Factory-reset device | Full report with sequence 0 | It accepts any validly signed set for its ID, so an old one could be replayed. IoF still leaves out flags it knows were reverted | One device |
| Server mutes LwM2M Send (1.1) | Send call fails on the device; IoF shows changes pending | Report stays pending | Devices of that server |
| Server stops observing, or never observes (1.0) | IoF shows changes pending | Report stays pending until the next registration | Devices of that server |
| Server sets a maximum notify period (1.0) | Reports arrive on a timer | Extra data on the link | Devices of that server |
| Report exceeds one CoAP message without block-wise transfer | The send fails on the device; IoF shows changes pending | Report stays pending until the build enables it | Builds with many flags |
| Duplicate or concurrent check-ins | Repeated number or sequence | Same set returned; older and repeated reports ignored | One device |
| Newer server, older agent | Version in the report | IoF builds that version | None expected |
| IoF signs with a key the device doesn't hold | Refusal for signature, with the device's key list | IoF signs again with a key the device holds. If none matches, IoF offers no set and shows the operator the refusal | One device |
| The signer is unreachable | The signing call fails | IoF keeps serving its last sets. New changes, **disabling a flag included**, wait for the signer | All devices |
| Signing key stolen | No automatic detection | The thief can sign sets for any device they can reach. Rotate by firmware update | All devices with that key |

## Privacy

The protocol carries device ID, firmware version, hardware revision, flag names, flag states, revert reasons and sequence numbers. It has no field for location or user data. A device ID can be personal data if the consumer links it to a person, and flag names are free text that the device server's operator can read, including names of unreleased features. IoF keeps device records until the device is removed (IOF-95); the server design must delete reported state on removal too, and set any retention period.

## Security

**New entry point:** the check-in call, over HTTPS, authenticated by a connector key that reaches nothing else (IOF-120) and can be revoked (IOF-73). In this version one key may act for any device.

**New secrets:** the signing private key, supplied by the operator as a file held by IoF (IOF-39) or kept in a signing service the operator runs (IOF-134); connector keys; two public keys in firmware, rotated by firmware update (IOF-90). A signing service sees every payload IoF asks it to sign.

**Threats:** whoever controls a connector or its key can fetch any device's flag set, report false status for any device, and withhold or delay sets, those that disable a flag included. They can't create or alter a set, and an older set is refused by any device that kept its number. A network attacker is stopped by TLS to IoF and by the signature on the device link. A stolen device gives up its own flag set and public keys. Whoever holds an operator key or the signing key controls the flags, which is bounded by the behaviour already in the firmware.

## Validation

- **Test vectors** for flag sets and reports, used by both server and agent tests, including every refusal reason and a report with key IDs.
- **Key rotation:** a device holding only the older key and one holding both, against a signer offering both (IOF-135).
- **Schema:** every message either side produces in tests is checked against the CDDL file, the Rust side with the [`cddl`](https://github.com/anweiss/cddl) crate.
- **Agent core** on a Linux computer without Zephyr (IOF-127), and on `native_sim` over a test transport without LwM2M (IOF-83): every row of the state table, and a power cut at each write step.
- **Connector tests:** a connector written from the documentation (IOF-46) and one for a non-LwM2M protocol (IOF-82).
- **End to end:** the Leshan connector with a Zephyr device in Queue Mode on LwM2M 1.0 and on 1.1, dropping each message in turn; then 100 simulated devices (IOF-53) and a real board (IOF-50).
- **Compatibility:** from the second release, every earlier agent and connector against the new server (IOF-108, IOF-110).

Version `[1, 0]` doesn't ship if any device ends with a partly applied set, applies a set it should refuse, if a message fails the schema, or if server and agent disagree on a test vector.

## Rollout and back-out

1. Message definitions and test vectors.
2. The server's check-in call.
3. The agent core.
4. The LwM2M transport and the Leshan connector.

Each step is testable alone against the vectors. From then on the server upgrades before any agent or connector that uses a newer version.

**Back-out:** before the first release, change the format freely. After it, `[1, 0]` can't be withdrawn, because devices keep running it (IOF-108). A bad flag is handled by disabling it. Stopping a connector freezes devices on their current flags and turns nothing off, so disable flags first.

## Open questions

None.

## References

- [Roadmap](../research/2026-11-18-iot-feature-flags-roadmap.md)
- [Zephyr 4.3 LwM2M API](https://github.com/zephyrproject-rtos/zephyr/blob/v4.3.0/include/zephyr/net/lwm2m.h): `lwm2m_send_cb`, `lwm2m_engine_set_data_cb_t`
- [Leshan releases](https://github.com/eclipse-leshan/leshan/releases), checked 2026-12-01
