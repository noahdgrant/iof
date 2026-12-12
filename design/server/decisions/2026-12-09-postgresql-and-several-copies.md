# Server: PostgreSQL, and several copies of the server

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-09 |
| Author | Noah Grant |
| Design | [server design](../../server.md) |
| Requirements | IOF-218, IOF-242, IOF-243, IOF-244, IOF-245, IOF-246, IOF-247, IOF-248, IOF-251 |

## Decision

PostgreSQL beside SQLite, several copies of the server on one database, the `[postgres]` table, `iof-server move`, `iof-server apply-plugin-settings`, copies that refuse other plugin settings than the install's, and PostgreSQL backup and restore.

## Context

It was written as version 1.12 of the server design, a draft awaiting approval when the designs became living documents, so the [server design](../../server.md) does not hold it yet. `git show e9ac8f4:design/server/v1.12.md` prints its full text. It builds on [Server: the configuration the plugin sources design adds](2026-12-09-plugin-sources-configuration.md), which is proposed too.

## Proposed text

Accepting this decision writes the sections below into the design, in place of the sections of the same name, and adds those the design does not have.

### Summary

One Rust program holds flags, groups, settings and each device's reported state. At each check-in it works out the device's flags, signs a new set only when the result changed, and returns it. It uses SQLite by default, so a self-hosted install is one program and one data file. With PostgreSQL, several copies of it serve one install behind a load balancer, any copy answers any request and signs, and the install goes on when one stops.

### Requirements

#### Goals

- IOF-1, IOF-4, IOF-5 to IOF-11, IOF-94: flags, groups and settings at three levels, with a fixed order of precedence.
- IOF-34, IOF-35, IOF-70 to IOF-72: kill, lift and the restore option.
- IOF-74 to IOF-81, IOF-98, IOF-99: version and hardware limits.
- IOF-30, IOF-116, IOF-117: a flag IoF knows was reverted stays out of that device's set until retried.
- IOF-12, IOF-13, IOF-14, IOF-95, IOF-96: devices appear at first check-in and can be removed.
- IOF-15, IOF-19, IOF-113, IOF-114, IOF-126: new sets only when the content changed, and a full report on request.
- IOF-20 to IOF-22, IOF-88, IOF-111, IOF-112: operators see each device's state, what is pending, and why a flag is off or refused.
- IOF-36 to IOF-39, IOF-134, IOF-135: sets are signed, by a key file or a signing service.
- IOF-40 to IOF-42, IOF-73, IOF-120: operator and connector keys, a change log.
- IOF-43, IOF-44: everything is available through an API and a command-line tool that uses only that API.
- IOF-53, IOF-54, IOF-56: at least 100 devices, no fixed maximum, self-hosted.
- IOF-242 to IOF-247: PostgreSQL, several copies, and moving, backing up and restoring a PostgreSQL install.
- IOF-55, IOF-121: Apache-2.0, in Rust.
- IOF-186 to IOF-194: projects, as the [projects design](../../projects.md) has them.
- IOF-57, IOF-180 to IOF-185: percentage rollout, as the [percentage rollout design](../../percentage.md) has it.
- IOF-216 to IOF-220: webhooks, as the [webhooks design](../../webhooks.md) has them.
- IOF-221 to IOF-224: decision hooks, as the [decision hooks design](../../decision-hooks.md) has them.
- IOF-227 to IOF-229: an MCP server, as the [MCP server design](../../mcp.md) has it.
- IOF-225, IOF-226, IOF-237, IOF-238, IOF-240: custom fields, as the [custom fields design](../../fields.md) has them.

#### Non-goals

- **A web interface** (IOF-59), which the [web UI design](../../ui.md) has.
- **Health gates** (IOF-58) and **a hosted service** (IOF-63): planned after the MVP.
- **More database work from more copies:** the copies add availability and signing, and take the database in turn. How much one install serves is measured separately (IOF-248 to IOF-251).
- **Roles**: the [roles design](../../roles.md).
- **Message formats and connector rules:** the protocol design.
- **Anything on the device:** the agent design.

### Architecture

```mermaid
flowchart LR
    O[Operator or CLI] -->|operator API| S[IoF server]
    C[Connector] -->|check-in| S
    S --> D[(SQLite or PostgreSQL)]
    S -->|sign| G[Signer: key file or signing service]
```

| Part | Responsible for |
|---|---|
| IoF server (`iof-server`) | Both APIs, resolution, set building, report handling |
| Command-line tool (`iof`) | Calling the operator API, nothing else |
| Signer | Listing key IDs and signing bytes |
| SQLite file or PostgreSQL database | All state |

### Design

#### Configuration

