//! The signer: it lists the key IDs it holds and signs bytes with one of them.
//! See "Signer" in `design/server.md`.

mod file;
mod service;

use std::collections::BTreeMap;
use std::fmt;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;

use crate::config::SignerConfig;
use file::FileSigner;
pub use service::ServiceSigner;

/// How long the server waits before it first retries a signing service call that can pass.
const FIRST_RETRY_WAIT: Duration = Duration::from_millis(500);

/// What tells one signer from another, which the copies of an install compare.
pub(crate) struct Identity {
    /// `file` or `service`.
    pub kind: &'static str,
    /// A key file's key ID; 0 for a service, which names its keys itself.
    pub key_id: i64,
    /// A key file's public key.
    pub public: Option<Vec<u8>>,
}

/// What the operator API says of a project's signer: a key file and its key ID, or a
/// signing service, which names its keys itself. Never the key or the service's address.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Signing {
    /// `file` or `service`.
    pub kind: &'static str,
    /// A key file's key ID; `None` for a service.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_id: Option<u64>,
}

/// A key file or a signing service, chosen in the configuration.
pub enum Signer {
    File(FileSigner),
    Service(ServiceSigner),
}

impl Signer {
    /// Builds the configured signer. The server does not start when this fails.
    pub fn open(config: &SignerConfig) -> Result<Self, String> {
        match config {
            SignerConfig::File { path, key_id } => FileSigner::open(path, *key_id).map(Self::File),
            SignerConfig::Service {
                url,
                credential_file,
                timeout_ms,
            } => {
                if !url.starts_with("https://") {
                    return Err(format!(
                        "the signing service URL {url} must start with https://, \
                         so the credential and the flag sets are not sent in the clear"
                    ));
                }
                if *timeout_ms == 0 {
                    return Err(
                        "the signing service timeout_ms is 0, so every call would fail; \
                         set it above 0"
                            .to_string(),
                    );
                }
                let credential = Credential::read(credential_file)?;
                ServiceSigner::new(
                    url,
                    credential,
                    Duration::from_millis(*timeout_ms),
                    FIRST_RETRY_WAIT,
                )
                .map(Self::Service)
            }
        }
    }

    /// The IDs of the keys the signer holds.
    pub async fn keys(&self) -> Result<Vec<u64>, String> {
        match self {
            Self::File(signer) => Ok(signer.keys()),
            Self::Service(signer) => signer.keys().await,
        }
    }

    /// The key to sign a device's next flag set with: the newest the signer offers and the
    /// device holds (IOF-135). `held` is the key IDs the device last reported, or `None`
    /// when it has reported none. The key ID goes into the set's protected header, so it is
    /// chosen before the bytes to sign exist.
    pub async fn key_for(&self, held: Option<&[u64]>) -> Result<u64, String> {
        let offered = self.keys().await?;
        choose_key(&offered, held).ok_or_else(|| match held {
            Some(held) => format!(
                "the signer offers keys {offered:?} and the device holds {held:?}, \
                 so no set can be signed for it"
            ),
            None => "the signer offers no keys".to_string(),
        })
    }

    /// The raw 64-byte ECDSA P-256 signature over `bytes`, with SHA-256, by key `key_id`.
    pub async fn sign(&self, key_id: u64, bytes: &[u8]) -> Result<[u8; 64], String> {
        match self {
            Self::File(signer) => signer.sign(key_id, bytes),
            Self::Service(signer) => signer.sign(key_id, bytes).await,
        }
    }
}

/// The public half of the P-256 key in the PEM file at `path`, which is read as the server
/// reads it, as the 65 bytes of an uncompressed point.
pub(crate) fn key_file_point(path: &Path) -> Result<[u8; 65], String> {
    FileSigner::open(path, 0).map(|signer| signer.point())
}

/// The 65 bytes of `key`'s uncompressed point, as a `struct iof_key`'s `point` takes them.
pub(crate) fn uncompressed(key: &p256::ecdsa::VerifyingKey) -> [u8; 65] {
    key.to_encoded_point(false)
        .as_bytes()
        .try_into()
        .expect("an uncompressed P-256 point is 65 bytes")
}

/// What the configuration says of each project's signer, for the operator API: the
/// default project's, whatever it is named now, and each other's by name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Signings {
    pub default: Option<Signing>,
    pub projects: BTreeMap<String, Signing>,
}

impl Signings {
    /// The signer of the project `name`, which `is_default` says is the default one.
    pub fn of(&self, name: &str, is_default: bool) -> Option<&Signing> {
        if is_default {
            self.default.as_ref()
        } else {
            self.projects.get(name)
        }
    }
}

/// What labels the default project's signer where copies compare theirs: the `[signer]`
/// table, which no project's name can be.
pub(crate) const DEFAULT_SIGNER: &str = "[signer]";

/// Each project's signer: the default project's, whatever it is named now, and each other
/// project's by the name its `[projects.<name>.signer]` table gives. No two projects share
/// a key, so a key of one can't sign a set a device of another accepts (IOF-190).
pub struct Signers {
    default: Signer,
    projects: BTreeMap<String, Signer>,
}

