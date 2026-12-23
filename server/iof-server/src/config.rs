//! The server's configuration file, in TOML.
//!
//! Every key the design names is read here as its feature arrives. A value whose wrong
//! default would be unsafe has no default, so a file without it is refused.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;

use crate::database::Location;
use crate::plugins::publishers::Entry as Publisher;
use crate::plugins::{Configured, Maximum};
use crate::projects;
use crate::roles::Role;
use crate::signer::Credential;

#[derive(Debug, PartialEq, Eq)]
pub struct Config {
    /// The address and port the server listens on.
    pub listen: SocketAddr,
    /// The address and port of the copy's metrics, over plain HTTP with no key. Without it
    /// they are not served (IOF-411).
    pub metrics_listen: Option<SocketAddr>,
    /// Where the state is: the SQLite file `database` names, created when it does not
    /// exist, or the PostgreSQL database of `[postgres]`. The operator sets one of them.
    pub database: Location,
    /// How many connections a copy on PostgreSQL holds for requests, from `[postgres]
    /// connections`: at least 2, with no default and no maximum. It holds as many again
    /// for authentication and as many for plugins' turns. 1 on SQLite, which has one
    /// writer.
    pub connections: u32,
    /// The largest request body the server accepts. The operator sets it; there is no default.
    pub max_body_bytes: usize,
    /// How long the server waits for a request's headers, and for a route to answer,
    /// before it gives up on the request. The operator sets it; there is no default.
    pub request_timeout: Duration,
    /// How long a request may wait for the database in all, before it is answered 503, or
    /// a check-in that has committed 200 with no set: above 0 and under `request_timeout`.
    /// The operator sets it; there is no default.
    pub database_wait: Duration,
    /// How long a copy told to stop goes on accepting requests after it says it cannot
    /// serve, so that a load balancer has asked before it closes, from `[postgres]
    /// stop_notice_seconds`: the operator sets it, 0 included; there is no default. 0 on
    /// SQLite, where there is no other copy to send requests to.
    pub stop_notice: Duration,
    /// How long it then waits for the requests under way, from `stop_timeout_seconds`.
    /// `request_timeout` when left out, which no request under way outlasts.
    pub stop_timeout: Duration,
    /// How many requests the server answers in each window from each peer (an IPv4
    /// address or an IPv6 /64).
    /// The operator sets it; there is no default.
    pub rate_limit: RateLimit,
    /// HTTPS, or plain HTTP when the operator switched it on.
    pub transport: Transport,
    /// What signs the default project's flag sets. The operator chooses; there is no default.
    pub signer: SignerConfig,
    /// What signs each other project's flag sets, from its `[projects.<name>.signer]` table.
    /// A project with none gets no new sets, since no two projects share a key (IOF-190).
    pub project_signers: BTreeMap<String, SignerConfig>,
    /// Enabling a flag keeps the flag's settings when `true`. By default it deletes them,
    /// so the flag stays off until an operator sets it again (IOF-71, IOF-72).
    pub restore_on_enable: bool,
    /// Sign-in to the web UI. Without it, sign-in is off and only keys work (IOF-165).
    pub oidc: Option<Oidc>,
    /// How often a visible page of the web application reads what it shows again, from the
    /// `[ui]` table: `refresh_seconds`, 10 when left out and never 0.
    pub ui_refresh: Duration,
    /// How webhooks are delivered. Without it, webhooks are off.
    pub webhooks: Option<Webhooks>,
    /// Whether a decision hook may be `http`, from the `[decision_hooks]` table. `false`
    /// when left out, the safe one. Decision hooks can't be turned off: one registered is
    /// always asked.
    pub decision_hooks_allow_http: bool,
    /// The plugins each `[[plugins]]` entry installs, or brings up to it, at each start.
    pub plugins: Vec<Configured>,
    /// The publishers each `[[publishers]]` entry trusts.
    pub publishers: Vec<Publisher>,
    /// Whether a plugin installed from a file needs a signature too (IOF-310). `false`
    /// when left out.
    pub require_plugin_signatures: bool,
    /// The most memory and call time any plugin may be held to, from the
    /// `[plugin_maximum]` table. IoF sets none.
    pub plugin_maximum: Maximum,
    /// The install is only for trying IoF, as the demo image's is: the server says so in
    /// its log at start and the web UI on every page. `false` when left out.
    pub not_for_production: bool,
}

