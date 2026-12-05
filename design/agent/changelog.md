# IoF agent design: changelog

Newest first. Each entry names the version it changed.

| Date | Version | Change | By |
|---|---|---|---|
| 2026-12-04 | 1.5 | The hardware tests run on the STM32L476 Discovery kit (`stm32l476g_disco`), which runs Ethernet over its USB to a Raspberry Pi 4, the test controller, so nothing has to be bought. This answers the open question "Which real board runs the hardware tests?", which is removed. The decision is Noah Grant's. Draft, awaiting approval. | Noah Grant |
| 2026-12-03 | 1.4 | Approved by Noah Grant. Read marks are kept in each flag's own record, so the mode adds no limit on flags, and a start writes its boot record twice, as starting then as done, so a crash during startup on a chip that clears memory publishes every flag off. Version 1.3 is superseded. | Noah Grant |
| 2026-12-03 | 1.4 | With `IOF_READ_MARKS_IN_FLASH`, each start saves a boot number, the first read of each trial flag in a boot writes a mark of that boot to flash, a first read in an interrupt or whose mark can't be written returns off, and a fatal error waits, interrupts locked, for the watchdog to reset the device, in place of writing a fatal mark to flash. The platform gains `in_interrupt`. These four decisions are Noah Grant's. Draft. | Noah Grant |
| 2026-12-03 | 1.3 | Approved by Noah Grant, with 1.1 and 1.2. Versions 1, 1.1 and 1.2 are superseded. | Noah Grant |
| 2026-12-03 | 1.3 | Startup asks `reset_was_crash` at step 1 and clears the read marks there when there was no crash, and again once a crash is handled at step 3, so a start that does not finish passes on no read from a boot that did not crash. Draft, awaiting approval. | Noah Grant |
| 2026-12-02 | 1.2 | `store_read` returns `IOF_ERR_NOT_FOUND` for a missing record and only then, so a failed read is damage and not the end of the records. A start whose every read fails clears nothing. Draft, awaiting approval. | Noah Grant |
| 2026-12-02 | 1.1 | The Linux test port may depend on OpenSSL 3 libcrypto, to check the shared signed vectors with real P-256 signatures. Draft, awaiting approval. | Noah Grant |
| 2026-12-01 | 1 | Approved by Noah Grant. | Noah Grant |
| 2026-12-01 | 1 | Created from the design interview. | Noah Grant |
