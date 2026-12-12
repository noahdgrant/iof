# Protocol: each flag carried as the hash of its name

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-09 |
| Author | Noah Grant |
| Design | [protocol design](../../protocol.md) |
| Requirements | IOF-14, IOF-252, IOF-253, IOF-254, IOF-255, IOF-299 |

## Decision

A flag set carries each flag as the 32-bit FNV-1a hash of its name, as protocol version `[2, 0]`; an agent at `[2, 0]` reads sets of both versions and its report is unchanged; the build, `iof_init` and IoF refuse two names with one identifier; no delta set is added.

## Context

It was written as version 2 of the protocol design, a draft awaiting approval when the designs became living documents, so the [protocol design](../../protocol.md) does not hold it yet. `git show e9ac8f4:design/protocol/v2.md` prints its full text.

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
- IOF-126: an operator's request for a full report travels in the next flag set.
- IOF-108 to IOF-110: messages and the connector interface are versioned.
- IOF-47, IOF-84, IOF-101 to IOF-103: an LwM2M transport and a reference connector, with the object ID and report timing chosen by the consumer.
- IOF-120: connector keys reach the check-in call and nothing else.
- IOF-121, IOF-122: the platform is Rust and the Zephyr agent is C.
- IOF-127: the agent core depends on no Zephyr API.
- IOF-123: the LwM2M transport follows the LwM2M version the application already uses.

### Design

#### Flag identifiers

A flag's identifier is the 32-bit [FNV-1a](http://www.isthe.com/chongo/tech/comp/fnv/) hash of its name's UTF-8 bytes. Both sides compute it from the name alone, so a firmware build needs no server, and two projects may hold the same name or identifier.

Two names that share an identifier are refused wherever they would meet, naming both:

| Where | When | How |
|---|---|---|
| The flag-file generator and the Rust bindings' build script | The firmware build | The build fails |
| The agent core | `iof_init` | A firmware that lists its flags in a header it wrote fails to start, and every flag stays off |
| IoF | Creating a flag | The flag is refused. Names of different projects never meet |

Only the flag set carries identifiers. A report carries names, so IoF can show a flag its firmware declares and it has none of (IOF-14). The agent keeps each flag's record under its name, which fixes its identifier, so a record matches whatever order the build lists the flags in, and one a removed flag left behind never passes to a new flag with its identifier.

A project made before this version could hold two flags with one identifier. A set stays safe: a build can declare only one of them, and a set lists only declared flags. Only a kill of the declared flag turns it off: a kill of the other changes nothing on that firmware.

#### Flag set size

A flag listed on takes 7 bytes and a killed one 5, whatever the name, against the name's length plus 3 or plus 1 at version 1. Each release's notes give the size of a signed set for 0 to 1000 flags, from the `set_sizes` example of `iof-protocol`: 115 bytes with none and 817 with 100 on.

**IoF sends no delta sets** (IOF-299). A set is sent only when its content changes (IOF-19), and at 7 bytes a flag a hundred flags fit one block-wise transfer of under 1 KiB. A delta would make the device and IoF agree on which set it is a change to, add a second message to sign and check, and need a fallback to the whole set whenever they disagree, to save bytes that identifiers have mostly removed. Revisit if fleets report sets too large for their links.

#### Interfaces and contracts

##### Flag set

