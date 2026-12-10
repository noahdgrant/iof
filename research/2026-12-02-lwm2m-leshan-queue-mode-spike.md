# Spike: a private LwM2M object through Leshan in Queue Mode

> **Historical record.** This is a dated record of research done while IoF was planned, kept because approved requirements and designs cite it. It is not maintained and may be out of date: the [requirements](../requirements/iof/) and [designs](../design/) say what IoF does now.

Date: 2026-12-02. Answers IOF-84 and IOF-123 for the [protocol design 1.1](../design/protocol/v1.1.md), section "LwM2M transport and reference connector". Code: [`research/spikes/lwm2m-queue-mode`](spikes/lwm2m-queue-mode/run.sh).

## Question

Can Leshan write a flag set to a private object on a Zephyr client in Queue Mode, and get its report back, on LwM2M 1.0 (by Notify) and on 1.1 (by Send)?

## Answer

Yes, on both versions, with three things the transport and connector must get right (findings 1 to 3). Nothing found changes the design's choices.

## What ran

- **Client**: Zephyr 4.3 on `native_sim`, using host sockets (`NET_NATIVE_OFFLOADED_SOCKETS`), NoSec. Object 32769, instance 0: resource 0 Flag Set (opaque, write), resource 1 Report (opaque, read). Queue Mode, listening for 3 s after each message, a registration update every 10 s, CoAP block size 256. The report is the text `got <bytes> sum <byte sum>`, so the server can tell that every byte arrived.
- **Server**: Leshan 2.0.0-M18 with the object model added. It acts as the connector would: it holds the flag set until the client's first update, so the set reaches a client that has already slept, then writes it at every check-in until the report arrives. On 1.0 it observes resource 1 after registration.
- **Matrix**: LwM2M 1.0 and 1.1, with the report sent at once (inside the listening window) and 6 s after the write (after the client stopped listening). The flag set is 2000 bytes, so it arrives in eight blocks.

All four pass: the server gets the right report, and the client gets the delivery acknowledgement the design hands to `iof_core_report_delivered()` (the Send reply on 1.1, `LWM2M_OBSERVE_EVENT_NOTIFY_ACK` on 1.0). Run one case with `research/spikes/lwm2m-queue-mode/run.sh 1.0 6`.

| Version | Report | Writes | Report by | Result |
|---|---|---|---|---|
| 1.0 | at once | 1 | Notify | pass |
| 1.0 | after 6 s | 2 | Notify | pass |
| 1.1 | at once | 1 | Send, SenML CBOR | pass |
| 1.1 | after 6 s | 2 | Send, SenML CBOR | pass |

## Findings

1. **The connector must write with the opaque content format.** Leshan's default for a single opaque resource is TLV. Zephyr's 1.0 option turns TLV on, but its 1.1 option does not, so a 1.1 client answers 4.15 Unsupported Content-Format to every write. Writing with content format 42 (`application/octet-stream`) works on both versions and adds no encoding.
2. **Send on 1.1 needs SenML CBOR, not only CBOR.** `LWM2M_VERSION_1_1` implies `ZCBOR` and `LWM2M_RW_CBOR_SUPPORT`, but `lwm2m_send_cb()` returns `-ENOTSUP` unless `LWM2M_RW_SENML_CBOR_SUPPORT` (which needs `ZCBOR_CANONICAL`) or SenML JSON is on. The transport's Kconfig should select or require one of them on 1.1.
3. **A private object uses Zephyr's internal header.** The object is defined with `lwm2m_object.h` from `subsys/net/lib/lwm2m`, which is not on Zephyr's public include path. The build adds that directory. Those macros and structs carry no API promise, so a Zephyr upgrade can break the transport; it should build against each Zephyr version the package supports.
4. **A report sent after the listening window costs a second flag set download.** When the client has stopped listening, Zephyr sends a registration update before the Send or Notify. That update is a check-in, and it reaches the connector before the report, so IoF still offers the set and the connector writes all 2000 bytes again. The device holds that number already, so it changes nothing (as the design says), and IoF has the report before the next check-in, so it happens once per report. Sending the report inside the listening window avoids it. This bears on the firmware's report timing (IOF-101) and is worth a line in the transport's documentation.
5. **Block-wise writes need no experimental option.** Zephyr answered with its own block size (256), and Leshan sent the rest in blocks of that size. The write callback got each block with its offset, the total size and the last-block flag, as the design expects. `LWM2M_COAP_BLOCK_TRANSFER`, marked experimental, covers outgoing messages only; the report here fit in one message, so that path was not exercised.
6. **The observation on 1.0 survives updates.** Leshan observed once after registration, and notifications still arrived after later updates. The first observe response carries an empty report, which the connector must read as "nothing yet".
7. **Queue Mode looks different on each version, and Leshan hides it.** A 1.0 client registers binding `UQ`; a 1.1 client registers binding `U` with the queue-mode parameter. `Registration.usesQueueMode()` is true for both.
8. **A write is answered after the transport's callback returns.** In the delayed runs the second write's answer came after the report. The design's "a write answers success once the bytes arrive" holds; the callback should only copy bytes.

## Not covered

DTLS, a real network or NAT, dropped messages, a report too large for one message (outgoing block-wise), re-registration after the lifetime runs out, and a request to a client that is asleep. The end-to-end tests in the design's Validation section cover these.
