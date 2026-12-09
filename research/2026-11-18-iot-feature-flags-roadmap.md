# IoF (Internet of Flags): roadmap

> **Historical record.** This is a dated record of research done while IoF was planned, kept because approved requirements and designs cite it. It is not maintained and may be out of date: the [requirements](../requirements/iof/) and [designs](../design/) say what IoF does now.

Date: 2026-11-18. Revised: 2026-12-01 with the answers in section 2. Status: draft for discussion.

Built on two research files (same folder):
- `2026-11-18-iot-feature-flags.md` (survey and IoT needs; cited below as **R1**, section numbers refer to it)
- `2026-11-18-iot-feature-flags-followups.md` (Zephyr settings, LwM2M, Hono/Ditto; cited as **R2**)

Everything in this file is a proposal or reasoning unless it cites R1/R2 or is listed as decided.

---

## 1. The gap we would fill

- No product found that is designed for IoT feature flags (R1 s1, s4; medium-to-low confidence because absence is hard to prove).
- General flag platforms assume web, mobile or backend runtimes. Their C++ SDKs need C++17 plus libcurl/Boost/OpenSSL and none claim MCU/RTOS support (R1 s3a).
- Device platforms (Golioth, AWS Shadow/Jobs, Azure twins, Mender, hawkBit) give config transport and staged rollout, but not flag semantics (R1 s3b). Golioth Settings is the closest.
- The one explicit IoT flag pattern (IoT shadows + CloudWatch Evidently) is dead; Evidently was discontinued in Oct 2025 (R1 s1).
- I found nothing in Zephyr that confirms or reverts a runtime config change. MCUboot test/confirm covers firmware images only (R2 s2.5; negative finding). The idea itself is not new: Lyft's mobile app, after a launch crash, locks the flags it had read to their defaults ([InfoQ, 2022](https://www.infoq.com/news/2022/10/lyft-safe-mode); secondary source).

## 2. Decisions so far

| Topic | Decision |
|---|---|
| Name | IoF (Internet of Flags) |
| Confirm-or-revert | A flag is on trial, with no time limit, until firmware confirms the new behaviour worked. A crash or watchdog reset turns off unconfirmed flags read since boot. Firmware can report failure. A firmware update restarts trials. A reverted flag stays off until the operator turns it on. |
| Flag count | The platform sets no maximum |
| Priority | Nothing in the MVP gets cut |
| After the MVP, in scope | Percentage rollout, automatic health gates, web UI, FreeRTOS, ESP-IDF, MQTT, hosted service, regulated-industry compliance |
| Ownership | The author's own project. The product should be general. |
| Device platforms | Zephyr first, then FreeRTOS and ESP-IDF |
| Shape | Standalone platform that joins a fleet's existing device server through a connector. Devices never connect to IoF. |
| Language | Rust for the platform (server and CLI); C for the Zephyr agent; a Rust embedded agent later |
| Protocol | The server, connector interface and agent core don't depend on the device protocol. LwM2M comes first. |
| Limits | A device outside a flag's firmware or hardware limits keeps it off, even with a single-device setting |
| Flags | On/off only, used to enable new behaviour |
| MVP | Targeting (all devices, groups, single device), limits by firmware version and hardware revision, offline replay, signed config, confirm-or-revert, kill switch, change log, API and CLI |
| MVP fleet | At least 100 devices (a target, not a cap), sleeping cellular devices on metered data |
| Test hardware | Zephyr `native_sim` in CI plus one real board |
| Distribution | Open source and self-hosted first |

## 3. Product thesis

A **device-first flag and config service**: the control plane thinks in fleets, firmware versions and hardware revisions, and the device side is a small agent that persists, applies, reports and can revert.

Differentiators, in priority order. Each maps to a researched need:

