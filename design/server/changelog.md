# IoF server design: changelog

Newest first. Each entry names the version it changed.

| Date | Version | Change | By |
|---|---|---|---|
| 2026-12-02 | 1.1 | The operator sets `request_timeout_seconds`, `rate_limit_requests` and `rate_limit_window_seconds`; the edge every request passes; `iof-server restore` and its refusals. Draft. | Noah Grant |
| 2026-12-02 | 1.1 | The service signer reads its credential from an owner-only file, not the configuration, and takes a required `timeout_ms`. Draft, awaiting approval. | Noah Grant |
| 2026-12-01 | 1 | Approved by Noah Grant. | Noah Grant |
| 2026-12-01 | 1 | Created from the design interview. | Noah Grant |