/// The `[webhooks]` table. See "Turning it on" in `design/webhooks.md`. The operator
/// sets each value; only `allow_http` has a default, the safe one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Webhooks {
    /// How long one attempt waits for the receiver's answer.
    pub timeout: Duration,
    /// How many times a delivery is tried.
    pub attempts: u64,
    /// The wait before the second attempt; each later wait doubles it.
    pub first_retry: Duration,
    /// How long a finished delivery stays readable.
    pub keep: Duration,
    /// Whether an endpoint may be `http`.
    pub allow_http: bool,
}

/// The `[ui]` table as written.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct UiTable {
    refresh_seconds: Option<NonZeroU64>,
}

/// How often a page reads again when `refresh_seconds` is left out.
pub const DEFAULT_UI_REFRESH: Duration = Duration::from_secs(10);

/// The `[decision_hooks]` table as written.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct DecisionHooksTable {
    #[serde(default)]
    allow_http: bool,
}

/// The `[plugin_maximum]` table as written.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct PluginMaximumTable {
    memory_bytes: Option<NonZeroU64>,
    call_timeout_ms: Option<NonZeroU64>,
}

/// The `[webhooks]` table as written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WebhooksTable {
    timeout_seconds: NonZeroU64,
    attempts: NonZeroU64,
    first_retry_seconds: NonZeroU64,
    keep_seconds: NonZeroU64,
    #[serde(default)]
    allow_http: bool,
}

/// The `[oidc]` table: the OIDC provider people sign in to the web UI with (IOF-163), and
/// how their role comes from it (IOF-164). See "Sign-in" in `design/ui.md`.
#[derive(Debug, Deserialize, PartialEq, Eq, Clone)]
#[serde(deny_unknown_fields)]
pub struct Oidc {
    /// The provider's issuer URL: `https`, or `http` on a loopback address on a server
    /// that serves plain HTTP.
    pub issuer: String,
    pub client_id: String,
    /// A file only its owner can read, holding the client secret.
    pub client_secret_file: PathBuf,
    /// The URL of this server's `/callback`, as registered with the provider.
    pub redirect_url: String,
    /// How long a session lasts. The operator sets it; there is no default.
    pub session_seconds: NonZeroU64,
    /// The ID token claim that lists the person's groups at the provider.
    #[serde(default)]
    pub groups_claim: Option<String>,
    /// The `[[oidc.map]]` entries, in the order sign-in tries them.
    #[serde(default)]
    pub map: Vec<Mapping>,
}

/// One `[[oidc.map]]` entry: a person in the provider's group `provider_group` gets `role`
/// in one project.
#[derive(Debug, Deserialize, PartialEq, Eq, Clone)]
#[serde(deny_unknown_fields)]
pub struct Mapping {
    pub provider_group: String,
    pub role: Role,
    /// The project the entry gives access in; the default one when left out.
    #[serde(default)]
    pub project: Option<String>,
}

impl Mapping {
    /// The project the entry names, or `default`, the default project's name now, when it
    /// names none.
    pub fn project_or<'a>(&'a self, default: &'a str) -> &'a str {
        self.project.as_deref().unwrap_or(default)
    }
}

/// A `[projects.<name>]` table.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectTable {
    signer: SignerConfig,
}

/// The `[signer]` table: a key file or a signing service.
#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum SignerConfig {
    /// A P-256 private key in a PEM file, and the key ID the firmware knows it by (IOF-39).
    File { path: PathBuf, key_id: u64 },
    /// A signing service the operator runs, at an `https` URL (IOF-134). The bearer
    /// credential IoF sends it is in `credential_file`, which only its owner may read.
    /// `timeout_ms` bounds each call; the operator sets it and there is no default.
    Service {
        url: String,
        credential_file: PathBuf,
        timeout_ms: u64,
    },
}

/// At most `requests` requests in each `window`; the rest are refused with 429.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct RateLimit {
    pub requests: u64,
    pub window: Duration,
}

/// How the server serves its APIs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Transport {
    /// HTTPS with the operator's certificate chain and private key, both PEM files.
    Https { cert: PathBuf, key: PathBuf },
    /// Plain HTTP, served only when the file sets `insecure_http = true`.
    Http,
}

/// The `[postgres]` table. The connection URL holds the password, so it is read from a
/// file only its owner can read.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PostgresTable {
    url_file: PathBuf,
    /// How many a database can give each copy depends on its size and on how many copies
    /// share it, so the operator sets it: no default and no maximum.
    connections: u32,
    /// How soon a load balancer stops sending to a copy is how the operator set it up, and
    /// too short a time loses requests: no default and no maximum. 0 for none.
    stop_notice_seconds: u64,
}

