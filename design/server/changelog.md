# IoF server design: changelog

Newest first. Each entry names the version it changed.

| Date | Version | Change | By |
|---|---|---|---|
| 2026-12-09 | 1.12 | PostgreSQL beside SQLite, several copies of the server on one database, the `[postgres]` table, `iof-server move`, `iof-server apply-plugin-settings`, copies that refuse other plugin settings than the install's, and PostgreSQL backup and restore. Builds on 1.11. Draft, awaiting approval. | Noah Grant |
| 2026-12-09 | 1.11 | The `publishers` and `require_plugin_signatures` keys, and `source`, `sha256` and `signature` in a `plugins` entry, and the `publishers` table, from the plugin sources design. Draft, awaiting approval. | Noah Grant |
| 2026-12-09 | 1.10 | The plugin host takes a plugin's memory and time from what the plugin declares, so `[[plugins]]` entries need no numbers, and adds the `[plugin_maximum]` table. Approved by Noah Grant's decision of 2026-12-09. Version 1.9 is superseded. | Noah Grant |
| 2026-12-08 | 1.9 | The plugin host: sandboxed WebAssembly plugins, the `[[plugins]]` entries and four tables. Approved by Noah Grant's decisions of 2026-12-08. Version 1.8 is superseded. | Noah Grant |
| 2026-12-08 | 1.8 | Custom fields on devices and flags, and groups defined by them, with the custom fields design. Approved by Noah Grant's decisions of 2026-12-08. Version 1.7 is superseded. | Noah Grant |
| 2026-12-08 | 1.7 | The MCP server at `/mcp`. Approved by Noah Grant's decisions of 2026-12-08. Version 1.6 is superseded. | Noah Grant |
| 2026-12-08 | 1.6 | Decision hooks: a change that can turn a flag on is put to the project's hooks first, the `[decision_hooks]` table and one table. Approved by Noah Grant's decisions of 2026-12-08. Version 1.5 is superseded. | Noah Grant |
| 2026-12-08 | 1.5 | Webhooks: events queued by operator changes and device reports, the `[webhooks]` table and two tables. Approved by Noah Grant's decisions of 2026-12-08. Version 1.4 is superseded. | Noah Grant |
| 2026-12-08 | 1.4 | A setting for all devices or a group can be a percentage, with the percentage rollout design. Approved by Noah Grant's decisions of 2026-12-08. Version 1.3 is superseded. | Noah Grant |
| 2026-12-08 | 1.3 | Projects: every operator and check-in call acts in one, a signer per project, `[projects.<name>.signer]`, and `init` makes an install admin key. Approved by Noah Grant's decisions of 2026-12-08. Version 1.2 is superseded. | Noah Grant |
| 2026-12-05 | 1.2 | Approved by Noah Grant, from the 2026-12-04 interview, with the web UI design. Version 1.1 is superseded. | Noah Grant |
| 2026-12-05 | 1.2 | The `[oidc]` table for sign-in to the web UI; `GET /v1/flags`, `GET /v1/groups`, `GET /v1/people` and `PUT /v1/people/{id}/access`, which the web UI calls in the server's own process. | Noah Grant |
| 2026-12-03 | 1.1 | Approved by Noah Grant. Version 1 is superseded. | Noah Grant |
| 2026-12-03 | 1.1 | A stored set signed with a key the device's reported key IDs leave out is signed again unless it was refused for its content, and is not offered meanwhile; a refusal on signature does not stop a set being offered; key choice follows protocol design 1.2. Draft. | Noah Grant |
| 2026-12-02 | 1.1 | A check-in compares a content hash that includes the full-report request, rebuilds for a request only when the device holds the stored set, signs without holding the database, keeps the higher-numbered set when two check-ins race, and runs a check-in in two transactions. Draft. | Noah Grant |
| 2026-12-02 | 1.1 | The operator sets `request_timeout_seconds`, `rate_limit_requests` and `rate_limit_window_seconds`; the edge every request passes; `iof-server restore` and its refusals. Draft. | Noah Grant |
| 2026-12-02 | 1.1 | The service signer reads its credential from an owner-only file, not the configuration, and takes a required `timeout_ms`. Draft, awaiting approval. | Noah Grant |
| 2026-12-01 | 1 | Approved by Noah Grant. | Noah Grant |
| 2026-12-01 | 1 | Created from the design interview. | Noah Grant |