| # | Differentiator | Why it matters | Source |
|---|---|---|---|
| 1 | Per-device desired state that survives offline periods and replays on reconnect | LwM2M leaves the offline queue to the server; Hono and Ditto do not guarantee delivery to offline devices | R2 s3.5, s5.4 |
| 2 | Device agent with persisted last-known-good values, confirm-or-revert | Bricked or unreachable devices cannot be fixed by hand | R1 s5.3, s5.11; R2 s2.5 |
| 3 | Signed, versioned manifests with anti-rollback | Flag change is a behaviour change; config is an attack surface | R1 s5.6 |
| 4 | Flag-to-firmware compatibility matrix and hardware targeting | Mixed firmware in the field for years | R1 s5.8, s5.9, s5.13 |
| 5 | Rollout gates driven by device-reported applied state and health | Needed for abort and auto-revert | R1 s5.10, s5.16; R2 s5.3 |
| 6 | Audit log and deterministic resolved state | Useful to any operator; a base for regulated use later | R1 s5.7 (primary standards were paywalled; unverified) |

Not planned: A/B experimentation and analytics, a general remote-config UI for app teams, firmware OTA (integrate with an existing OTA tool), a new transport protocol, and adapters for third-party device platforms.

## 4. Architecture

```
 Flag platform (self-hosted)      Fleet's device server    Device agent (C)
+----------------------+       +-----------------------+       +-----------------------+
| flag definitions     |       | existing server and   |       | persist               |
| per-device targeting |  -->  | device session        |  -->  | verify signature      |
| desired state        |       |                       |       | apply (commit hook)   |
| audit + kill switch  |  <--  | + connector: relays   |  <--  | report applied state  |
| (rollout later)      |       |   writes and reports  |       | confirm / revert      |
+----------------------+       +-----------------------+       +-----------------------+
                                                               | platform layer:       |
                                                               | Zephyr, then FreeRTOS,|
                                                               | then ESP-IDF          |
                                                               +-----------------------+
```

Key design choices, with the reasoning. A design doc should confirm each one.

1. **Server-side evaluation, device receives a resolved manifest.** The device does not evaluate targeting rules, to save flash and RAM (R1 s5.4). Trade-off: a changed context (e.g. region) needs a round trip to the server.
2. **One versioned, signed blob per device**, opaque to whatever carries it. Over LwM2M it goes to a private object (range 32769-42768; no registered object is a flag or config store, R2 s3.2, s3.3). On Zephyr it is stored through `settings` with the previous good copy kept. `settings` has no versioning, signing or multi-key transaction, so we add them (R2 s2.4).
3. **Latest-value-wins replay.** The platform owns desired state per device and sends it again when the connector reports that the device has checked in (R2 s3.5, s5.4).
4. **The fleet's device server carries the flags.** A connector relays the flag set and the device's reports; its shape is open. Nothing in the server, the connector interface or the agent core depends on the device protocol. The MVP includes a connector for an open-source LwM2M server.
5. **The first agent transport uses the LwM2M client already on the device.** On Zephyr that is the built-in client (Apache-2.0). It defaults to LwM2M 1.0.2, 1.1.1 is a Kconfig option, and it has no OSCORE object yet (R2 s3.7).
6. **A thin platform layer from the first commit** (storage, transport, reboot and watchdog, crypto), so the FreeRTOS and ESP-IDF ports do not fork the agent.
7. **CBOR encoding**, defined by one CDDL schema. Message size is not yet measured.
8. **Server stack is deliberately boring**: Postgres and one API service. Runs on one machine for self-hosting.

## 5. Phases

The MVP is Phase 1 plus the Phase 2 items marked **(MVP)**. The requirements doc settles the detail.

### Phase 0: Decide and de-risk

- Requirements doc for the MVP (MoSCoW).
- Spike A: Zephyr `settings` store with versioned blob, power-loss test on one real board, measure flash and RAM (R2 found no published figures).
- Spike B: confirm-or-revert prototype using watchdog, reset cause and retention RAM (R2 s2.5: parts exist, no ready pattern).
- Spike C: manifest size and signing cost (COSE_Sign1 with ECDSA P-256) on a Cortex-M class MCU.
- Spike D: add a private object to a Zephyr client and write to it through an existing open-source LwM2M server, reading back the applied version, with queue mode.
- Alongside, not a gate: talk to 5 to 10 firmware teams, since the product should be general.

