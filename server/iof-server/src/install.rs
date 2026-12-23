//! The configuration file and signing key of a new install, which `iof-server configure`
//! writes (IOF-39, IOF-56). See "A new install" in `design/server.md`.
//!
//! It overwrites nothing: run again with the same values, it finds both files as it would
//! write them and changes nothing. It never runs by itself, since a key made without the
//! operator knowing could be lost with a volume, and then no device accepts a new set
//! until it runs firmware that trusts another key.

use std::fs::OpenOptions;
use std::io::Write;
use std::net::SocketAddr;
use std::num::NonZeroU64;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use p256::pkcs8::{EncodePrivateKey, LineEnding};

use crate::config::Transport;
use crate::signer;

/// The permission bits of the key file: only its owner reads it, as the server requires.
const KEY_MODE: u32 = 0o600;
/// The permission bits of the configuration: it holds no secret, but nobody beyond the
/// owner and the server's group needs it.
const CONFIG_MODE: u32 = 0o640;

/// Where the install keeps its state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Database {
    /// A SQLite file.
    Sqlite(PathBuf),
    /// PostgreSQL, whose URL is in this file, with how many connections a copy holds for
    /// requests, at least 2, and how long one told to stop still accepts them. The operator
    /// sets both.
    Postgres {
        url_file: PathBuf,
        connections: u32,
        stop_notice_seconds: u64,
    },
}

/// Every value the configuration of a new install needs. None has a default: each depends
/// on the fleet, and a wrong one would be unsafe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub listen: SocketAddr,
    pub database: Database,
    pub transport: Transport,
    pub max_body_bytes: u64,
    pub request_timeout_seconds: NonZeroU64,
    pub database_wait_ms: NonZeroU64,
    pub rate_limit_requests: NonZeroU64,
    pub rate_limit_window_seconds: NonZeroU64,
    /// The file the private key goes in.
    pub signing_key: PathBuf,
    /// The ID the firmware knows the key by.
    pub key_id: u64,
}

/// What `write` did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// `false` when both files were already as they would be written.
    pub changed: bool,
    /// The key's public half: the 65 bytes of an uncompressed P-256 point.
    pub point: [u8; 65],
}

/// Writes the configuration at `config` and a new P-256 key at `settings.signing_key`.
/// Every path the configuration names is made absolute first, so the server finds it
/// from any directory.
///
/// When the configuration is there as it would be written, and the key beside it, it
/// changes nothing. Any other file already at either path is refused, and nothing is
/// written.
pub fn write(config: &Path, settings: &Settings) -> Result<Written, String> {
    let settings = absolute(settings)?;
    let text = render(&settings)?;
    let key = &settings.signing_key;
    match (config.exists(), key.exists()) {
        (false, false) => {}
        (true, true)
            if std::fs::read_to_string(config)
                .map_err(|error| format!("cannot read {}: {error}", config.display()))?
                == text =>
        {
            return Ok(Written {
                changed: false,
                point: signer::key_file_point(key)?,
            });
        }
        (true, true) => {
            return Err(format!(
                "{} holds other values than these flags: changed nothing. To write a new \
                 install, move it and {} away first",
                config.display(),
                key.display()
            ));
        }
        (true, false) | (false, true) => {
            let (there, missing) = if config.exists() {
                (config, key.as_path())
            } else {
                (key.as_path(), config)
            };
            return Err(format!(
                "{} is there and {} is not: changed nothing. To write a new install, move \
                 {} away first",
                there.display(),
                missing.display(),
                there.display()
            ));
        }
    }
    let secret = new_secret()?;
    let pem = secret
        .to_pkcs8_pem(LineEnding::LF)
        .map_err(|error| format!("cannot encode the signing key: {error}"))?;
    create(key, KEY_MODE, pem.as_bytes())?;
    if let Err(error) = create(config, CONFIG_MODE, text.as_bytes()) {
        // Nothing is left half written: a key no configuration names would be refused
        // the next time.
        let _ = std::fs::remove_file(key);
        return Err(error);
    }
    Ok(Written {
        changed: true,
        point: uncompressed(&secret.public_key()),
    })
}

