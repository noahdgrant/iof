//! The server's configuration file, in TOML.
//!
//! Every key the design names is read here as its feature arrives. A value whose wrong
//! default would be unsafe has no default, so a file without it is refused.

use std::net::SocketAddr;
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;

#[derive(Debug, PartialEq, Eq)]
pub struct Config {
    /// The address and port the server listens on.
    pub listen: SocketAddr,
    /// Path of the SQLite file. It is created when it does not exist.
    pub database: PathBuf,
    /// The largest request body the server accepts. The operator sets it; there is no default.
    pub max_body_bytes: usize,
    /// How long the server waits for a request's headers, and for a route to answer,
    /// before it gives up on the request. The operator sets it; there is no default.
    pub request_timeout: Duration,
    /// How many requests the server answers in each window from each peer (an IPv4
    /// address or an IPv6 /64).
    /// The operator sets it; there is no default.
    pub rate_limit: RateLimit,
    /// HTTPS, or plain HTTP when the operator switched it on.
    pub transport: Transport,
    /// What signs flag sets. The operator chooses; there is no default.
    pub signer: SignerConfig,
    /// Lifting a kill keeps the flag's settings when `true`. By default it deletes them,
    /// so the flag stays off until an operator sets it again (IOF-71, IOF-72).
    pub restore_on_lift: bool,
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
#[derive(Debug, PartialEq, Eq)]
pub enum Transport {
    /// HTTPS with the operator's certificate chain and private key, both PEM files.
    Https { cert: PathBuf, key: PathBuf },
    /// Plain HTTP, served only when the file sets `insecure_http = true`.
    Http,
}

/// The file as written, before the TLS keys are checked against each other.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    listen: SocketAddr,
    database: PathBuf,
    max_body_bytes: usize,
    request_timeout_seconds: NonZeroU64,
    rate_limit_requests: NonZeroU64,
    rate_limit_window_seconds: NonZeroU64,
    tls_cert: Option<PathBuf>,
    tls_key: Option<PathBuf>,
    #[serde(default)]
    insecure_http: bool,
    #[serde(default)]
    restore_on_lift: bool,
    signer: SignerConfig,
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
        Ok(Self {
            listen: file.listen,
            database: file.database,
            max_body_bytes: file.max_body_bytes,
            request_timeout: Duration::from_secs(file.request_timeout_seconds.get()),
            rate_limit: RateLimit {
                requests: file.rate_limit_requests.get(),
                window: Duration::from_secs(file.rate_limit_window_seconds.get()),
            },
            transport,
            signer: file.signer,
            restore_on_lift: file.restore_on_lift,
        })
    }
}