Exit criteria: written requirements, a go/no-go, spike numbers.

### Phase 1: Walking skeleton

Goal: one flag flows from an API call to a real device and back.

- Control plane: devices, on/off flag definitions, per-device resolved manifest, REST API.
- Connector interface, and a connector for an open-source LwM2M server.
- Zephyr agent v0 with an LwM2M transport: signature check, persist, apply in commit handler, report applied version.
- Runs on `native_sim` in CI plus one real board.
- CLI instead of a UI.
- Offline replay: a device reconnects and gets the latest desired state.

Exit criteria: toggle a flag, device applies it, server shows applied version; power-cycle and offline tests pass.

### Phase 2: Safe rollout

Goal: make a flag change safe to push to devices you cannot reach.

- **(MVP)** Confirm-or-revert in the agent, by the rule in section 2.
- **(MVP)** Kill switch.
- **(MVP)** Signed manifests with monotonic version counter (anti-rollback).
- **(MVP)** Change log: who changed what, and when.
- **(MVP)** Named groups.
- **(MVP)** Limits by firmware version and hardware revision. When groups conflict, off wins.
- Percentage rollout.
- Staged rollout with gates on device-reported applied state and a basic health signal, and abort.
- Web UI for flag list, rollout status, per-device state.

Exit criteria: a deliberately bad flag is caught by the gate or reverted by the device in a hardware test; the audit log is complete.

### Phase 3: FreeRTOS, then ESP-IDF

- Research first: neither research file covers storage, boot confirmation or watchdog behaviour on these platforms.
- Choose an LwM2M client. Anjay's licence is non-commercial since v3.10.0 (its README offers a free commercial licence by registration). Wakaama's only release has known CVEs (R2 s3.7).
- FreeRTOS agent, then ESP-IDF agent, passing the same conformance tests as Zephyr.

Exit criteria: the Phase 1 and 2 hardware tests pass on one board per platform.

### Phase 4: Fleet realities

- Flag-to-firmware compatibility matrix: a flag cannot be targeted at firmware that does not understand it.
- Clock-less devices: expiry expressed relative to manifest version, not wall time (R1 s5.15).
- Build-time check that every flag in code has a definition (R1 s5.12, s5.17).
- Stale-flag report per firmware version.

### Phase 5: Open it up to others

- External security review: key management and rotation, device identity, replay and downgrade tests.
- Documentation, reference firmware, one-command self-hosted install.
- Fleet-scale load tests and per-message cost on metered links (R1 s5.14).
- Decide licence and packaging.

### Later: in scope, unscheduled

MQTT transport, a Rust embedded agent, a Rust LwM2M server, a Linux agent, an OpenFeature provider, on-device rule evaluation, hosted multi-tenant service, regulated-domain support.

## 6. Top risks

| Risk | Impact | Mitigation |
|---|---|---|
| No demand beyond the first user | A tool, not a product | Interviews during Phase 0 |
| Every device server needs its own connector | Slow adoption | Keep the connector interface small; ship a second reference connector before opening up |
| The first connector shapes the product around one server | Not general | Keep server-specific code in the connector |
| Confirm-or-revert is hard to make generic across RTOSes | Core differentiator weak | Spike B early; keep the contract simple (trial, confirm, revert) |
| No suitable LwM2M client for FreeRTOS or ESP-IDF | Ports blocked | Evaluate clients and licences before Phase 3 |
| Flash wear and power-loss corruption from config writes | Field failures | Write only on change (R2 s2.2); power-loss tests in CI |
| Signing and key management done badly | Security incident | Standard signature scheme; external review in Phase 5 |

## 7. Next step

The MVP requirements are drafted in [`requirements/iof/v1.md`](../requirements/iof/v1.md), which now holds the decisions in detail (including Apache-2.0 and the lost-contact limit). Next: a design doc.
