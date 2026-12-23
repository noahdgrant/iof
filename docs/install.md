# Install IoF

<!-- group: Run the server -->

Go from a clean Linux machine to a running IoF server. The operator who does it ends with an operator key for the `iof` command-line tool and a connector key for a connector. Everything runs on your machine; IoF calls no service run by its author.

It installs the release binaries and runs the server under systemd. [Run it in a container](#run-it-in-a-container) does the same with the server image. `scripts/test-guides.sh` follows this guide on a clean Debian machine, block by block.

## What you need

- A Linux machine, x86_64 or aarch64, with `sudo`, `curl`, `openssl` and a CA trust store (the `ca-certificates` package on Debian and Ubuntu).
- A host name your connectors and operators can reach, and a TLS certificate for it: the certificate chain in `fullchain.pem` and its private key in `privkey.pem`, in the directory you run these commands from. This guide calls the host `iof.example.net` and uses port 8443; use yours.

The server reads one configuration file and writes one SQLite file. There is nothing else to set up. To run several copies of it, so that the install goes on when one stops, use [PostgreSQL](#postgresql-and-several-copies).

## 1. Install the binaries

Download the archive for this machine and its checksum from the [releases page](https://github.com/noahdgrant/iof/releases):

<!-- guide-test: skip, the test builds this archive with scripts/release-build.sh instead -->
```sh
VERSION=0.1.0   # the release you want
curl -fLO "https://github.com/noahdgrant/iof/releases/download/v$VERSION/iof-$VERSION-$(uname -m)-unknown-linux-musl.tar.gz"
curl -fLO "https://github.com/noahdgrant/iof/releases/download/v$VERSION/iof-$VERSION-$(uname -m)-unknown-linux-musl.tar.gz.sha256"
```

Check it, unpack it and install both programs:

```sh
sha256sum -c iof-*-unknown-linux-musl.tar.gz.sha256
tar -xzf iof-*-unknown-linux-musl.tar.gz
sudo install -m 755 iof-*-unknown-linux-musl/iof-server iof-*-unknown-linux-musl/iof /usr/local/bin/
iof-server --version
```

`iof-server` is the server. `iof` is the operator's tool, and it can live on any machine that reaches the server. Both are static, so they need no other library.

With a Rust toolchain, you can instead install the `iof` command from crates.io:

<!-- guide-test: skip, the test installs the iof built from this checkout -->
```sh
cargo install iof-cli --locked
```

To build the archive yourself instead, run this in a checkout of the repository on a machine with Docker, then continue from `sha256sum` in its `dist/` directory:

<!-- guide-test: skip, scripts/test-release-build.sh checks this build -->
```sh
scripts/release-build.sh 0.1.0
```

## 2. Make a user and the directories

The server runs as its own user, `iof`, which owns the data directory and the key files. The configuration belongs to root, and `iof` can read it.

```sh
sudo useradd --system --home-dir /var/lib/iof --shell /usr/sbin/nologin iof
sudo install -d -o iof -g iof -m 700 /var/lib/iof
sudo install -d -o root -g iof -m 750 /etc/iof
```

## 3. Write the configuration and the signing key

`iof-server configure` writes the configuration file and a new signing key, and nothing else. IoF signs every flag set with that P-256 private key, and devices check the signature with its public half. Every value is a flag, and the values below are an example: each depends on your fleet, so IoF has no default for any of them, and without one the command names the flag it needs and writes nothing. The table after the command says how to choose.

<!-- guide-test: again -->
```sh
sudo iof-server configure /etc/iof/iof.toml \
  --listen 0.0.0.0:8443 \
  --database /var/lib/iof/iof.db \
  --tls-cert /etc/iof/tls-cert.pem --tls-key /etc/iof/tls-key.pem \
  --max-body-bytes 65536 --request-timeout-seconds 30 --database-wait-ms 10000 \
  --rate-limit-requests 600 --rate-limit-window-seconds 60 \
  --key-id 1
sudo chown iof:iof /etc/iof/signing-key.pem
sudo chgrp iof /etc/iof/iof.toml
```

It writes the key to `/etc/iof/signing-key.pem`, beside the configuration (`--signing-key` puts it elsewhere), readable only by its owner: the server refuses to start if anyone else can read it. It overwrites nothing: run again with the same flags, it changes nothing and says so, and it refuses a file already there that it did not write that way.

Keep a copy of the key somewhere safe and offline. Anyone who holds it can sign flag sets your devices accept, and if it is lost, no device accepts a new set until it runs firmware that holds a new public key.

The firmware developer builds the public key into the firmware, with the key ID: a number you choose, which this guide sets to 1. The command prints both on stdout as C source, a `struct iof_key` of [`agent/core/include/iof/key.h`](../agent/core/include/iof/key.h) whose `point` is the 65 bytes of the uncompressed P-256 point and whose `id` is the key ID. Run it again to print them again.

| Flag | Key | How to choose it |
|---|---|---|
| `--listen` | `listen` | The address and port the server listens on. |
| `--database` | `database` | The SQLite file. Put it in `/var/lib/iof`, which only `iof` can read: it holds every device's state and the change log. For PostgreSQL, give `--postgres-url-file` instead, as in [PostgreSQL](#postgresql-and-several-copies). |
| `--tls-cert`, `--tls-key` | `tls_cert`, `tls_key` | The certificate chain and private key, in PEM, which step 4 installs. Without them, give `--insecure-http`, and the server serves plain HTTP. Keys travel in every request, so serve plain HTTP only behind a proxy that adds TLS, on a network nobody else can read. |
| `--max-body-bytes` | `max_body_bytes` | The largest request the server accepts; larger ones get 413. A check-in carries one report in base64, a third larger than the report, so set it above that for the largest report your firmware sends. The firmware developer knows how large that can be. |
| `--request-timeout-seconds` | `request_timeout_seconds` | How long the server waits for a request, from the TLS handshake to its answer; slower ones get 408. Allow for the slowest network between a connector and the server, and for the signer. |
| `--database-wait-ms` | `database_wait_ms` | How long a request may wait for the database in all, in milliseconds: for connections, turns and rows, and a check-in's second transaction. Time with decision hooks, a signer, a field source or a plugin, which have their own timeouts, doesn't count. Above 0 and under `request_timeout_seconds`. A request other than an operator's change that is still waiting for its first connection after half of this is refused too, as it could not finish in time. A request that waits longer, or past nine tenths of `request_timeout_seconds`, is refused with 503 and a `Retry-After` of a random number of seconds between this, rounded up, and twice that, and nothing of it is kept. An operator request that may already have applied part of its work is answered 500 instead, saying so: check before sending it again. A check-in whose report was already applied gets no set (`200 {}`), and the current one at its next check-in. Set it under how long your connectors wait for an answer, so a server past what it can serve refuses at once instead of answering late. |
| `--rate-limit-requests`, `--rate-limit-window-seconds` | `rate_limit_requests`, `rate_limit_window_seconds` | Each peer address (an IPv6 /64 counts as one) may make this many requests in each window; the rest get 429. A connector is one peer for all its devices, so allow the most check-ins one connector makes in a window, with room to spare. A connector tries a refused check-in again later. |
| `--key-id` | `[signer]` `key_id` | The ID the firmware knows the signing key by. |

The keys below are not flags. Add them to `/etc/iof/iof.toml` by hand:

| Key | How to choose it |
|---|---|
| `[signer]` | `configure` writes `kind = "file"` with the key's `path` and its `key_id`. To keep the key in a signing service you run instead, replace them with `kind = "service"`, `url` (https), `credential_file` (a file only its owner can read, holding the bearer credential) and `timeout_ms`, and delete the key file; the [server design](../design/server.md) gives the service's two calls. |
| `stop_timeout_seconds` | Optional. How long the server waits for the requests under way when it is [told to stop](#stop-the-server); above 0. Left out, it is `request_timeout_seconds`, which cuts off none of them. A shorter time stops sooner and may cut some off. |
| `restore_on_enable` | Optional. When a disabled flag is enabled, IoF deletes the flag's settings, so it stays off until an operator chooses who gets it. `true` keeps them instead. |
| `[oidc]` | Optional. Sign-in to the web UI through your OIDC identity provider; without it, sign-in is off and keys still work. Register IoF with the provider as a confidential client whose redirect URL is this server's `/callback`, then set `issuer` (https), `client_id`, `client_secret_file` (a file only its owner can read, holding the client secret), `redirect_url` and `session_seconds`, how long a sign-in lasts. To give people their role from the provider's groups, set `groups_claim` to the ID token claim that lists them and add `[[oidc.map]]` entries with `provider_group`, `role` (`viewer`, `editor` or `project_admin`) and `project` for a [project](#projects) other than `default`; in each project, the first entry that matches wins. Otherwise a project admin sets each person's role with `iof person set`. The [web UI design](../design/ui.md) has the details. |
| `[ui]` | Optional. `refresh_seconds` is how often a page open in a visible tab of the web UI asks the server again, 10 when left out and never 0. Raise it if those reads slow a large fleet's server. |

## 4. Install the TLS certificate

```sh
sudo install -o iof -g iof -m 600 fullchain.pem /etc/iof/tls-cert.pem
sudo install -o iof -g iof -m 600 privkey.pem /etc/iof/tls-key.pem
```

`iof` and connectors check the certificate against the trust store of the machine they run on. If your certificate comes from your own CA, add the CA to the trust store of each of those machines.

## 5. Create the first operator key

`iof-server init` creates the database and the first operator key, a system admin: it is a project admin in every [project](#projects), and creates projects. `init` prints the key once. IoF keeps only its fingerprint, so store the key in your password manager now. The name, here `alice`, is yours: the change log names you by it.

```sh
IOF_KEY="$(sudo -u iof iof-server init /etc/iof/iof.toml alice)"
export IOF_KEY
echo "$IOF_KEY"
```

`init` refuses to make a second system admin key while one is live. Make more, one per person, with `iof key create <name> <role>`: `viewer` reads, `editor` creates flags and changes the flags it or its teams own, and `project-admin` does everything in the project. No other key is a system admin: make a person one with `iof system-admin add <id>` once they have signed in. The [roles design](../design/roles.md#roles) says what each role allows.

## 6. Start the server

Install a systemd unit and start it:

<!-- guide-test: skip, the test machine has no systemd: it starts the server by hand, as below -->
```sh
sudo tee /etc/systemd/system/iof-server.service >/dev/null <<'EOF'
[Unit]
Description=IoF server
Wants=network-online.target
After=network-online.target

[Service]
User=iof
Group=iof
ExecStart=/usr/local/bin/iof-server serve /etc/iof/iof.toml
Restart=on-failure
# Longer than the server may take to stop: see "Stop the server".
TimeoutStopSec=60

[Install]
WantedBy=multi-user.target
EOF
sudo systemctl daemon-reload
sudo systemctl enable --now iof-server
journalctl -u iof-server -n 5
```

On a machine without systemd, give your own supervisor this command:

<!-- guide-test: background -->
```sh
sudo -u iof iof-server serve /etc/iof/iof.toml
```

The server applies any database migrations, then logs `iof-server: serving https://0.0.0.0:8443` on stderr, and one line per request after it. If it stops instead, the line before names what to fix in the configuration or the files. A second copy on the same SQLite file refuses to start.

### Stop the server

`systemctl stop` sends SIGTERM, and Ctrl-C sends SIGINT. On either, the server takes no more requests, answers those under way, finishes the webhook deliveries and plugins' calls it has started, and ends. A second signal ends it at once, with requests unfinished.

It waits for `stop_timeout_seconds`, or `request_timeout_seconds` when you leave that out, and then up to `database_wait_ms` to let go of its database. What is still under way after that is cut off, and the log says how much. Give your supervisor longer than all of it before it kills the server: `TimeoutStopSec` in the unit above, `--stop-timeout` in Docker, `terminationGracePeriodSeconds` in Kubernetes. The 60 seconds in this guide cover its example values; work out your own from yours.

Each connection to the server is an open file. The server raises its own limit on them to the most the machine allows it, so the unit needs no `LimitNOFILE`. If the log says `cannot accept connections: it holds all of the ... files it may have open`, raise that hard limit: `LimitNOFILE` in the unit, or `--ulimit nofile` for a container.

## 7. Check it with `iof`

`iof` reads the server's URL and your operator key from the environment:

```sh
export IOF_SERVER=https://iof.example.net:8443
iof device list
```

It prints `{"devices": []}`: no device has checked in yet. `iof --help` lists every command.

## 8. Create a connector key

Each connector calls the server with a connector key of its own, which works only for the check-in call:

```sh
iof key create leshan connector
```

Give the `key` it prints to whoever runs the connector: the [Leshan connector](../connectors/lwm2m-leshan/README.md), or one written with the [connector guide](connector.md). `iof key revoke <id> --yes` stops a key working.

## Projects

One server can serve several independent products, each in a project of its own: its flags, devices, groups, settings, keys, roles and change log, which nothing done in another project reaches. An install has the project `default`, and with one product there is nothing to do. A system admin makes another:

```sh
iof project create sensor
iof --project sensor flag list
```

`--project`, or `IOF_PROJECT`, says which project `iof` works in; without it, `iof` works in the project of your key. A connector key belongs to the project it was made in, and that decides the project of each device it checks in, so make one for each project's connector with `iof --project sensor key create <name> connector`.

A new project builds no flag sets until the configuration names its signing key, which must not be the key of another project. Make a key that only `iof` can read, and print its public half as the 65 bytes a `struct iof_key`'s `point` takes:

<!-- guide-test: skip, scripts/test-linux-sample.sh runs a project with a key of its own -->
```sh
(umask 077 && sudo openssl ecparam -name prime256v1 -genkey -noout -out /etc/iof/sensor-signing-key.pem)
sudo chown iof:iof /etc/iof/sensor-signing-key.pem
sudo openssl ec -in /etc/iof/sensor-signing-key.pem -pubout -outform DER 2>/dev/null | tail -c 65 | od -An -tx1
```

Keep an offline copy of it as of the install's key, build its public half into that product's firmware with a key ID, add this to the configuration and restart the server:

<!-- guide-test: skip, scripts/test-linux-sample.sh runs a project with a key of its own -->
```toml
[projects.sensor.signer]
kind = "file"
path = "/etc/iof/sensor-signing-key.pem"
key_id = 1
```

A system admin renames a project with `iof project rename sensor heat-pump`, or on the Projects page, and its keys, people's roles, flags and devices go with it. Where the configuration names the project, in its signer table or an `[[oidc.map]]` entry, change the name there and restart the server first: the rename is refused until then. A plugin granted the project carries on under the new name, with its schedules and other keys in the project. Scripts, `IOF_PROJECT` and saved links that name the old name are refused afterwards. The default project can be renamed too, and stays the default: `iof` and scripts that name no project go on acting in it.

The [projects design](../design/projects.md) says what belongs to a project and what belongs to the install.

## Webhooks

IoF can call a URL of yours when something happens, once the configuration has a `[webhooks]` table. The [webhooks guide](webhooks.md) turns them on.

## Decision hooks

IoF can ask a service of yours before a change turns a flag on, and refuse the change when it says no. The [decision hooks guide](decision-hooks.md) registers one.

## Plugins

Plugins add to what the server does. It runs each in a sandbox, with only what you grant it. The [plugin guide](plugins.md) installs one.

## Import and export

`iof import` sets up flags, groups, settings and field values from one file, and `iof export` writes one. A file travels in one request, so `max_body_bytes` must be at least its size and `request_timeout_seconds` enough to apply it. Check-ins wait while it is applied: on PostgreSQL, only those of its project. The [import guide](import.md) describes the format and how to [split a large fleet](import.md#a-large-fleet).

## AI agents

The server answers [MCP](https://modelcontextprotocol.io) at `/mcp`, and `iof mcp` does on stdio. Both take an operator key and nothing needs turning on. The [AI agents guide](mcp.md#connect-an-agent-over-mcp) connects an agent.

## PostgreSQL and several copies

SQLite keeps an install to one copy of the server. With PostgreSQL, several copies serve one install behind a load balancer: any copy answers any request and signs flag sets, so disabling a flag does not wait for a particular one, and when a copy stops the others carry on. PostgreSQL 17 is the version IoF is tested with, and 16 is the oldest whose SQL it needs. Its own availability and backups' safekeeping are yours.

### Choose PostgreSQL

Make a database and a user for IoF on your PostgreSQL server, then give the server its URL in a file only `iof` can read, since it holds the password. Add `sslmode=verify-full` unless the network between them is private:

<!-- guide-test: skip, scripts/check.sh postgres runs the server against PostgreSQL -->
```sh
(umask 077 && echo 'postgres://iof:PASSWORD@db.example.net/iof?sslmode=verify-full' | sudo tee /etc/iof/postgres-url >/dev/null)
sudo chown iof:iof /etc/iof/postgres-url
```

For a new install, give `iof-server configure` in step 3 `--postgres-url-file /etc/iof/postgres-url`, `--postgres-connections` and `--stop-notice-seconds` in place of `--database`. To change a configuration already written, replace its `database` line in `/etc/iof/iof.toml` with:

<!-- guide-test: skip, scripts/check.sh postgres runs the server against PostgreSQL -->
```toml
postgres.url_file = "/etc/iof/postgres-url"
postgres.connections = 8
postgres.stop_notice_seconds = 15
```

`connections` is how many connections each copy holds for requests, at least 2. Requests other than operators' changes take at most all of them but one, so a change such as disabling a flag finds a connection even while a fleet's check-ins wait for one. Each copy holds as many again for authentication and as many for plugins' turns, one for counts, four for plugins' short reads and one for its place in the install: 3 × `connections` + 6 in all. It opens them all as it starts, and refuses to start when the database can't give them. There is no default and no maximum: set it from what your database can take. Its `max_connections` has to cover that for every copy, and beside them `superuser_reserved_connections` and `reserved_connections`, the extra copy of a rolling deploy, commands such as `iof-server backup`, and the new connection of a copy that rejoins the install, which opens before its old one ends.

`stop_notice_seconds` is how long a copy that is told to stop goes on taking requests after it says it can't serve, so that your load balancer notices before it closes. Set it longer than your load balancer takes to skip a copy: the time between its questions, times the answers it waits for, plus how long it waits for one. There is no default and no maximum. With nothing in front that asks, set 0.

Then carry on as for SQLite. The connection must reach PostgreSQL itself, or a pooler in session mode: a pooler in transaction mode breaks the locks the copies rely on.

### Move an install from SQLite

Back up, stop the server, make the change to the configuration above, and run:

<!-- guide-test: skip, scripts/check.sh postgres moves an install -->
```sh
sudo -u iof iof-server move /etc/iof/iof.toml /var/lib/iof/iof.db
```

Everything moves: flags, devices, groups, settings, people, keys, plugins and the change logs. Signing keys stay where `[signer]` says. The SQLite file is left as it was. Start the server again.

### Run several copies

Give every copy the same configuration, apart from `listen` and the certificate, and the same files it names:

- **Signing:** you choose where the key lives, and IoF has no default. Either put the same key file, with the same `key_id`, on every copy, or run a signing service every copy calls (`kind = "service"`). A key file means no service to run; a service keeps the private key off the servers. A copy whose signer differs from the install's refuses to start.
- **Secrets and plugins:** `[oidc]`'s `client_secret_file`, a service's `credential_file`, and any `[[plugins]]` files.
- **The same values** for the settings below.

Some settings apply to the copy that has them, and some to the whole install:

| Setting | Applies to | When copies differ |
|---|---|---|
| `restore_on_enable`, `[webhooks]`, `[[oidc.map]]`, `[ui]` | The copy that answers | Nothing checks them: a request gets the behaviour of whichever copy answers it |
| `require_plugin_signatures`, `[plugin_maximum]` | The whole install. It keeps the values of the first copy to start or, after `move` or `restore`, the values that came with the data, until you apply others | A copy with another value refuses to start, and says both |
| `[[publishers]]` | The whole install | A publisher in any copy's file is trusted by every copy |
| `[[plugins]]` | The whole install | A copy installs or changes what its file names as it starts, so the last one to start wins |

To change `require_plugin_signatures` or `[plugin_maximum]`, edit one copy's file and apply it to the install. `--dry-run` prints what would change:

<!-- guide-test: skip, scripts/check.sh postgres applies the settings -->
```sh
sudo -u iof iof-server apply-plugin-settings /etc/iof/iof.toml --dry-run
sudo -u iof iof-server apply-plugin-settings /etc/iof/iof.toml
```

Copies that are serving follow at once. Then give every other copy the same values, or it refuses to start the next time. On SQLite there is nothing to apply: change the file and restart.

Put any load balancer in front. It need not keep a client on one copy. If it passes connections through, each copy sees the client's address; if it ends them itself, every request comes from its address, so set `rate_limit_requests` for all of them together. Each copy counts its own limit.

Have the load balancer ask each copy `GET /health/ready`, over the scheme the copy serves, and send requests only to the copies that answer 200. A copy answers 503 while it can't reach PostgreSQL or has lost its place in the install, and 200 again once it is back. It answers 200 however busy it is, so an overload takes no copy out. The question needs no key, counts toward no rate limit and is not logged. How often to ask, and how many answers to wait for before taking a copy out, depend on your load balancer: until then, check-ins sent to a copy that lost its database fail, and those devices get their flags at a later one. In HAProxy, for example:

<!-- guide-test: skip, a load balancer needs several copies -->
```
backend iof
    option httpchk GET /health/ready
    http-check expect status 200
    default-server check check-ssl ssl verify required ca-file /etc/ssl/certs/ca-certificates.crt
    server one iof-1.example.net:8443 verifyhost iof-1.example.net
    server two iof-2.example.net:8443 verifyhost iof-2.example.net
```

`GET /health/live` answers 200 while the process answers at all. Use it for what restarts a copy that hangs, and never `/health/ready`: restarting a copy doesn't bring its database back.

To restart copies without failing a request, stop one, start it, wait until its `GET /health/ready` answers 200, and go on to the next. A copy told to stop answers 503 there at once, goes on taking requests for `stop_notice_seconds`, then [stops](#stop-the-server). Its supervisor has to allow for `stop_notice_seconds` too. Leave enough copies to serve the fleet meanwhile. An upgrade that changes the database still needs [every copy stopped](#back-up-and-upgrade).

One copy at a time sends webhooks and runs plugins' timers, and another takes over when it stops. A copy told to stop finishes what it has started first. When one is killed or loses its connection, work that was under way is done again, so a webhook receiver should drop an event ID it has seen.

Copies may start at once: they join and apply their files one at a time. A copy that cannot reach PostgreSQL because it is down, restarting or full tries again, waiting longer each time: for a limited number of attempts as it starts, and for as long as that lasts once it serves. Any other failure, such as a refused password, stops it, so run each copy under something that restarts it.

Set `tcp_keepalives_idle` and `tcp_keepalives_interval` on PostgreSQL, so that it notices a copy cut off from it soon: by default it can take very long. Check-ins of one project share its turn, so a check-in on one copy no longer waits for check-ins on the others: only for one of the same device, for a change of its project, and for the requests ahead of it on its own copy. A change in a project waits for the check-ins of that project under way, and they wait for it; a change to the install, such as to a plugin or a project's name, waits for everything under way.

## Metrics

Each copy can give its metrics to Prometheus, or to anything else that reads its text format. They are off until you give them an address in `/etc/iof/iof.toml`, above its first `[table]`, and restart the server:

<!-- guide-test: skip, the server's tests read its metrics -->
```toml
metrics_listen = "127.0.0.1:9464"
```

They are then at `http://127.0.0.1:9464/metrics`, over plain HTTP with no key. They count and name no device or flag, but they describe your install, so use an address only your monitoring system reaches. Read each copy at its own address, not through the load balancer. In a container, listen on `0.0.0.0:9464` and publish the port only to that system.

| Metric | What it is |
|---|---|
| `iof_requests_total` | Requests answered, by `status` and by `request`: `check_in` or `other` |
| `iof_check_in_duration_seconds` | A histogram of how long each check-in answered 200 took |
| `iof_database_wait_seconds` | A histogram of each wait for the database, by `pool` |
| `iof_database_connections_in_use`, `iof_database_connections` | The database connections in use, and all the copy holds, by `pool` |
| `iof_open_connections`, `iof_open_files_limit` | Connections open to the server, and how many files it may have open. Each connection is one |
| `iof_queue_waiting` | What waits in each `queue`: `webhook_deliveries`, those to be tried again included, and `plugin_events`. Every copy shows the same count, so take the highest and do not add them up |

The pools are `requests`, `authentication` and, on PostgreSQL, `changes`, the connection kept for operators' changes, and `plugin_turns`.

Alert on these:

| Alert on | Which means |
|---|---|
| `up == 0`, which Prometheus sets | The copy does not answer. It still answers its metrics while it refuses requests, so it is stopped or cut off |
| `rate(iof_requests_total{status="503"}[5m]) > 0` for some minutes | The copy is offered more than its database serves in time. Devices keep their flags and connectors try again, but changes reach devices later. Add a copy, or give the database more |
| `rate(iof_requests_total{status="408"}[5m]) > 0` | Requests take longer than `request_timeout_seconds`. Look at what they call: a signing service, a decision hook or a plugin |
| `rate(iof_requests_total{status="429"}[5m]) > 0` | A peer is over `rate_limit_requests`. If it is your connector or load balancer, raise the limit; the log names the peer |
| `iof_open_connections / iof_open_files_limit > 0.8` | The copy will soon accept no more connections, an operator's included. Raise its limit on open files, or add a copy |
| `max(iof_queue_waiting) by (queue)` rising for longer than a receiver is usually down | A webhook receiver or a plugin does not keep up, or the server has no `[webhooks]` table to send with |

To see one coming, graph the check-in rate, `rate(iof_check_in_duration_seconds_count[5m])`, with the time most check-ins take, `histogram_quantile(0.95, rate(iof_check_in_duration_seconds_bucket[5m]))`, and the same of `iof_database_wait_seconds_bucket` for the pool `requests`. The server refuses a request other than an operator's change with 503 once half of `database_wait_ms` has passed before its first connection, so alert when that wait nears half.

## Back up and upgrade

Back up while the server runs, then copy the backup off the machine with a copy of the signing key. `iof-server backup` refuses a file that already holds data, so each backup goes to a new file, named for the day with a random end:

<!-- guide-test: again -->
```sh
sudo -u iof iof-server backup /etc/iof/iof.toml "$(sudo -u iof mktemp "/var/lib/iof/iof-backup-$(date +%Y%m%d)-XXXXXX.db")"
```

With PostgreSQL, the same command writes a SQLite file, from one moment, while the copies serve, and the file is readable only by its owner.

On SQLite, `iof-server backup` is the way to copy the database: the newest changes are in the file `iof.db-wal` beside `iof.db`, so a plain copy of `iof.db` alone can miss them, such as a flag being disabled. Keep both on a disk of the machine, not on a network file system.

To restore, stop the server, every copy of it, and run `sudo -u iof iof-server restore /etc/iof/iof.toml <backup>`. It brings back the state at the time of the backup and loses every later change, disabling a flag included.

To upgrade, back up, stop every copy of the server, install the new binaries as in step 1, and start it. It applies the new release's migrations as it starts. They only go forward, so going back to the old release means restoring the backup. With PostgreSQL, the old release can't restore over the newer schema: create a new, empty database, put its URL in the `[postgres]` URL file of every copy, and restore into it. Upgrade the server before any device takes firmware built with the new release's agent: an older server may not read its reports. Upgrading from a release without projects puts everything in the project `default`. Upgrading from 0.2.0 or earlier stops each plugin that is on, since it was built for an older plugin interface: install its new version, such as the new release's `rollout-schedules`, and resume the rollout schedules that were running. In the configuration file, the key that keeps a flag's settings when it is enabled again is now `restore_on_enable`, and the server does not start with its old name.

## Run it in a container

The server image holds `iof-server` alone and runs it as user 65532, with the database in the volume at `/var/lib/iof`. In place of steps 2 to 5, give user 65532 the directory `/etc/iof` and the certificate, write the configuration and signing key with the image, as in step 3, and create the first operator key:

<!-- guide-test: skip, scripts/check-image.sh runs the image this way -->
```sh
IMAGE=ghcr.io/noahdgrant/iof:0.1.0   # the release you want
sudo install -d -o 65532 -g 65532 -m 755 /etc/iof
sudo install -o 65532 -g 65532 -m 600 fullchain.pem /etc/iof/tls-cert.pem
sudo install -o 65532 -g 65532 -m 600 privkey.pem /etc/iof/tls-key.pem
sudo docker run --rm -v /etc/iof:/etc/iof "$IMAGE" configure /etc/iof/iof.toml \
  --listen 0.0.0.0:8443 \
  --database /var/lib/iof/iof.db \
  --tls-cert /etc/iof/tls-cert.pem --tls-key /etc/iof/tls-key.pem \
  --max-body-bytes 65536 --request-timeout-seconds 30 --database-wait-ms 10000 \
  --rate-limit-requests 600 --rate-limit-window-seconds 60 \
  --key-id 1
sudo docker run --rm -v /etc/iof:/etc/iof:ro -v iof-data:/var/lib/iof "$IMAGE" init /etc/iof/iof.toml alice
sudo docker run -d --name iof-server --restart unless-stopped --stop-timeout 60 \
  -v /etc/iof:/etc/iof:ro -v iof-data:/var/lib/iof -p 8443:8443 "$IMAGE"
```

Keep an offline copy of `/etc/iof/signing-key.pem`, and give the public key `configure` printed to the firmware developer, as step 3 says. `--stop-timeout` is how long Docker waits for the server to [stop](#stop-the-server) before it kills it. The database must be in `/var/lib/iof`, the volume.

The other `iof-server` commands run the same way, for example `backup` with a second volume to write to. Install `iof` from the release archive, as in step 1.