/// The file as written, before the TLS keys are checked against each other.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    listen: SocketAddr,
    metrics_listen: Option<SocketAddr>,
    database: Option<PathBuf>,
    postgres: Option<PostgresTable>,
    max_body_bytes: usize,
    request_timeout_seconds: NonZeroU64,
    database_wait_ms: NonZeroU64,
    stop_timeout_seconds: Option<NonZeroU64>,
    rate_limit_requests: NonZeroU64,
    rate_limit_window_seconds: NonZeroU64,
    tls_cert: Option<PathBuf>,
    tls_key: Option<PathBuf>,
    #[serde(default)]
    insecure_http: bool,
    #[serde(default)]
    restore_on_enable: bool,
    signer: SignerConfig,
    #[serde(default)]
    projects: BTreeMap<String, ProjectTable>,
    oidc: Option<Oidc>,
    #[serde(default)]
    ui: UiTable,
    webhooks: Option<WebhooksTable>,
    #[serde(default)]
    decision_hooks: DecisionHooksTable,
    #[serde(default)]
    plugins: Vec<Configured>,
    #[serde(default)]
    plugin_maximum: PluginMaximumTable,
    #[serde(default)]
    publishers: Vec<Publisher>,
    #[serde(default)]
    require_plugin_signatures: bool,
    #[serde(default)]
    not_for_production: bool,
}

impl Config {
    /// Reads and checks the file at `path`. The error is a sentence for the operator.
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        let file: File = toml::from_str(&text)
            .map_err(|error| format!("{} is not a valid configuration: {error}", path.display()))?;
        let path = path.display();
        let transport = match (file.tls_cert, file.tls_key, file.insecure_http) {
            (Some(cert), Some(key), false) => Transport::Https { cert, key },
            (None, None, true) => Transport::Http,
            (Some(_), Some(_), true) => {
                return Err(format!(
                    "{path} sets both tls_cert and insecure_http = true: choose one"
                ));
            }
            (Some(_), None, _) => return Err(format!("{path} sets tls_cert without tls_key")),
            (None, Some(_), _) => return Err(format!("{path} sets tls_key without tls_cert")),
            (None, None, false) => {
                return Err(format!(
                    "{path} has no tls_cert and tls_key: set them to serve HTTPS, \
                     or set insecure_http = true to serve plain HTTP"
                ));
            }
        };
        if let Some(oidc) = &file.oidc {
            check_oidc(oidc, transport == Transport::Http)
                .map_err(|why| format!("{path}: {why}"))?;
        }
        // Which project is the default is the database's: the server refuses a table of its
        // name at start.
        for name in file.projects.keys() {
            if !projects::valid_name(name) {
                return Err(format!(
                    "{path}: {}",
                    projects::Error::BadName(name.clone())
                ));
            }
        }
        for entry in &file.plugins {
            entry
                .check()
                .map_err(|why| format!("{path}: a [[plugins]] entry: {why}"))?;
        }
        let mut names = std::collections::BTreeSet::new();
        // An entry with no name is installed under the name its plugin declares, which is
        // known when the file is read.
        if let Some(twice) = file
            .plugins
            .iter()
            .filter_map(|entry| entry.name.as_ref())
            .find(|name| !names.insert(*name))
        {
            return Err(format!(
                "{path} has two [[plugins]] entries named \"{twice}\""
            ));
        }
        let mut connections = 1;
        let mut stop_notice = Duration::ZERO;
        let database = match (file.database, file.postgres) {
            (Some(path), None) => Location::Sqlite(path),
            (None, Some(table)) => {
                if table.connections < 2 {
                    return Err(format!(
                        "{path} sets [postgres] connections to {}, which must be at least 2",
                        table.connections
                    ));
                }
                connections = table.connections;
                stop_notice = Duration::from_secs(table.stop_notice_seconds);
                let url = Credential::read_named("PostgreSQL URL file", &table.url_file)?;
                let url = url.secret();
                // The value is not echoed: it may hold a password.
                if !url.starts_with("postgres://") && !url.starts_with("postgresql://") {
                    return Err(format!(
                        "{} does not hold a postgres:// URL",
                        table.url_file.display()
                    ));
                }
                Location::Postgres(url.to_owned())
            }
            (Some(_), Some(_)) => {
                return Err(format!(
                    "{path} sets both database and [postgres]: choose one"
                ));
            }
            (None, None) => {
                return Err(format!(
                    "{path} has no database: set database to the path of a SQLite file, or \
                     [postgres] to use PostgreSQL"
                ));
            }
        };
        let request_timeout = Duration::from_secs(file.request_timeout_seconds.get());
        let database_wait = Duration::from_millis(file.database_wait_ms.get());
        if database_wait >= request_timeout {
            return Err(format!(
                "{path} sets database_wait_ms to {}, which must be under request_timeout_seconds \
                 ({} ms)",
                file.database_wait_ms,
                request_timeout.as_millis()
            ));
        }
        Ok(Self {
            listen: file.listen,
            metrics_listen: file.metrics_listen,
            database,
            connections,
            max_body_bytes: file.max_body_bytes,
            request_timeout,
            database_wait,
            stop_notice,
            stop_timeout: file
                .stop_timeout_seconds
                .map_or(request_timeout, |seconds| {
                    Duration::from_secs(seconds.get())
                }),
            rate_limit: RateLimit {
                requests: file.rate_limit_requests.get(),
                window: Duration::from_secs(file.rate_limit_window_seconds.get()),
            },
            transport,
            signer: file.signer,
            project_signers: file
                .projects
                .into_iter()
                .map(|(name, table)| (name, table.signer))
                .collect(),
            restore_on_enable: file.restore_on_enable,
            oidc: file.oidc,
            ui_refresh: file
                .ui
                .refresh_seconds
                .map_or(DEFAULT_UI_REFRESH, |seconds| {
                    Duration::from_secs(seconds.get())
                }),
            webhooks: file.webhooks.map(|table| Webhooks {
                timeout: Duration::from_secs(table.timeout_seconds.get()),
                attempts: table.attempts.get(),
                first_retry: Duration::from_secs(table.first_retry_seconds.get()),
                keep: Duration::from_secs(table.keep_seconds.get()),
                allow_http: table.allow_http,
            }),
            decision_hooks_allow_http: file.decision_hooks.allow_http,
            plugins: file.plugins,
            publishers: file.publishers,
            require_plugin_signatures: file.require_plugin_signatures,
            plugin_maximum: Maximum {
                memory_bytes: file.plugin_maximum.memory_bytes.map(NonZeroU64::get),
                call_timeout_ms: file.plugin_maximum.call_timeout_ms.map(NonZeroU64::get),
            },
            not_for_production: file.not_for_production,
        })
    }
}

