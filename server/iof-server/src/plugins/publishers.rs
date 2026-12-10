//! The publishers an install admin trusts (IOF-309). See `design/plugin-sources/v1.md`.

use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::AnyConnection;

use super::source::{IOF, Settings, fingerprint};
use super::{Actor, Error, database, log_install, shown};
use crate::database::Bit;
use crate::projects;

/// A publisher whose signature a plugin may carry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Publisher {
    pub name: String,
    /// The base64 line of its `minisign.pub`.
    pub key: String,
    pub fingerprint: String,
    /// IoF's own, which is neither removed nor replaced.
    pub built_in: bool,
}

/// A `[[publishers]]` entry of the configuration file.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub name: String,
    pub key: String,
    pub fingerprint: String,
}

/// Every trusted publisher, IoF's own first and then by name.
pub async fn list(
    connection: &mut AnyConnection,
    settings: &Settings,
) -> Result<Vec<Publisher>, Error> {
    let mut listed: Vec<Publisher> = settings
        .iof_key
        .iter()
        .filter_map(|key| {
            Some(Publisher {
                name: IOF.to_owned(),
                key: key.clone(),
                fingerprint: fingerprint(key)?,
                built_in: true,
            })
        })
        .collect();
    let added: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT name, key, fingerprint FROM publishers WHERE removed = 0 ORDER BY name",
    )
    .fetch_all(connection)
    .await
    .map_err(database)?;
    listed.extend(added.into_iter().map(|(name, key, fingerprint)| Publisher {
        name,
        key,
        fingerprint,
        built_in: false,
    }));
    Ok(listed)
}

/// Trusts a publisher. `said` is the fingerprint whoever adds it has seen.
pub(crate) async fn add(
    connection: &mut AnyConnection,
    settings: &Settings,
    actor: Actor<'_>,
    entry: &Entry,
    now: i64,
) -> Result<Publisher, Error> {
    let Entry {
        name,
        key,
        fingerprint: said,
    } = entry;
    let refused = |why: String| Err(Error::Refused(why));
    if !projects::valid_name(name) {
        return refused(format!(
            "\"{}\" cannot name a publisher: use ASCII letters, digits, \"-\" and \"_\"",
            shown(name, 100)
        ));
    }
    let Some(actual) = fingerprint(key) else {
        return refused(
            "the key is not a minisign public key: give the second line of its minisign.pub"
                .to_owned(),
        );
    };
    if !actual.eq_ignore_ascii_case(said) {
        return refused(format!(
            "the fingerprint is not the key's, which is {actual}. Check it with the publisher"
        ));
    }
    let trusted = list(connection, settings).await?;
    if let Some(has) = trusted.iter().find(|has| has.fingerprint == actual) {
        return Err(Error::PublisherInUse(format!(
            "that key is already trusted, as the publisher \"{}\"",
            has.name
        )));
    }
    if name == IOF || trusted.iter().any(|has| &has.name == name) {
        return Err(Error::PublisherInUse(format!(
            "a publisher named \"{name}\" is already trusted"
        )));
    }
    sqlx::query(
        "INSERT INTO publishers (name, key, fingerprint) VALUES ($1, $2, $3)
         ON CONFLICT (fingerprint) DO UPDATE SET name = excluded.name, removed = 0",
    )
    .bind(name)
    .bind(key)
    .bind(&actual)
    .execute(&mut *connection)
    .await
    .map_err(database)?;
    let detail = json!({"name": name, "fingerprint": actual});
    log_install(connection, actor, "add_publisher", detail, now).await?;
    Ok(Publisher {
        name: name.clone(),
        key: key.clone(),
        fingerprint: actual,
        built_in: false,
    })
}

/// Stops trusting a publisher, and names the installed plugins it signed, which stay.
pub(crate) async fn remove(
    connection: &mut AnyConnection,
    settings: &Settings,
    actor: Actor<'_>,
    name: &str,
    now: i64,
) -> Result<Vec<String>, Error> {
    let trusted = list(connection, settings).await?;
    let publisher = trusted
        .into_iter()
        .find(|has| has.name == name)
        .ok_or_else(|| Error::NoPublisher(name.to_owned()))?;
    if publisher.built_in {
        return Err(Error::Refused(format!(
            "the publisher \"{IOF}\" is IoF's own, built into the server, and stays"
        )));
    }
    sqlx::query("UPDATE publishers SET removed = 1 WHERE fingerprint = $1")
        .bind(&publisher.fingerprint)
        .execute(&mut *connection)
        .await
        .map_err(database)?;
    let signed: Vec<String> =
        sqlx::query_scalar("SELECT name FROM plugins WHERE publisher_key = $1 ORDER BY name")
            .bind(&publisher.key)
            .fetch_all(&mut *connection)
            .await
            .map_err(database)?;
    let detail = json!({"name": name, "fingerprint": publisher.fingerprint});
    log_install(connection, actor, "remove_publisher", detail, now).await?;
    Ok(signed)
}

/// Whether an install admin has removed the key with this fingerprint.
pub(crate) async fn removed(
    connection: &mut AnyConnection,
    fingerprint: &str,
) -> Result<bool, Error> {
    sqlx::query_scalar::<_, Bit>(
        "SELECT count(*) > 0 FROM publishers WHERE fingerprint = $1 AND removed = 1",
    )
    .bind(fingerprint.to_ascii_lowercase())
    .fetch_one(connection)
    .await
    .map(bool::from)
    .map_err(database)
}