| Key | Meaning |
|---|---|
| `listen` | Address and port |
| `tls_cert`, `tls_key` | Serve HTTPS with the operator's PEM certificate chain and private key |
| `insecure_http` | `true` serves plain HTTP. Without `tls_cert` and `tls_key`, it must be set; with them, it must not |
| `database` | Path of the SQLite file. This or `postgres` |
| `postgres` | `url_file`, a file readable only by its owner that holds a `postgres://` connection URL. This or `database` |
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
| `field_definitions`, `device_fields`, `flag_fields`, `group_conditions` | Custom fields, their values, and the groups they define |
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
| `plugin_settings_held` | PostgreSQL only. A row once the install holds the values of `require_plugin_signatures` and `plugin_maximum` that every copy has to share |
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

With PostgreSQL, the tables are the same, each number a `bigint`, and the [PostgreSQL migrations](../../../server/iof-server/migrations-postgres) make them. The server reads both with the same queries. Version conditions compare through the collation `iof_semver`, which the server adds to each SQLite connection, and through the function `iof_semver_key` on PostgreSQL; a test holds the two to one order.

A check-in applies its report and decides its set in one transaction, and stores a newly signed set in a second, which writes only if the device's stored set has a lower number. A crash or a signer failure between the two leaves the report recorded, a set number skipped and the old set stored. Each operator change runs in one transaction. IoF takes a lock on a file next to a SQLite database, so a second copy on the same data is refused.

#### PostgreSQL

The configuration chooses one of `database`, a SQLite file, and `[postgres]`, whose `url_file` names a file only its owner can read that holds the connection URL, which may carry a password (IOF-242).

`iof-server move <config> <sqlite file>` copies an install into an empty PostgreSQL database in one transaction (IOF-246). Every table and the IDs already given move. Signing keys are not in the database, so the signers stay as configured. It refuses a database that holds an install, and one that copies are serving, and it only reads the SQLite file.

On PostgreSQL, `backup` writes the same kind of SQLite file as on SQLite, from one snapshot, while the copies serve, and `restore` replaces what the database holds with a backup in one transaction, with every copy stopped (IOF-247). One format serves both, so a backup restores to either, with no PostgreSQL client tools.

#### Several copies

Any number of copies serve one PostgreSQL database behind any load balancer (IOF-243). The load balancer need not keep a client on one copy: keys, sessions, sign-ins under way, flag sets and plugins are all in the database, and MCP has no sessions. Each copy counts its own rate limit, so a peer spread over the copies may make that many requests of each.

**Turns.** One copy serves from one connection that every request takes in turn. Across copies, that connection holds a PostgreSQL advisory lock while a request has it, so the same rule holds for all of them, and nothing that relied on it for one copy changes. No connection is held while a signer, a decision hook or a plugin's code runs, so signing and plugins run on every copy at once. The database ends a connection idle for longer than `request_timeout_seconds`, so a copy that stops answering while it holds the turn gives it up.

**The timed work** has one owner at a time (IOF-244): the copy that holds the owner's advisory lock sends webhook deliveries and runs plugins' events and timers, which are how a schedule takes its steps. PostgreSQL frees the lock when the owner's connection ends, and another copy, which keeps asking for it, takes it. A copy that loses its connection stops the work at once, and takes its place again. A change and its log entry are written in one transaction by whichever copy makes the change. A plugin's calls that may write take that plugin's turn, a lock of its own, so an action on one copy and a timer on another do not overlap.

Work under way when the owner stops is done again by the next: an event or a timer is removed after it has run, and a delivery is recorded after it is sent. A receiver may therefore see an event twice, with the same ID (IOF-218).

**Signing** is done by whichever copy answers the check-in (IOF-245), with a key file on every copy or the signing service every copy calls. The install records each project's choice: its kind, and for a key file each key ID with its public key. The first copy to start sets the record, and a copy that joins serving copies with another kind, another key under a known ID, or no signer for a recorded project, refuses to start. A new key ID is added, so a key is rotated one copy at a time. IoF sets no default: `[signer]` is required.

**Starting.** Copies join one at a time, and the next one joins only when the one before has applied four things from its configuration, so copies started together make each change once:

| Applied | When copies differ |
|---|---|
| `[[publishers]]` | Each publisher is added and none is taken away, so one in any copy's file is trusted install-wide |
| `require_plugin_signatures` | The install keeps the values of the first copy to start. A copy with another value refuses to start, naming the setting and both values, and applies nothing |
| `[plugin_maximum]` | As for `require_plugin_signatures` |
| `[[plugins]]` | Each entry is installed or changed as the file says, so the last copy to start wins |

`iof-server apply-plugin-settings <config>` writes the file's `require_plugin_signatures` and `[plugin_maximum]` into the install and records each change in the install's change log, and `--dry-run` only prints them. Serving copies follow at once, since they read both from the database. `move` and `restore` bring the values their source holds, which a copy then has to share. This is for PostgreSQL: on SQLite the one copy writes the file's values as it starts, as before.

