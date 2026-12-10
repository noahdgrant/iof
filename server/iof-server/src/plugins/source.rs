//! Getting a component from where it is published, and checking what its publisher signed
//! (IOF-302, IOF-304). See `design/plugin-sources.md`.
//!
//! Nothing here parses or compiles a component. A refusal names where the component came
//! from and one reason, and never quotes what was downloaded.

use std::error::Error as _;
use std::io::ErrorKind;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use minisign_verify::{PublicKey, Signature};
use reqwest::{Certificate, Client, StatusCode, Url};
use semver::Version;
use sha2::{Digest, Sha256};

use super::forge::{Forge, Release, ReleaseSource};
use super::github::Github;

/// How many times a download that can pass is tried.
const ATTEMPTS: u32 = 3;

/// IoF's own publisher key, the base64 line of its `minisign.pub`. The file is empty until
/// the owner has made the key pair, and then no publisher is trusted from the start.
const IOF_KEY: &str = include_str!("../../iof-publisher.pub");

/// The name IoF's own publisher has, which no other may take.
pub const IOF: &str = "iof";

/// How sources are read.
#[derive(Debug, Clone)]
pub struct Settings {
    /// The most bytes read of a component or of a file beside it: `max_body_bytes`.
    pub max_bytes: Option<usize>,
    /// The server's request timeout, which a whole download stays under.
    pub request_timeout: Option<Duration>,
    /// The wait before a download is tried again; each later wait doubles it.
    pub first_wait: Duration,
    /// Certificate authorities in DER to trust beside the machine's.
    pub roots: Vec<Vec<u8>>,
    /// IoF's publisher key, or none.
    pub iof_key: Option<String>,
    /// Where a repository's releases are listed.
    pub forge: Arc<dyn Forge>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            max_bytes: None,
            request_timeout: None,
            first_wait: Duration::from_millis(500),
            roots: Vec::new(),
            iof_key: key_in(IOF_KEY),
            forge: Arc::new(Github::default()),
        }
    }
}

/// The key in a `minisign.pub` file: its first line that is not a comment.
pub fn key_in(file: &str) -> Option<String> {
    file.lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with("untrusted comment:"))
        .map(str::to_owned)
}

/// The bytes of a publisher's key, or `None` when `key` is not a minisign public key.
fn key_bytes(key: &str) -> Option<[u8; 32]> {
    let bytes = BASE64.decode(key).ok()?;
    if bytes.len() != 42 || bytes[..2] != *b"Ed" {
        return None;
    }
    bytes[10..].try_into().ok()
}

/// The fingerprint of a publisher's key: the SHA-256 of its 32 key bytes in hex.
pub fn fingerprint(key: &str) -> Option<String> {
    key_bytes(key).map(|bytes| hex::encode(Sha256::digest(bytes)))
}

/// What a publisher signed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signed {
    pub name: String,
    pub version: String,
    /// The key that signed, as it is trusted.
    pub key: String,
    /// The whole `.minisig` file.
    pub signature: String,
}

/// The key ID a signature names, as minisign prints one.
fn key_id(signature: &str) -> Option<String> {
    let line = signature.lines().nth(1)?;
    let bytes = BASE64.decode(line.trim()).ok()?;
    let id: [u8; 8] = bytes.get(2..10)?.try_into().ok()?;
    Some(format!("{:016X}", u64::from_le_bytes(id)))
}

/// Checks `signature` over `component` against the trusted `keys`. The error is the reason.
pub fn verify(component: &[u8], signature: &str, keys: &[String]) -> Result<Signed, String> {
    let bad = |why: &str| format!("bad signature: {why}");
    let decoded = Signature::decode(signature).map_err(|_| bad("it is not a minisign one"))?;
    let id = key_id(signature).ok_or_else(|| bad("it is not a minisign one"))?;
    let mut tried = false;
    for key in keys {
        let Ok(public) = PublicKey::from_base64(key) else {
            continue;
        };
        // Only a prehashed signature passes, the one current minisign makes.
        match public.verify(component, &decoded, false) {
            Ok(()) => {
                let (name, version) = comment(decoded.trusted_comment()).ok_or_else(|| {
                    bad("its trusted comment is not \"iof-plugin name:<name> version:<version>\"")
                })?;
                return Ok(Signed {
                    name,
                    version,
                    key: key.clone(),
                    signature: signature.to_owned(),
                });
            }
            Err(minisign_verify::Error::UnexpectedKeyId) => {}
            Err(_) => tried = true,
        }
    }
    Err(if tried {
        bad("it does not match the component")
    } else {
        format!("untrusted key: it is signed with the key ID {id}, which no trusted publisher has")
    })
}

