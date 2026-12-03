# IoF agent design: changelog

Newest first. Each entry names the version it changed.

| Date | Version | Change | By |
|---|---|---|---|
| 2026-12-03 | 1.3 | Approved by Noah Grant, with 1.1 and 1.2. Versions 1, 1.1 and 1.2 are superseded. | Noah Grant |
| 2026-12-03 | 1.3 | Startup asks `reset_was_crash` at step 1 and clears the read marks there when there was no crash, and again once a crash is handled at step 3, so a start that does not finish passes on no read from a boot that did not crash. Draft, awaiting approval. | Noah Grant |
| 2026-12-02 | 1.2 | `store_read` returns `IOF_ERR_NOT_FOUND` for a missing record and only then, so a failed read is damage and not the end of the records. A start whose every read fails clears nothing. Draft, awaiting approval. | Noah Grant |
| 2026-12-02 | 1.1 | The Linux test port may depend on OpenSSL 3 libcrypto, to check the shared signed vectors with real P-256 signatures. Draft, awaiting approval. | Noah Grant |
| 2026-12-01 | 1 | Approved by Noah Grant. | Noah Grant |
| 2026-12-01 | 1 | Created from the design interview. | Noah Grant |
