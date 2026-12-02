//! Operator and connector keys (IOF-40, IOF-41, IOF-73, IOF-120).
//!
//! A key is a random token whose prefix names its kind. It is returned once, when it is
//! created, and only its SHA-256 fingerprint is stored. A request presents the token and
//! the kind of key the action needs; anything else is refused.

use sha2::{Digest, Sha256};
use sqlx::SqliteConnection;

/// Who a key belongs to, and so what it may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A person. Every operator action needs this kind.
    Operator,
    /// A connector. It reaches only the check-in call.
    Connector,
}

impl Kind {
    /// The kind's name, as the keys table, the API and the change log spell it.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Kind::Operator => "operator",
            Kind::Connector => "connector",
        }
    }

    fn prefix(self) -> &'static str {
        match self {
            Kind::Operator => "iof_operator_",
            Kind::Connector => "iof_connector_",
        }
    }
}

/// The holder of a key that was accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    pub id: i64,
    pub name: String,
    pub kind: Kind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The key is missing, unknown or revoked. The three are not told apart, so a caller
    /// cannot learn which keys once existed.
    Refused,
    /// The key is valid but of the other kind.
    WrongKind,
    /// A key that is not revoked already has this name.
    NameInUse(String),
    EmptyName,
    /// No key has this ID.
    NotFound(i64),
    Database(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Refused => f.write_str("the key is missing, unknown or revoked"),
            Error::WrongKind => f.write_str("this key is not allowed to do that"),
            Error::NameInUse(name) => write!(f, "a key named \"{name}\" already exists"),
            Error::EmptyName => f.write_str("a key needs a name"),
            Error::NotFound(id) => write!(f, "no key has the ID {id}"),
            Error::Database(message) => write!(f, "database error: {message}"),
        }
    }
}

fn database(error: sqlx::Error) -> Error {
    Error::Database(error.to_string())
}

fn fingerprint(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

/// Creates a key and returns its ID and the token. The token is not stored, so this is
/// the only time anyone sees it. `now` is Unix milliseconds.
pub async fn create(
    connection: &mut SqliteConnection,
    name: &str,
    kind: Kind,
    created_by: &str,
    now: i64,
) -> Result<(i64, String), Error> {
    if name.trim().is_empty() {
        return Err(Error::EmptyName);
    }
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret)
        .map_err(|error| Error::Database(format!("cannot read random bytes: {error}")))?;
    let token = format!("{}{}", kind.prefix(), hex::encode(secret));
    let id = sqlx::query_scalar(
        "INSERT INTO api_keys (name, kind, fingerprint, created_by, created_at) \
         VALUES (?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(name)
    .bind(kind.as_str())
    .bind(fingerprint(&token))
    .bind(created_by)
    .bind(now)
    .fetch_one(connection)
    .await
    .map_err(|error| match error.as_database_error() {
        // The fingerprint is also unique, but two random 256-bit secrets do not collide.
        Some(e) if e.is_unique_violation() => Error::NameInUse(name.to_string()),
        _ => database(error),
    })?;
    Ok((id, token))
}

/// Accepts `token` if it is a live key of kind `needs`.
pub async fn authenticate(
    connection: &mut SqliteConnection,
    token: &str,
    needs: Kind,
) -> Result<Caller, Error> {
    let row: Option<(i64, String, String)> = sqlx::query_as(
        "SELECT id, name, kind FROM api_keys WHERE fingerprint = ? AND revoked_at IS NULL",
    )
    .bind(fingerprint(token))
    .fetch_optional(connection)
    .await
    .map_err(database)?;
    let (id, name, kind) = row.ok_or(Error::Refused)?;
    if kind != needs.as_str() {
        return Err(Error::WrongKind);
    }
    Ok(Caller {
        id,
        name,
        kind: needs,
    })
}

/// Revokes the key with this ID, after which it is refused. Revoking a revoked key
/// changes nothing. `now` is Unix milliseconds.
pub async fn revoke(connection: &mut SqliteConnection, id: i64, now: i64) -> Result<(), Error> {
    let found: Option<i64> = sqlx::query_scalar(
        "UPDATE api_keys SET revoked_at = coalesce(revoked_at, ?) WHERE id = ? RETURNING id",
    )
    .bind(now)
    .bind(id)
    .fetch_optional(connection)
    .await
    .map_err(database)?;
    found.map(|_| ()).ok_or(Error::NotFound(id))
}

/// Creates the first operator key, named `name`, and returns its token. It refuses when
/// a live operator key exists, so it works again only once every operator key is revoked.
pub async fn create_first_operator(
    connection: &mut SqliteConnection,
    name: &str,
    now: i64,
) -> Result<String, String> {
    use sqlx::Connection;

    let mut transaction = connection
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(|error| error.to_string())?;
    let live: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM api_keys WHERE kind = 'operator' AND revoked_at IS NULL",
    )
    .fetch_one(&mut *transaction)
    .await
    .map_err(|error| error.to_string())?;
    if live > 0 {
        return Err("an operator key already exists, so init created none. \
                    An operator creates more keys with the operator API."
            .to_string());
    }
    let (_, token) = create(
        &mut transaction,
        name,
        Kind::Operator,
        "iof-server init",
        now,
    )
    .await
    .map_err(|error| error.to_string())?;
    transaction
        .commit()
        .await
        .map_err(|error| error.to_string())?;
    Ok(token)
}
