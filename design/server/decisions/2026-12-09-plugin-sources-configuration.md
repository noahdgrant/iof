# Server: the configuration the plugin sources design adds

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-09 |
| Author | Noah Grant |
| Design | [server design](../../server.md) |
| Requirements | IOF-302, IOF-304, IOF-309, IOF-310 |

## Decision

The `publishers` and `require_plugin_signatures` keys, and `source`, `sha256` and `signature` in a `plugins` entry, and the `publishers` table, from the plugin sources design.

## Context

It was written as version 1.11 of the server design, a draft awaiting approval when the designs became living documents, so the [server design](../../server.md) does not hold it yet. `git show e9ac8f4:design/server/v1.11.md` prints its full text.

## Proposed text

Accepting this decision writes the sections below into the design, in place of the sections of the same name, and adds those the design does not have.

### Design

#### Configuration

| Key | Meaning |
|---|---|
| `listen` | Address and port |
| `tls_cert`, `tls_key` | Serve HTTPS with the operator's PEM certificate chain and private key |
| `insecure_http` | `true` serves plain HTTP. Without `tls_cert` and `tls_key`, it must be set; with them, it must not |
| `database` | Path of the SQLite file |
| `signer` | `file` with path and key ID, or `service` with URL, `credential_file` (readable only by its owner) and `timeout_ms` (above 0, no default) |
| `projects` | Optional. `[projects.<name>.signer]`, the signer of each project but `default`, shaped as `signer`. A project with none builds no sets |
| `webhooks` | Optional. `timeout_seconds`, `attempts`, `first_retry_seconds` and `keep_seconds` (each above 0, no default) and `allow_http` (default `false`). Without it, webhooks are off. See "Turning it on" in the [webhooks design](../../webhooks.md) |
| `decision_hooks` | Optional. `allow_http` (default `false`): whether a decision hook may be `http`. See the [decision hooks design](../../decision-hooks.md) |
| `plugins` | Optional. `[[plugins]]` entries, each with `file` or `source` (an `https` URL), and optionally `name`, `sha256` (with `source`), `signature` (the `.minisig` file of `file`), `memory_bytes` and `call_timeout_ms` (above 0, in place of what the plugin declares) and `enabled`. See "Installing" in the [plugins design](../../plugins.md) and "The configuration file" in the [plugin sources design](../../plugin-sources.md) |
| `publishers` | Optional. `[[publishers]]` entries, each with `name`, `key` and `fingerprint`. See "Publishers and signatures" in the [plugin sources design](../../plugin-sources.md) |
| `require_plugin_signatures` | Default `false`. `true` refuses a plugin installed from a file without a publisher's signature |
| `plugin_maximum` | Optional. The most `memory_bytes` and `call_timeout_ms` (each optional, above 0) any plugin may be held to. IoF sets none. See "Limits and failure" in the [plugins design](../../plugins.md) |
| `restore_on_lift` | Default `false` |
| `change_log_retention_days` | Optional. Without it, the log is kept forever |
| `max_body_bytes` | Request size limit. No default; the server won't start without it |
| `request_timeout_seconds` | How long a request may take: reading its headers, the TLS handshake, and the answer. No default, 0 refused; the server won't start without it |
| `rate_limit_requests`, `rate_limit_window_seconds` | Each peer may make this many requests in each window. No default, 0 refused; the server won't start without them |
| `oidc` | Optional. Sign-in to the web UI: `issuer` (https), `client_id`, `client_secret_file` (readable only by its owner), `redirect_url` (https, or http on a server with `insecure_http`), `session_seconds` (above 0, no default), `groups_claim`, and `[[oidc.map]]` entries. Without it, sign-in is off and only keys work. Each entry may name a `project`, `default` when left out. See "Sign-in" in the [web UI design](../../ui.md) |

#### State and data

SQLite tables, created by forward-only migrations:

| Table | Holds |
|---|---|
| `flags`, `flag_limits` | Names, descriptions, version and hardware limits |
| `settings` | Flag, scope (all, group, device), scope ID, value |
| `kills` | Killed flags, who and when |
| `groups`, `group_devices` | Group names and listed members |
| `field_definitions`, `device_fields`, `flag_fields`, `group_matches` | Custom fields, their values, and the groups they define |
| `group_members` (a view) | Who is in each group, listed or matched |
| `devices` | ID, first and last check-in, firmware and hardware versions, protocol version, key IDs, report sequence, held set number, declared flags |
| `device_flags` | Latest reported state per device and flag, waiting for restart, reason, revert number |
| `retries` | Revert numbers being retried |
| `device_sets` | Last set built per device: number, content hash (of the payload numbered 0, full-report request included), bytes, key ID, refusal reason |
| `projects` | Names and when made |
| `webhooks`, `webhook_deliveries` | Endpoints with their secrets, and the queue and log of what each is sent |
| `decision_hooks` | Each project's hooks with their secrets, timeouts and rules |
| `plugins`, `plugin_storage`, `plugin_events`, `plugin_timers` | Each installed plugin with its grant, and what it keeps and has waiting |
| `plugin_maximum` | The install's maximum memory and call time for a plugin, and whether a file install needs a signature, in one row |
| `publishers` | The trusted publishers' keys, and those removed |
| `api_keys` | Name, kind, fingerprint, created by and when, revoked when, project, whether an install admin key |
| `change_log`, `install_log` | Time, key name, action, detail; a project's changes, and the install's |
| `meta` | The last set number issued, for every project |

Each table a project owns has a `project` column that begins its keys.

Only each device's latest reported state is kept, with no report history. Removing a device deletes its rows. Change log entries that name it stay. `iof-server backup <path>` writes a consistent copy with SQLite's `VACUUM INTO`, while the server runs or not, and refuses a file that already holds data. `iof-server restore <path>` puts a backup in place, with the server stopped. It brings back an older state, kills included. It refuses:

- while another copy holds the lock;
- while a `-journal` or `-wal` file is left beside the database, which SQLite would roll into the restored file. Running `iof-server migrate` once rolls it back;
- a file that is not a whole IoF database: not SQLite, failing `PRAGMA quick_check`, or without IoF's migration record.

The backup is copied beside the database, checked, and renamed over it, so the database is either the old file or the whole backup.

A check-in applies its report and decides its set in one transaction, and stores a newly signed set in a second, which writes only if the device's stored set has a lower number. A crash or a signer failure between the two leaves the report recorded, a set number skipped and the old set stored. Each operator change runs in one transaction. IoF takes a lock on a file next to the database, so a second copy on the same data is refused.
