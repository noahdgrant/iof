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