/// The name and version a trusted comment states.
fn comment(comment: &str) -> Option<(String, String)> {
    let (name, version) = comment
        .strip_prefix("iof-plugin name:")?
        .split_once(" version:")?;
    Version::parse(version).ok()?;
    Some((name.to_owned(), version.to_owned()))
}

/// A component as it was downloaded, matching its checksum.
#[derive(Debug)]
pub struct Downloaded {
    pub component: Vec<u8>,
    pub signature: String,
    /// The version of the release it came from, which its signature has to state.
    pub version: Option<String>,
}

pub(super) enum Failure {
    /// The server says there is no such file.
    Missing,
    Unreachable(String),
}

/// Where a component and the two files beside it are, and what to say of one that is not
/// there.
struct Files {
    component: String,
    checksum: String,
    signature: String,
}

const NO_COMPONENT: &str = "unreachable: the server has no such file";
const NO_CHECKSUM: &str = "missing checksum: there is no .sha256 file beside it";
const NO_SIGNATURE: &str = "missing signature: there is no .minisig file beside it";

/// The files of a component published at `url`.
fn beside(url: &str) -> Result<Files, String> {
    let url = Url::parse(url).map_err(|_| "unreachable: it is not a URL".to_owned())?;
    let with = |ending: &str| {
        let mut beside = url.clone();
        beside.set_path(&format!("{}{ending}", url.path()));
        beside.into()
    };
    Ok(Files {
        checksum: with(".sha256"),
        signature: with(".minisig"),
        component: url.into(),
    })
}

/// Holds `work` under the request's own limit, so that the refusal still reaches the caller.
async fn bounded<T>(
    settings: &Settings,
    work: impl Future<Output = Result<T, String>>,
) -> Result<T, String> {
    match settings.request_timeout {
        Some(limit) => tokio::time::timeout(limit.mul_f64(0.8), work)
            .await
            .unwrap_or_else(|_| Err("unreachable: the download took too long".to_owned())),
        None => work.await,
    }
}

/// Downloads the component of `source`, an `https` URL or a repository's release, with its
/// checksum and signature, and holds it to the checksum, and to `sha256` when given. The
/// error is the reason.
pub async fn download(
    settings: &Settings,
    source: &str,
    sha256: Option<&str>,
) -> Result<Downloaded, String> {
    bounded(settings, async {
        match ReleaseSource::parse(source) {
            Some(release) => {
                let mut release = release?;
                let releases = releases(settings, &release).await?;
                let found = releases
                    .iter()
                    .find(|found| found.version() == release.version)
                    .ok_or_else(|| {
                        format!(
                            "unreachable: the repository has no release {}",
                            release.version
                        )
                    })?;
                let plugin = release.plugin_in(found, None)?;
                released(settings, found, &plugin, sha256).await
            }
            None => fetched(settings, beside(source)?, sha256).await,
        }
    })
    .await
}

