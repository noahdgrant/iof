# IoF server design: changelog

Newest first. Each entry names the version it changed.

| Date | Version | Change | By |
|---|---|---|---|
| 2026-12-03 | 1.1 | Approved by Noah Grant. Version 1 is superseded. | Noah Grant |
| 2026-12-03 | 1.1 | A stored set signed with a key the device's reported key IDs leave out is signed again unless it was refused for its content, and is not offered meanwhile; a refusal on signature does not stop a set being offered; key choice follows protocol design 1.2. Draft. | Noah Grant |
| 2026-12-02 | 1.1 | A check-in compares a content hash that includes the full-report request, rebuilds for a request only when the device holds the stored set, signs without holding the database, keeps the higher-numbered set when two check-ins race, and runs a check-in in two transactions. Draft. | Noah Grant |
| 2026-12-02 | 1.1 | The operator sets `request_timeout_seconds`, `rate_limit_requests` and `rate_limit_window_seconds`; the edge every request passes; `iof-server restore` and its refusals. Draft. | Noah Grant |
| 2026-12-02 | 1.1 | The service signer reads its credential from an owner-only file, not the configuration, and takes a required `timeout_ms`. Draft, awaiting approval. | Noah Grant |
| 2026-12-01 | 1 | Approved by Noah Grant. | Noah Grant |
| 2026-12-01 | 1 | Created from the design interview. | Noah Grant |