/// Refuses an `[oidc]` table IoF could not sign anyone in with safely. A plain HTTP
/// redirect URL is allowed only on a server that serves plain HTTP, and a plain HTTP issuer
/// only there and on a loopback address, as the demo image has it.
fn check_oidc(oidc: &Oidc, plain_http: bool) -> Result<(), String> {
    if !(oidc.issuer.starts_with("https://") || plain_http && on_loopback(&oidc.issuer)) {
        return Err(format!(
            "the OIDC issuer {} must start with https://, or be http:// on a loopback address \
             on a server that sets insecure_http = true",
            oidc.issuer
        ));
    }
    if !(oidc.redirect_url.starts_with("https://")
        || plain_http && oidc.redirect_url.starts_with("http://"))
    {
        return Err(format!(
            "the OIDC redirect_url {} must start with https://, or http:// on a server that \
             sets insecure_http = true",
            oidc.redirect_url
        ));
    }
    if !oidc.map.is_empty() && oidc.groups_claim.is_none() {
        return Err(
            "[[oidc.map]] needs groups_claim, the ID token claim that lists a person's groups"
                .to_owned(),
        );
    }
    if let Some(name) = oidc
        .map
        .iter()
        .filter_map(|entry| entry.project.as_deref())
        .find(|name| !projects::valid_name(name))
    {
        return Err(format!(
            "an [[oidc.map]] entry: {}",
            projects::Error::BadName(name.to_owned())
        ));
    }
    Ok(())
}

/// Whether `url` is `http` to a loopback address, or to `localhost`, which is one.
fn on_loopback(url: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(url) else {
        return false;
    };
    let host = url.host_str().unwrap_or_default();
    // An IPv6 address is written in brackets.
    let address = host.trim_start_matches('[').trim_end_matches(']');
    url.scheme() == "http"
        && url.username().is_empty()
        && (host.eq_ignore_ascii_case("localhost")
            || address
                .parse::<std::net::IpAddr>()
                .is_ok_and(|address| address.is_loopback()))
}