The other settings that a request reads, `restore_on_lift`, `[webhooks]` and `[[oidc.map]]`, apply to the copy that answers and are not compared.

**Connecting.** A failure known to pass (the database out of reach, starting, stopping or full) is tried again, each wait twice the one before: a limited number of times as a copy starts, and without limit when a serving copy takes its place again. Any other failure is not retried, and a serving copy that meets one stops.

**Upgrading** stops every copy first: a copy that has migrations to apply refuses while others serve, and an older one refuses a newer schema.

### Alternatives considered

**Do nothing: send flags with a device platform's configuration sync.** No server to build. It lost because that is the do-nothing that the [protocol design](../../protocol.md) rejected: no per-device signed sets, no revert tracking.

**Use an existing open-source flag platform for definitions and targeting.** Less to build, and a web interface for free. It lost because the operator would run and learn two systems, against a self-contained platform (Noah Grant, 2026-11-30); because several carry licences that need review (research, section 3a); and, as my reasoning and not something tried, because rules like "off wins", device-side version limits, kill and retry would map awkwardly onto their targeting.

**PostgreSQL only.** One backend to test. It lost because it is a second thing for every operator to run.

**Row locks in place of turns.** Copies would read and write at once. It lost for now because every change that reads and then writes would need its own locking, where one copy needed none; taking turns keeps one rule for both backends. It is the way on, should the load harness show the database is the limit.

**An election by a lease row with an expiry.** It needs clocks that agree and a chosen lease length. A session lock needs neither.

**`pg_dump` for backups.** It needs the client tools at a version that matches the server, and its files do not restore to SQLite.

**Build every device's set the moment an operator changes something.** Operators would see the result sooner. It lost because it signs for devices that may never check in, and a kill would send a burst of signing calls.

**A gRPC operator API.** Typed. It lost because a JSON API is easier for the operator's own scripts.

**A signing call for every check-in.** Never stale. It lost because the signature only changes with the content.

### Failure modes and risks

| Failure | Detection | Behaviour | Reach |
|---|---|---|---|
| Signer unreachable | Signing call fails | Sets already built are served, and no other request waits on the signer. New changes, **kills included**, wait | All devices |
| Disk full or file damaged | Check-ins return 5xx; start-up checks | Devices keep their flags. Restore from a backup, which loses later actions | All devices |
| Restore from an old backup | The operator performs it | Older settings return, **including kills** | All devices |
| Clock behind the last set number | Start-up check; "older" refusals | The server logs an error at start; sets resume once the clock passes the number | All devices |
| Two operators change the same flag | Change log order | Last write wins; both are logged | One flag |
| Operator kills the wrong flag | Change log | Lift it. By default that clears its settings | All devices |
| Two copies on one data file | Lock file | The second refuses to start | None |
| One of several copies stops | Load balancer health check | The others answer; another takes the timed work | Requests it had under way |
| PostgreSQL stops | Check-ins return 5xx | Devices keep their flags. Its own availability is the operator's | All devices |
| A copy is cut off while it holds the turn | Requests wait | PostgreSQL ends the connection after `request_timeout_seconds` idle. One cut off in the middle of a statement waits for PostgreSQL's TCP keepalives | All devices, until then |
| Check-in rate beyond what the database handles in turn | Slow check-ins | Delays, then timeouts at connectors; devices keep their flags | All devices |
| Report disagrees with the record | Sequence rules | A full report is requested | One device |
| Flag deleted while devices still declare it | Declared flags in the device record | Left out of sets; devices turn it off | All devices |

### Validation

- **Resolution tests** over every combination of the table, for each of IOF-9, IOF-10, IOF-11, IOF-78 and IOF-79.
- **Protocol tests:** the shared vectors and schema check from the [protocol design](../../protocol.md).
- **With the agent:** the server and the agent core's Linux port, joined by a test connector (IOF-46), through every row of the agent's state table.
- **API tests** for every route and for a connector key refused everywhere else (IOF-120).
- **Load:** 100 simulated devices checking in (IOF-53), reporting check-in time.
- **Both databases:** the server's tests run against SQLite and PostgreSQL, and three copies are stopped in turn during check-ins, a kill and a schedule step.
- **Backups:** back up, restore and compare; run each migration from the previous release.
- **Fuzzing** of the report decoder.

A release is blocked by a set that fails the schema, a connector key that reaches any other route, or a restore that doesn't reproduce the backup.

### Rollout and back-out

1. Schema and the resolution function.
2. The check-in call and the signer.
3. The operator API and `iof`.
4. Packaging as one binary and a container image.

Each step runs its tests alone. **Back-out:** to leave PostgreSQL, take a backup, set `database` and restore it. Otherwise: before the first release, change anything. After it, migrations only go forward, so take a backup before each upgrade; a downgrade means restoring that backup, which loses later actions, kills included. On PostgreSQL the older release restores it into a new, empty database, since it refuses a newer schema.
