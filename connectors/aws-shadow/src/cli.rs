//! What the connector's programs share on their command lines: the broker's address, the
//! shadow and the TLS files.

use std::path::PathBuf;

use clap::{ArgGroup, Args};

use crate::shadow::Shadow;
use crate::tls::Tls;

/// `HOST:PORT`.
pub fn address(text: &str) -> Result<(String, u16), String> {
    text.rsplit_once(':')
        .filter(|(host, _)| !host.is_empty())
        .and_then(|(host, port)| Some((host.to_owned(), port.parse().ok()?)))
        .ok_or_else(|| format!("{text:?} is not HOST:PORT"))
}

/// Which shadow: exactly one of the two.
#[derive(Args, Debug)]
#[command(group(ArgGroup::new("shadow").required(true).args(["classic_shadow", "shadow_name"])))]
pub struct ShadowArgs {
    /// Each thing's classic shadow, which has no name
    #[arg(long)]
    classic_shadow: bool,
    /// Each thing's shadow of this name
    #[arg(long, value_name = "NAME", value_parser = Shadow::named)]
    shadow_name: Option<Shadow>,
}

impl ShadowArgs {
    pub fn shadow(&self) -> Shadow {
        self.shadow_name.clone().unwrap_or(Shadow::Classic)
    }
}

/// Mutual TLS: all three files or none.
#[derive(Args, Debug)]
pub struct TlsArgs {
    /// The CA certificate that signed the broker's, a PEM file; with --cert-file and --key-file
    #[arg(long, value_name = "FILE", requires_all = ["cert_file", "key_file"])]
    ca_file: Option<PathBuf>,
    /// The connector's certificate, a PEM file
    #[arg(long, value_name = "FILE", requires_all = ["ca_file", "key_file"])]
    cert_file: Option<PathBuf>,
    /// The connector's private key, a PEM file
    #[arg(long, value_name = "FILE", requires_all = ["ca_file", "cert_file"])]
    key_file: Option<PathBuf>,
}

impl TlsArgs {
    /// The TLS files, read, or `None` without them.
    pub fn tls(&self) -> Result<Option<Tls>, String> {
        match (&self.ca_file, &self.cert_file, &self.key_file) {
            (Some(ca), Some(cert), Some(key)) => Tls::from_files(ca, cert, key).map(Some),
            _ => Ok(None),
        }
    }
}