/// The public key as C source a firmware developer adds: the point's 65 bytes and the
/// `struct iof_key` of `iof/key.h` that holds them with the key ID.
pub fn c_source(key_id: u64, point: &[u8; 65]) -> String {
    let mut text = format!(
        "/* The signing key's public half, for the firmware: a struct iof_key of iof/key.h. */\n\
         static const uint8_t iof_signing_key_{key_id}[65] = {{\n"
    );
    for line in point.chunks(13) {
        let bytes: Vec<String> = line.iter().map(|byte| format!("0x{byte:02x},")).collect();
        text.push_str(&format!("    {}\n", bytes.join(" ")));
    }
    text.push_str(&format!(
        "}};\nstatic const struct iof_key iof_key_{key_id} = \
         {{.id = {key_id}u, .point = iof_signing_key_{key_id}}};\n"
    ));
    text
}

fn absolute(settings: &Settings) -> Result<Settings, String> {
    let made = |path: &Path| {
        std::path::absolute(path)
            .map_err(|error| format!("cannot make {} absolute: {error}", path.display()))
    };
    let mut settings = settings.clone();
    settings.database = match &settings.database {
        Database::Sqlite(path) => Database::Sqlite(made(path)?),
        Database::Postgres {
            url_file,
            connections,
            stop_notice_seconds,
        } => Database::Postgres {
            url_file: made(url_file)?,
            connections: *connections,
            stop_notice_seconds: *stop_notice_seconds,
        },
    };
    if let Transport::Https { cert, key } = &settings.transport {
        settings.transport = Transport::Https {
            cert: made(cert)?,
            key: made(key)?,
        };
    }
    settings.signing_key = made(&settings.signing_key)?;
    Ok(settings)
}

/// The configuration file, with the keys `crate::config` reads.
fn render(settings: &Settings) -> Result<String, String> {
    let quoted = |path: &Path| {
        path.to_str()
            .map(|text| toml::Value::String(text.to_owned()).to_string())
            .ok_or_else(|| format!("the path {} is not UTF-8", path.display()))
    };
    let mut text = format!(
        "listen = \"{}\"\nmax_body_bytes = {}\nrequest_timeout_seconds = {}\n\
         database_wait_ms = {}\nrate_limit_requests = {}\nrate_limit_window_seconds = {}\n",
        settings.listen,
        settings.max_body_bytes,
        settings.request_timeout_seconds,
        settings.database_wait_ms,
        settings.rate_limit_requests,
        settings.rate_limit_window_seconds,
    );
    match &settings.transport {
        Transport::Https { cert, key } => {
            text.push_str(&format!(
                "tls_cert = {}\ntls_key = {}\n",
                quoted(cert)?,
                quoted(key)?
            ));
        }
        Transport::Http => text.push_str("insecure_http = true\n"),
    }
    if let Database::Sqlite(path) = &settings.database {
        text.push_str(&format!("database = {}\n", quoted(path)?));
    }
    text.push_str(&format!(
        "\n[signer]\nkind = \"file\"\npath = {}\nkey_id = {}\n",
        quoted(&settings.signing_key)?,
        settings.key_id
    ));
    if let Database::Postgres {
        url_file,
        connections,
        stop_notice_seconds,
    } = &settings.database
    {
        text.push_str(&format!(
            "\n[postgres]\nurl_file = {}\nconnections = {connections}\n\
             stop_notice_seconds = {stop_notice_seconds}\n",
            quoted(url_file)?
        ));
    }
    Ok(text)
}

/// A new private key from the system's random source.
fn new_secret() -> Result<p256::SecretKey, String> {
    loop {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes)
            .map_err(|error| format!("cannot read random bytes for the signing key: {error}"))?;
        // A scalar of zero or past the group order is not a key; draw again.
        if let Ok(secret) = p256::SecretKey::from_slice(&bytes) {
            return Ok(secret);
        }
    }
}

fn uncompressed(public: &p256::PublicKey) -> [u8; 65] {
    signer::uncompressed(&p256::ecdsa::VerifyingKey::from(public))
}

/// Creates `path` with permission bits `mode`, failing if anything is already there.
fn create(path: &Path, mode: u32, bytes: &[u8]) -> Result<(), String> {
    let failed = |error: std::io::Error| format!("cannot write {}: {error}", path.display());
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(path)
        .map_err(failed)?;
    if let Err(error) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        // A file cut short would be refused the next time: take it away.
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(failed(error));
    }
    Ok(())
}
