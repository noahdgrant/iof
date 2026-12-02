//! The server's configuration file, in TOML.
//!
//! Every key the design names is read here as its feature arrives. A value whose wrong
//! default would be unsafe has no default, so a file without it is refused.

use std::path::{Path, PathBuf};

use serde::Deserialize;

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Path of the SQLite file. It is created when it does not exist.
    pub database: PathBuf,
    /// The largest request body the server accepts. The operator sets it; there is no default.
    pub max_body_bytes: u64,
    /// What signs flag sets. The operator chooses; there is no default.
    pub signer: SignerConfig,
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

impl Config {
    /// Reads and checks the file at `path`. The error is a sentence for the operator.
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        toml::from_str(&text)
            .map_err(|error| format!("{} is not a valid configuration: {error}", path.display()))
    }
}
