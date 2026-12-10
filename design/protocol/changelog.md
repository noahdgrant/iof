# IoF protocol design: changelog

Newest first. Each entry names the version it changed.

| Date | Version | Change | By |
|---|---|---|---|
| 2026-12-10 | 2.1 | A report carries the values of the fields a device reports, as a map under key 8, and the version stays `[2, 0]`, which no release has yet. Draft, awaiting approval. | Noah Grant |
| 2026-12-09 | 2 | A flag set carries each flag as the 32-bit FNV-1a hash of its name, as protocol version `[2, 0]`; an agent at `[2, 0]` reads sets of both versions and its report is unchanged; the build, `iof_init` and IoF refuse two names with one identifier; no delta set is added. Draft, awaiting approval. | Noah Grant |
| 2026-12-03 | 1.2 | Approved by Noah Grant. Version 1.1 is superseded. | Noah Grant |
| 2026-12-03 | 1.2 | A connector gives Size1 on the first block of a block-wise write of a flag set. Draft, awaiting approval. | Noah Grant |
| 2026-12-03 | 1.2 | A refusal names set 0 unless the refused set's signature was valid; IoF records a refusal on signature against the device's current set unless the report holds it, keeps offering it, clears the refusal once the set is held, and signs the set again when the device's keys leave out the one it is signed with, or offers none when the signer holds none of them. The held set number is present only when a set is held. A full report asked for stays due across restarts, and a change to a flag no longer declared is reported before it is cleared. `iof_core_report_take` takes a capacity and gives the length and sequence number, with its return codes. Draft, awaiting approval. | Noah Grant |
| 2026-12-01 | 1.1 | Approved by Noah Grant. Version 1 is superseded. | Noah Grant |
| 2026-12-01 | 1.1 | Devices report the key IDs they hold, and IoF signs with a key they hold. Draft, before the first release. | Noah Grant |
| 2026-12-01 | 1 | Approved by Noah Grant. | Noah Grant |
| 2026-12-01 | 1 | Created from the design interview. | Noah Grant |
