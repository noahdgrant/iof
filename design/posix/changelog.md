# IoF POSIX platform layer design: changelog

Newest first. Each entry names the version it changed.

| Date | Version | Change | By |
|---|---|---|---|
| 2026-12-06 | 1.1 | Adds the MQTT transport on Linux, library-neutral: the firmware gives a publish function and passes received messages and PUBACKs. It answers the unit's "at least one transport" with MQTT, and removes the Transports non-goal. Draft, awaiting approval. | Noah Grant |
| 2026-12-04 | 1 | Approved by Noah Grant, from the 2026-12-04 interview. | Noah Grant |
| 2026-12-04 | 1 | Created: one platform layer for Linux and NuttX on the agent core, how it stores flag sets, tells a crash from a power cut and checks signatures. | Noah Grant |