A COSE_Sign1 message ([RFC 9052](https://www.rfc-editor.org/rfc/rfc9052)) with algorithm ESP256, P-256 with SHA-256 (`-9`, [RFC 9864](https://www.rfc-editor.org/rfc/rfc9864)). The protected header holds the algorithm and a key ID that selects one of the two firmware keys. The external authenticated data is `iof-flag-set`, so no other signature by the same key passes as one. The payload, in CDDL:

```cddl
flag-set = flag-set-1 / flag-set-2
flag-set-1 = {
  0: [major: 1, minor: uint],      ; protocol version
  1: tstr,                         ; device ID
  2: uint,                         ; set number, 64-bit
  3: [* flag-1],                   ; flags targeted on
  4: [* tstr],                     ; names of killed flags
  ? 5: bool,                       ; send a full report
}
flag-set-2 = {
  0: [major: 2, minor: uint],
  1: tstr,
  2: uint,
  3: [* flag-2],
  4: [* flag-id],                  ; identifiers of killed flags
  ? 5: bool,
}
flag-1 = {
  0: tstr,                         ; name
  ? 1: [+ limit],                  ; allowed firmware versions
  ? 2: uint,                       ; revert number to retry
}
flag-2 = { 0: flag-id, ? 1: [+ limit], ? 2: uint }
flag-id = uint .size 4             ; see Flag identifiers
limit = tstr / [min: version / null, max: version / null]   ; exact, or inclusive range
version = [major: uint, minor: uint, patch: uint]
```

A flag that isn't listed is off. Deleting a flag therefore needs nothing extra (IOF-94). A killed flag is listed under key 4 so the device can give `kill` as the reason. A range matches only a firmware version written as exactly three dot-separated numbers; any other form matches only an exact string.

##### Versions

The version is `[major, minor]`. An addition raises the minor number and uses a new map key, which older readers ignore (IOF-109). A breaking change raises the major number. IoF builds each set in the version the device last reported, `[1, 0]` before any report, and reads every released version. If an addition narrows when a flag may be on, IoF leaves that flag out for agents too old to understand it. Connector interface additions are optional fields; a breaking change gets a new path.

| Version | Set | Report |
|---|---|---|
| `[1, 0]` | Names | Names |
| `[2, 0]` | Identifiers | Names, unchanged |

- **An agent at `[2, 0]` reads both.** The set it holds across a firmware update may name its flags, and refusing it would clear the device's store. So may the set IoF sends before the first report.
- **A change of version alone sends nothing.** A set of names that has the content a `[2, 0]` device should have is not built again, unless the device refused it, when identifiers may make it fit (IOF-19).
- **A firmware that goes back to `[1, 0]`** reports it, and IoF builds its set again with names. The older agent can't read a stored set of identifiers, so it starts with its store cleared, as with any set it can't check, and every flag off.
- **The server upgrades first.** A server from before this version can't read a `[2, 0]` report.

### Alternatives considered

**Do nothing: use a device platform's configuration sync and write flags by hand.** No new protocol or connector. It lost because revert, retry and offline version limits would still need building, separately for each platform.

**IoF runs a device server that devices connect to.** One integration fewer. It lost because devices already have a server, and a second connection buys nothing (IOF-67).

**IoF pushes sets to the device server.** Faster for devices that stay connected. It lost because every delivery requirement is "at the next check-in", and push needs a route into each device server.

**One LwM2M resource per flag**, as the follow-up research suggested. Readable with standard tools. It lost because it ties flags to LwM2M and has no single signed unit to apply whole.

**Flags identified by numbers IoF hands out.** The smallest messages. It lost because a mistyped number controls the wrong flag, each firmware build would be tied to one server's database, and a build would need its flags to exist first. A hash of the name has none of these.

**Names, with a shorter limit on their length.** No new version. It lost because it still spends bytes on every flag and sets a fixed maximum on names.

**A 16-bit identifier.** Two bytes fewer a flag. It lost because names would collide among a few hundred flags.

**Delta sets.** See [Flag set size](#flag-set-size).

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

### Privacy

The protocol carries device ID, firmware version, hardware revision, flag names and identifiers, flag states, revert reasons and sequence numbers. It has no field for location or user data. A device ID can be personal data if the consumer links it to a person, and flag names are free text that the device server's operator can read, including names of unreleased features. IoF keeps device records until the device is removed (IOF-95); the server design must delete reported state on removal too, and set any retention period.

### Validation

- **Test vectors** for flag sets and reports, used by both server and agent tests, including every refusal reason and a report with key IDs.
- **Key rotation:** a device holding only the older key and one holding both, against a signer offering both (IOF-135).
- **Schema:** every message either side produces in tests is checked against the CDDL file, the Rust side with the [`cddl`](https://github.com/anweiss/cddl) crate.
- **Identifiers:** shared vectors for a set at `[2, 0]` and for each pairing of version and name or identifier that is refused; both codecs against the published FNV-1a values; a collision refused at the build, at `iof_init` and by IoF.
- **Agent core** on a Linux computer without Zephyr (IOF-127), and on `native_sim` over a test transport without LwM2M (IOF-83): every row of the state table, and a power cut at each write step.
- **Connector tests:** a connector written from the documentation (IOF-46) and one for a non-LwM2M protocol (IOF-82).
- **End to end:** the Leshan connector with a Zephyr device in Queue Mode on LwM2M 1.0 and on 1.1, dropping each message in turn; then 100 simulated devices (IOF-53) and a real board (IOF-50).
- **Compatibility:** from the second release, every earlier agent and connector against the new server (IOF-108, IOF-110).

Neither version ships if any device ends with a partly applied set, applies a set it should refuse, if a message fails the schema, or if server and agent disagree on a test vector.

### Rollout and back-out

1. Message definitions and test vectors.
2. The server's check-in call.
3. The agent core.
4. The LwM2M transport and the Leshan connector.

Each step is testable alone against the vectors. From then on the server upgrades before any agent or connector that uses a newer version.

**Back-out:** before the first release, change the format freely. After it, no released version can be withdrawn, because devices keep running it (IOF-108). A bad flag is handled by killing it. Stopping a connector freezes devices on their current flags and turns nothing off, so kill first.
