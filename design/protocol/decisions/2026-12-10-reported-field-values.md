# Protocol: a report carries the fields a device reports

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-10 |
| Author | Noah Grant |
| Design | [protocol design](../../protocol.md) |
| Requirements | IOF-260, IOF-301 |

## Decision

A report carries the values of the fields a device reports, as a map under key 8, and the version stays `[2, 0]`, which no release has yet.

## Context

It was written as version 2.1 of the protocol design, a draft awaiting approval when the designs became living documents, so the [protocol design](../../protocol.md) does not hold it yet. `git show e9ac8f4:design/protocol/v2.1.md` prints its full text. It builds on [Protocol: each flag carried as the hash of its name](2026-12-09-flag-identifiers.md), which is proposed too.

## Proposed text

Accepting this decision writes the sections below into the design, in place of the sections of the same name, and adds those the design does not have.

### Requirements

#### Goals

- IOF-45, IOF-46, IOF-82, IOF-83: the IoF server and the agent core exchange two opaque messages, a flag set and a report. Anything that can carry bytes can carry them.
- IOF-15, IOF-113, IOF-114, IOF-19: IoF returns the current flag set at each check-in until a report shows the device holds or refused it. A device with nothing new sends nothing, apart from the LwM2M 1.0 subscription IOF-19 allows.
- IOF-17, IOF-18: a device verifies and stores a whole flag set before any flag changes, however many messages carried it.
- IOF-36 to IOF-39, IOF-90: each set is signed, names one device, carries an increasing number and verifies against one of two keys.
- IOF-134 to IOF-136: IoF signs with a key its signer offers and the device reports holding, whether the key is a file or in a service the operator runs.
- IOF-76 to IOF-80, IOF-98, IOF-99: version limits travel in the set so the device enforces them offline. IoF applies hardware limits before signing.
- IOF-23 to IOF-30, IOF-32, IOF-116, IOF-117: reports carry each flag's state, and a retry names the one revert it clears.
- IOF-252, IOF-253: a flag set carries each flag as an identifier computed from its name, and no two names in one build or project share one.
- IOF-254: a device's records still match after a firmware update that reorders its flags.
- IOF-255, IOF-299: each release publishes a set's size, and a delta set is added only if the sizes show a need.
- IOF-85, IOF-88, IOF-89, IOF-105, IOF-107: reports and sets carry enough to run restart flags and name why a change is waiting.
- IOF-111, IOF-112: a refusal is reported with its reason.
- IOF-260: a report carries the field values the firmware sets, as [fields design v3](../../fields/decisions/2026-12-10-fields-devices-report.md) uses them.
- IOF-126: an operator's request for a full report travels in the next flag set.
- IOF-108 to IOF-110: messages and the connector interface are versioned.
- IOF-47, IOF-84, IOF-101 to IOF-103: an LwM2M transport and a reference connector, with the object ID and report timing chosen by the consumer.
- IOF-301: connector keys reach the check-in call and nothing else.
- IOF-121, IOF-122: the platform is Rust and the Zephyr agent is C.
- IOF-127: the agent core depends on no Zephyr API.
- IOF-123: the LwM2M transport follows the LwM2M version the application already uses.

### Design

#### Interfaces and contracts