/// Downloads the newest version `source`'s repository has, when it is higher than
/// `installed`, and returns it with the source that names it. `declared` picks the plugin
/// out of a release with several, when the source names none.
pub async fn newest(
    settings: &Settings,
    source: &str,
    declared: &str,
    installed: &str,
) -> Result<(String, Downloaded), String> {
    bounded(settings, async {
        let mut wanted = ReleaseSource::parse(source).ok_or_else(|| {
            "it has no versions: only a plugin installed from a repository's release is updated"
                .to_owned()
        })??;
        let releases = releases(settings, &wanted)
            .await
            .map_err(|why| format!("{source}: {why}"))?;
        let (version, found) = releases
            .iter()
            .filter_map(|found| Some((Version::parse(found.version()).ok()?, found)))
            .max_by(|(one, _), (other, _)| one.cmp_precedence(other))
            .ok_or_else(|| "unreachable: the repository has no release".to_owned())?;
        let held = Version::parse(installed)
            .map_err(|_| format!("the installed version {installed} cannot be compared"))?;
        if !version.cmp_precedence(&held).is_gt() {
            return Err(format!(
                "there is no newer version: it is at {installed}, and the newest release is \
                 {version}"
            ));
        }
        wanted.version = found.version().to_owned();
        // A refusal of the newer release names it, as a refusal of an install does.
        let newer = wanted.written();
        let named = |why: String| format!("{newer}: {why}");
        let plugin = wanted.plugin_in(found, Some(declared)).map_err(named)?;
        let downloaded = released(settings, found, &plugin, None)
            .await
            .map_err(named)?;
        Ok((wanted.written(), downloaded))
    })
    .await
}

async fn releases(settings: &Settings, source: &ReleaseSource) -> Result<Vec<Release>, String> {
    settings.forge.releases(settings, &source.repository).await
}

/// Downloads `plugin` from a release, which has to hold all three of its files.
async fn released(
    settings: &Settings,
    release: &Release,
    plugin: &str,
    sha256: Option<&str>,
) -> Result<Downloaded, String> {
    let version = release.version();
    let name = format!("iof-plugin-{plugin}-{version}.wasm");
    let asset = |ending: &str, reason: &str| {
        let wanted = format!("{name}{ending}");
        release
            .assets
            .iter()
            .find(|asset| asset.name == wanted)
            .map(|asset| asset.url.clone())
            .ok_or_else(|| format!("{reason}: the release has no asset {wanted}"))
    };
    let files = Files {
        component: asset("", "unreachable")?,
        checksum: asset(".sha256", "missing checksum")?,
        signature: asset(".minisig", "missing signature")?,
    };
    let mut downloaded = fetched(settings, files, sha256).await?;
    downloaded.version = Some(version.to_owned());
    Ok(downloaded)
}

/// A client that speaks only https, redirects included.
pub(super) fn client(settings: &Settings) -> Result<Client, String> {
    let roots = settings
        .roots
        .iter()
        .map(|der| Certificate::from_der(der))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("unreachable: a certificate root: {error}"))?;
    Client::builder()
        .https_only(true)
        .tls_certs_merge(roots)
        // A forge may refuse a request that names no client.
        .user_agent("iof-server")
        .build()
        .map_err(|error| format!("unreachable: {error}"))
}

/// An address that may be downloaded from.
fn address(url: &str) -> Result<Url, String> {
    let url = Url::parse(url).map_err(|_| "unreachable: it is not a URL".to_owned())?;
    if url.scheme() != "https" {
        return Err("unreachable: only an https URL is downloaded".to_owned());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("unreachable: a URL with a user or password is not downloaded".to_owned());
    }
    Ok(url)
}

async fn fetched(
    settings: &Settings,
    files: Files,
    sha256: Option<&str>,
) -> Result<Downloaded, String> {
    let client = client(settings)?;
    let read = async |url: &str, missing: &str| {
        get(settings, &client, address(url)?)
            .await
            .map_err(|failure| match failure {
                Failure::Missing => missing.to_owned(),
                Failure::Unreachable(why) => format!("unreachable: {why}"),
            })
    };
    let component = read(&files.component, NO_COMPONENT).await?;
    let sums = read(&files.checksum, NO_CHECKSUM).await?;
    let actual = hex::encode(Sha256::digest(&component));
    let listed = String::from_utf8_lossy(&sums);
    let listed = listed.split_whitespace().next().unwrap_or_default();
    check_sum(&actual, listed)?;
    if let Some(wanted) = sha256 {
        check_sum(&actual, wanted)?;
    }
    let signature = read(&files.signature, NO_SIGNATURE).await?;
    let signature = String::from_utf8(signature)
        .map_err(|_| "bad signature: it is not a minisign one".to_owned())?;
    Ok(Downloaded {
        component,
        signature,
        version: None,
    })
}