impl Signers {
    /// `default` signs the default project's sets.
    pub fn new(default: Signer) -> Self {
        Self {
            default,
            projects: BTreeMap::new(),
        }
    }

    fn all(&self) -> impl Iterator<Item = (&str, &Signer)> {
        std::iter::once((DEFAULT_SIGNER, &self.default)).chain(
            self.projects
                .iter()
                .map(|(project, signer)| (project.as_str(), signer)),
        )
    }

    /// Gives `project` its signer, refusing a key file or a signing service URL another
    /// project already has. What a signing service signs with is its own: IoF can tell two
    /// projects apart only by the URL, so each project needs a service, or a path of one,
    /// that holds its own key.
    pub fn add(&mut self, project: &str, signer: Signer) -> Result<(), String> {
        let shared = self.all().find(|(_, other)| match (&signer, *other) {
            (Signer::File(new), Signer::File(held)) => new.same_key(held),
            (Signer::Service(new), Signer::Service(held)) => new.url() == held.url(),
            _ => false,
        });
        if let Some((other, _)) = shared {
            let other = if other == DEFAULT_SIGNER {
                "the default project".to_owned()
            } else {
                format!("the project \"{other}\"")
            };
            return Err(format!(
                "{other} and the project \"{project}\" have the same signing key: each \
                 project needs its own"
            ));
        }
        self.projects.insert(project.to_owned(), signer);
        Ok(())
    }

    /// Each project's signer, as the copies of an install compare them.
    pub(crate) fn identities(&self) -> Vec<(String, Identity)> {
        self.all()
            .map(|(project, signer)| {
                let identity = match signer {
                    Signer::File(signer) => Identity {
                        kind: "file",
                        key_id: i64::try_from(signer.keys()[0]).unwrap_or(i64::MAX),
                        public: Some(signer.public_key()),
                    },
                    Signer::Service(_) => Identity {
                        kind: "service",
                        key_id: 0,
                        public: None,
                    },
                };
                (project.to_owned(), identity)
            })
            .collect()
    }

    /// What the operator API says of each project's signer.
    pub fn signing(&self) -> Signings {
        let signing = |signer: &Signer| match signer {
            Signer::File(signer) => Signing {
                kind: "file",
                key_id: signer.keys().first().copied(),
            },
            Signer::Service(_) => Signing {
                kind: "service",
                key_id: None,
            },
        };
        Signings {
            default: Some(signing(&self.default)),
            projects: self
                .projects
                .iter()
                .map(|(project, signer)| (project.clone(), signing(signer)))
                .collect(),
        }
    }

    /// Whether the configuration has a `[projects.<name>.signer]` table.
    pub fn names(&self, project: &str) -> bool {
        self.projects.contains_key(project)
    }

    /// The signer of the project `name`, which `is_default` says is the default one, or
    /// `None` when none is configured for it.
    pub fn of(&self, name: &str, is_default: bool) -> Option<&Signer> {
        if is_default {
            Some(&self.default)
        } else {
            self.projects.get(name)
        }
    }
}

/// Picks the key to sign a device's flag set with (IOF-135).
///
/// `offered` is what the signer lists. `held` is what the device last reported holding,
/// or `None` for a device that has not reported its keys. A higher ID is a newer key.
/// The result is the newest key in both, or `None` when they share none, so no set can be
/// signed that the device would accept.
pub fn choose_key(offered: &[u64], held: Option<&[u64]>) -> Option<u64> {
    offered
        .iter()
        .copied()
        .filter(|id| held.is_none_or(|held| held.contains(id)))
        .max()
}

/// The bearer credential IoF sends a signing service. Whoever holds it can have the
/// service sign anything, so it is read only from a file others cannot read, and its
/// `Debug` does not print it.
pub struct Credential(String);

impl Credential {
    /// Reads the credential from `path`, without the line end a text editor leaves.
    pub fn read(path: &Path) -> Result<Self, String> {
        Self::read_named("credential file", path)
    }

    /// Reads a secret from `path` as `read` does, naming the file `what` in errors.
    pub fn read_named(what: &str, path: &Path) -> Result<Self, String> {
        let text = read_private_file(what, path)?;
        Ok(Self(text.trim_end_matches(['\r', '\n']).to_string()))
    }

    pub(crate) fn secret(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Credential {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("[redacted]")
    }
}

/// Permission bits that let the group or anyone else read a file.
const READABLE_BY_OTHERS: u32 = 0o044;

/// Reads a file that holds a secret, the `what` named in errors. A file others than its
/// owner can read is refused, since anyone who reads it can sign flag sets.
fn read_private_file(what: &str, path: &Path) -> Result<String, String> {
    let unreadable =
        |error: std::io::Error| format!("cannot read the {what} {}: {error}", path.display());
    // The permissions are read from the open file, so they are those of the file read.
    let mut file = std::fs::File::open(path).map_err(unreadable)?;
    let mode = file.metadata().map_err(unreadable)?.permissions().mode();
    if mode & READABLE_BY_OTHERS != 0 {
        return Err(format!(
            "the {what} {} can be read by others than its owner; run chmod 600 on it",
            path.display()
        ));
    }
    let mut text = String::new();
    file.read_to_string(&mut text).map_err(unreadable)?;
    Ok(text)
}
