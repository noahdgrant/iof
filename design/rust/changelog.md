# IoF Rust design: changelog

Newest first. Each entry names the version it changed.

| Date | Version | Change | By |
|---|---|---|---|
| 2026-12-10 | 1.3 | The Embassy example is the Embassy sample, in `samples/embassy/serial`, and the crash test firmware is in `tests/board-crash-embassy`. Version 1.1 still holds otherwise. | Noah Grant |
| 2026-12-08 | 1.2 | `Client::request` calls a route by its path, for `iof mcp`. Approved by Noah Grant's decisions of 2026-12-08. Versions 1 and 1.1 still hold. | Noah Grant |
| 2026-12-05 | 1.1 | Approved by Noah Grant, from the design interview of 2026-12-04. | Noah Grant |
| 2026-12-05 | 1.1 | Created: the bindings to the agent core, `iof-agent-sys` and `iof-agent`, which version 1 left to a later version. | Noah Grant |
| 2026-12-05 | 1 | Approved by Noah Grant, from the 2026-12-04 interview. | Noah Grant |
| 2026-12-05 | 1 | Created: the `iof-client` crate for the operator API, which the `iof` command uses. | Noah Grant |