pub fn check_sum(actual: &str, wanted: &str) -> Result<(), String> {
    if actual.eq_ignore_ascii_case(wanted) {
        Ok(())
    } else {
        Err(format!(
            "checksum mismatch: the component's sha256 is {actual}"
        ))
    }
}

/// Whether a request that failed is known to be able to pass: no connection, no answer in
/// time, or a connection lost before the answer was whole.
fn passes(error: &reqwest::Error) -> bool {
    error.is_connect()
        || error.is_timeout()
        || std::iter::successors(error.source(), |cause| (*cause).source()).any(|cause| {
            let incomplete = cause
                .downcast_ref::<hyper::Error>()
                .is_some_and(hyper::Error::is_incomplete_message);
            let lost = cause.downcast_ref::<std::io::Error>().is_some_and(|cause| {
                matches!(
                    cause.kind(),
                    ErrorKind::UnexpectedEof
                        | ErrorKind::ConnectionReset
                        | ErrorKind::ConnectionAborted
                        | ErrorKind::BrokenPipe
                )
            });
            incomplete || lost
        })
}

/// Reads one file, trying again after a failure that can pass.
pub(super) async fn get(
    settings: &Settings,
    client: &Client,
    url: Url,
) -> Result<Vec<u8>, Failure> {
    let mut wait = settings.first_wait;
    let mut attempt = 1;
    loop {
        let (why, transient) = match once(settings, client, url.clone()).await {
            Ok(read) => return Ok(read),
            Err(Attempt::Final(failure)) => return Err(failure),
            Err(Attempt::Transient(why)) => (why, attempt < ATTEMPTS),
        };
        eprintln!(
            "iof-server: cannot download from {}: {why}; {}",
            url.host_str().unwrap_or_default(),
            if transient { "retrying" } else { "given up" }
        );
        if !transient {
            return Err(Failure::Unreachable(why));
        }
        tokio::time::sleep(wait).await;
        wait = wait.saturating_mul(2);
        attempt += 1;
    }
}

enum Attempt {
    Transient(String),
    Final(Failure),
}

async fn once(settings: &Settings, client: &Client, url: Url) -> Result<Vec<u8>, Attempt> {
    let failed = |error: reqwest::Error| {
        let transient = passes(&error);
        let why = error.without_url().to_string();
        if transient {
            Attempt::Transient(why)
        } else {
            Attempt::Final(Failure::Unreachable(why))
        }
    };
    let mut response = client.get(url).send().await.map_err(failed)?;
    let status = response.status();
    // A forge says it limits the rate with a 403 too, which this header tells apart.
    let limited = status == StatusCode::FORBIDDEN
        && (response.headers().contains_key("retry-after")
            || response
                .headers()
                .get("x-ratelimit-remaining")
                .is_some_and(|left| left == "0"));
    if status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS || limited {
        return Err(Attempt::Transient(format!("it answered {status}")));
    }
    if status == StatusCode::NOT_FOUND {
        return Err(Attempt::Final(Failure::Missing));
    }
    if !status.is_success() {
        return Err(Attempt::Final(Failure::Unreachable(format!(
            "it answered {status}"
        ))));
    }
    let mut read = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(failed)? {
        if settings
            .max_bytes
            .is_some_and(|most| read.len() + chunk.len() > most)
        {
            return Err(Attempt::Final(Failure::Unreachable(
                "the file is larger than the server's max_body_bytes".to_owned(),
            )));
        }
        read.extend_from_slice(&chunk);
    }
    Ok(read)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_the_first_line_of_a_minisign_pub_that_is_not_a_comment() {
        let file = "untrusted comment: minisign public key E7620F1842B4E81F\n\
                    RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3\n";

        assert_eq!(
            key_in(file).as_deref(),
            Some("RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3")
        );
        assert_eq!(key_in(""), None);
    }

    #[test]
    fn the_committed_iof_key_is_empty_or_a_minisign_key() {
        if let Some(key) = key_in(IOF_KEY) {
            assert!(
                fingerprint(&key).is_some(),
                "{key} is not a minisign public key"
            );
        } else {
            assert_eq!(IOF_KEY.trim(), "");
        }
    }
}