##### Report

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
  ? 8: {* tstr => tstr},           ; every field value the firmware has set, by field name: in a
                                   ; full report that has any, and when they change
}
full = { 0: tstr, 1: tstr, 2: [* [name: tstr, restart: bool]] }   ; firmware version, hardware revision, declared flags
state = {
  0: tstr,                         ; name
  1: uint,                         ; 0 off, 1 on trial, 2 confirmed, 3 reverted
  ? 2: bool,                       ; waiting for restart
  ? 3: uint,                       ; revert reason: 1 reset, 2 failure, 3 lost contact
  ? 4: uint,                       ; revert number
}
```

A device sends a full report on first start, after a firmware version change and when a set asks for one, and keeps it due across restarts until one is delivered. A request in a set is saved before the set, so no power cut leaves the set held and the request lost; a device that cannot save the request does not take the set. This addition came before the first release, so the version stays `[1, 0]`. Otherwise it sends changes. Changes stay pending, and accumulate, until the transport confirms delivery of a report that carried them. That includes the change of a flag the running firmware no longer declares, such as a revert before a firmware update removed the flag. **Field values** (key 8) go whole, never as changes, so that an empty map says there are none left. A report carries them when the firmware has set them in this boot and IoF last took others, and a full report carries them when the firmware has set any. The core keeps a mark of the values last delivered, the sum of each field's FNV-1a hash, across restarts, so setting the same values after a start sends nothing (IOF-19). Before a report that says other values than those leaves the core, the core saves that they can't be told, so a restart before the delivery has the values sent again, even ones set back to those last delivered. Until the firmware sets them, no report says anything of them, and a full report without key 8 tells IoF there are none. When one take of a report said other values than another, or said nothing of values that a later take changed, which arrived is unknown, and they are sent again. The version stays `[2, 0]`: this addition came before that version's first release.

A gap in sequence numbers makes IoF ask for a full report. IoF ignores a changes-only report older than the last one it recorded, and accepts any full report.

##### Agent core and transport

| Call | Direction | Meaning |
|---|---|---|
| `iof_core_receive(buf, len)` | Transport to core | A whole flag set arrived. The transport reassembles it |
| `iof_core_contact()` | Transport to core | Server contact succeeded; restarts the contact limit |
| `iof_core_tick()` | Platform to core | Called at intervals the platform chooses; counts powered-on time without server contact |
| `iof_core_report_take(buf, cap, len, sequence)` | Transport to core | Write the pending report into `buf`, up to `cap` bytes, with its length and sequence number. Returns `IOF_ERR_NO_REPORT` when nothing waits, `IOF_ERR_TOO_SMALL` when it does not fit and `IOF_ERR_STORE` when the store can't be read, or can't save that changed field values are leaving |
| `iof_core_report_delivered(sequence)` | Transport to core | The device server acknowledged it |

The core signals when a report is ready. The firmware chooses when the transport takes and sends it.

#### State and data

| Where | Holds |
|---|---|
| Device | The held set, flag states and revert numbers, the mark of the field values delivered, which flags were read, powered-on time since contact, report sequence and pending changes, two public keys |
| IoF server | The last set number, the signing key if held as a file, the key IDs each device reported, each device's last set, held number, report sequence, declared flags, versions and flag states |
| Connector | Reports not yet accepted |

No existing data moves.

### Privacy

The protocol carries device ID, firmware version, hardware revision, flag names and identifiers, flag states, revert reasons, sequence numbers and the field values the firmware sets (IOF-260). It has no field meant for location or user data, but a field value is free text that the firmware chooses, such as a site, and the device server's operator can read it, so it is no place for secrets or personal data. A device ID can be personal data if the consumer links it to a person, and flag names are free text that the device server's operator can read, including names of unreleased features. IoF keeps device records until the device is removed (IOF-95); the server design must delete reported state on removal too, and set any retention period.

### Security

**New entry point:** the check-in call, over HTTPS, authenticated by a connector key that reaches nothing else (IOF-301) and can be revoked (IOF-73). In this version one key may act for any device.

**New secrets:** the signing private key, supplied by the operator as a file held by IoF (IOF-39) or kept in a signing service the operator runs (IOF-134); connector keys; two public keys in firmware, rotated by firmware update (IOF-90). A signing service sees every payload IoF asks it to sign.

**Threats:** whoever controls a connector or its key can fetch any device's flag set, report false status for any device, and withhold or delay sets, kills included. They can set any device's values of the fields marked as reported by devices, which moves it into or out of the groups that match them, so IoF signs sets that turn on or off the flags set for those groups. They can't create or alter a set, and an older set is refused by any device that kept its number. A network attacker is stopped by TLS to IoF and by the signature on the device link. A stolen device gives up its own flag set and public keys. Whoever holds an operator key or the signing key controls the flags, which is bounded by the behaviour already in the firmware.
