//! An unchanged `iof-server`, run as an operator runs it, with a throwaway database,
//! signing key, operator key and connector key. It stops and its files go when dropped.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Stdio;

use p256::ecdsa::SigningKey;
use p256::pkcs8::{EncodePrivateKey, LineEnding};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

/// The key ID the throwaway signing key has. Reports the suite builds say they hold it.
pub const KEY_ID: u64 = 1;

pub struct Server {
    /// Where it serves, as `http://address`.
    pub url: String,
    /// A connector key it issued.
    pub connector_key: String,
    _child: Child,
    _dir: tempfile::TempDir,
}

impl Server {
    /// Starts `binary` on a free local port over plain HTTP and issues a connector key.
    /// The error says what failed, for the person running the suite.
    pub async fn start(binary: &Path) -> Result<Self, String> {
        let dir =
            tempfile::tempdir().map_err(|error| format!("cannot make a directory: {error}"))?;
        let config = write_config(dir.path())?;
        let operator = init(binary, &config).await?;
        let mut child = Command::new(binary)
            .arg("serve")
            .arg(&config)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| format!("cannot run {}: {error}", binary.display()))?;
        let mut stderr = BufReader::new(child.stderr.take().expect("stderr is piped")).lines();
        let first = stderr.next_line().await.ok().flatten().unwrap_or_default();
        let Some(address) = first.strip_prefix("iof-server: serving http://") else {
            return Err(format!("iof-server did not start: {first}"));
        };
        let url = format!("http://{address}");
        // The server logs each request; reading the log keeps the pipe from filling.
        tokio::spawn(async move { while let Ok(Some(_)) = stderr.next_line().await {} });
        let connector_key = issue_connector_key(&url, &operator).await?;
        Ok(Self {
            url,
            connector_key,
            _child: child,
            _dir: dir,
        })
    }
}

/// A configuration for plain HTTP on a free port, signing with a new random key, with a
/// rate limit no test reaches.
fn write_config(dir: &Path) -> Result<std::path::PathBuf, String> {
    let fail = |error: std::io::Error| format!("cannot write the server's files: {error}");
    let key = dir.join("signing.pem");
    std::fs::write(&key, signing_key()?.as_bytes()).map_err(fail)?;
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).map_err(fail)?;
    let config = dir.join("iof.toml");
    let body = format!(
        "listen = \"127.0.0.1:0\"\ndatabase = \"{}\"\nmax_body_bytes = 65536\n\
         request_timeout_seconds = 60\ndatabase_wait_ms = 20000\nrate_limit_requests = 100000\n\
         rate_limit_window_seconds = 60\ninsecure_http = true\n\
         [signer]\nkind = \"file\"\npath = \"{}\"\nkey_id = {KEY_ID}\n",
        dir.join("iof.db").display(),
        key.display()
    );
    std::fs::write(&config, body).map_err(fail)?;
    Ok(config)
}

/// A new P-256 private key in PKCS #8 PEM.
fn signing_key() -> Result<String, String> {
    loop {
        let mut secret = [0u8; 32];
        getrandom::fill(&mut secret).map_err(|error| format!("no random bytes: {error}"))?;
        // A secret of zero or at least the curve order is not a key; draw again.
        if let Ok(key) = SigningKey::from_slice(&secret) {
            return key
                .to_pkcs8_pem(LineEnding::LF)
                .map(|pem| pem.to_string())
                .map_err(|error| format!("cannot write the signing key: {error}"));
        }
    }
}

/// Runs `iof-server init` and returns the operator key it prints.
async fn init(binary: &Path, config: &Path) -> Result<String, String> {
    let output = Command::new(binary)
        .arg("init")
        .arg(config)
        .arg("conformance")
        .output()
        .await
        .map_err(|error| format!("cannot run {}: {error}", binary.display()))?;
    if !output.status.success() {
        return Err(format!(
            "iof-server init failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

async fn issue_connector_key(url: &str, operator: &str) -> Result<String, String> {
    let fail = |error: reqwest::Error| format!("cannot issue a connector key: {error}");
    let response = reqwest::Client::new()
        .post(format!("{url}/v1/keys"))
        .bearer_auth(operator)
        .header("content-type", "application/json")
        .body(r#"{"name": "conformance-connector", "kind": "connector"}"#)
        .send()
        .await
        .map_err(fail)?;
    let status = response.status();
    let body = response.text().await.map_err(fail)?;
    let key = serde_json::from_str::<serde_json::Value>(&body)
        .ok()
        .and_then(|json| json["key"].as_str().map(str::to_owned));
    match key {
        Some(key) if status == 201 => Ok(key),
        _ => Err(format!("cannot issue a connector key: {status} {body}")),
    }
}
