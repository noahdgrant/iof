//! Webhook endpoints and what they are told (IOF-216 to IOF-220). See
//! `design/webhooks.md`.
//!
//! An event is written to each subscribed endpoint's queue in the transaction of what
//! caused it, so it is neither lost nor made for a change that did not happen. Sending is
//! `delivery`'s, and no change or check-in waits for it.

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use reqwest::Url;
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::AnyConnection;

pub mod delivery;

/// What an endpoint can choose. `plugin` stands for every `plugin.<name>`.
pub const EVENT_TYPES: [&str; 16] = [
    "flag.created",
    "flag.deleted",
    "flag.limits_set",
    "flag.setting_set",
    "flag.retried",
    "flag.disabled",
    "flag.enabled",
    "flag.frozen",
    "flag.unfrozen",
    "flag.state_set",
    "flag.attachment_set",
    "device.flag_confirmed",
    "device.flag_reverted",
    "device.set_refused",
    "device.first_check_in",
    "plugin",
];

/// The start of a secret as it is shown.
const SECRET_PREFIX: &str = "whsec_";

/// How many deliveries of an endpoint are listed.
const LISTED: i64 = 100;

/// What a server with webhooks on lets be registered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Registration {
    /// Whether an endpoint's URL may be `http`.
    pub allow_http: bool,
}

/// An endpoint as it is listed, without its secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Webhook {
    pub id: i64,
    pub url: String,
    pub events: Vec<String>,
    pub created_at: i64,
}

/// A new endpoint, with the secret nobody is shown again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Created {
    #[serde(flatten)]
    pub webhook: Webhook,
    pub secret: String,
}

/// One event's delivery to one endpoint, as it stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct Delivery {
    pub event_id: String,
    #[serde(rename = "type")]
    #[sqlx(rename = "type")]
    pub event_type: String,
    /// `pending`, `delivered` or `failed`.
    pub state: String,
    pub attempts: i64,
    pub created_at: i64,
    pub last_attempt_at: Option<i64>,
    /// When a pending delivery is next due.
    pub next_attempt_at: Option<i64>,
    /// The status of the last answer, when there was one.
    pub response_status: Option<i64>,
    /// Why the last attempt failed.
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    BadUrl,
    HttpNotAllowed,
    Credentials,
    NoEvents,
    UnknownEvent(String),
    /// Another endpoint of the project has this URL.
    Taken(String),
    NotFound(i64),
    Database(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::BadUrl => f.write_str("a webhook's URL is an https URL with a host"),
            Error::HttpNotAllowed => f.write_str(
                "this server takes only https endpoints; its [webhooks] table can set \
                 allow_http = true",
            ),
            Error::Credentials => {
                f.write_str("a webhook's URL can't hold a user name or a password")
            }
            Error::NoEvents => f.write_str("a webhook needs at least one event"),
            Error::UnknownEvent(name) => write!(
                f,
                "\"{name}\" is not an event; choose from {}",
                EVENT_TYPES.join(", ")
            ),
            Error::Taken(url) => {
                write!(f, "a webhook of this project already has the URL {url}")
            }
            Error::NotFound(id) => write!(f, "no webhook has the ID {id}"),
            Error::Database(message) => write!(f, "database error: {message}"),
        }
    }
}

fn database(error: sqlx::Error) -> Error {
    Error::Database(error.to_string())
}

/// `Taken` when the write of `url` hit the project's other endpoint with it.
fn unless_taken(url: &str) -> impl Fn(sqlx::Error) -> Error {
    move |error| match error.as_database_error() {
        Some(failure) if failure.is_unique_violation() => Error::Taken(url.to_owned()),
        _ => database(error),
    }
}

fn checked_url(url: &str, registration: Registration) -> Result<(), Error> {
    let parsed = Url::parse(url).map_err(|_| Error::BadUrl)?;
    if !parsed.has_host() {
        return Err(Error::BadUrl);
    }
    match parsed.scheme() {
        "https" => {}
        "http" if registration.allow_http => {}
        "http" => return Err(Error::HttpNotAllowed),
        _ => return Err(Error::BadUrl),
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(Error::Credentials);
    }
    Ok(())
}

/// The events asked for, each once and in `EVENT_TYPES`' order.
fn checked_events(events: &[String]) -> Result<Vec<String>, Error> {
    if let Some(unknown) = events
        .iter()
        .find(|event| !EVENT_TYPES.contains(&event.as_str()))
    {
        return Err(Error::UnknownEvent(unknown.clone()));
    }
    if events.is_empty() {
        return Err(Error::NoEvents);
    }
    Ok(EVENT_TYPES
        .iter()
        .filter(|known| events.iter().any(|event| event == *known))
        .map(|known| (*known).to_owned())
        .collect())
}

/// The scheme, host and port of `url`: what of it every reader of the change log may see,
/// since a path or query often carries a token.
pub fn origin(url: &str) -> String {
    Url::parse(url).map_or_else(|_| String::new(), |url| url.origin().ascii_serialization())
}

/// Registers an endpoint of `project` with a new random secret. `now` is Unix milliseconds.
pub async fn create(
    connection: &mut AnyConnection,
    project: &str,
    url: &str,
    events: &[String],
    registration: Registration,
    now: i64,
) -> Result<Created, Error> {
    checked_url(url, registration)?;
    let events = checked_events(events)?;
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret)
        .map_err(|error| Error::Database(format!("cannot make a secret: {error}")))?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO webhooks (project, url, events, secret, created_at)
         VALUES ($1, $2, $3, $4, $5) RETURNING id",
    )
    .bind(project)
    .bind(url)
    .bind(serde_json::to_string(&events).expect("names are JSON"))
    .bind(&secret[..])
    .bind(now)
    .fetch_one(connection)
    .await
    .map_err(unless_taken(url))?;
    Ok(Created {
        webhook: Webhook {
            id,
            url: url.to_owned(),
            events,
            created_at: now,
        },
        secret: format!("{SECRET_PREFIX}{}", BASE64.encode(secret)),
    })
}

/// Replaces an endpoint's URL and events. Its secret and queue stay, and a hold on a
/// failing endpoint ends, so a corrected URL is tried at once.
pub async fn update(
    connection: &mut AnyConnection,
    project: &str,
    id: i64,
    url: &str,
    events: &[String],
    registration: Registration,
) -> Result<Vec<String>, Error> {
    checked_url(url, registration)?;
    let events = checked_events(events)?;
    let changed = sqlx::query(
        "UPDATE webhooks SET url = $1, events = $2, held_until = 0 WHERE project = $3 AND id = $4",
    )
    .bind(url)
    .bind(serde_json::to_string(&events).expect("names are JSON"))
    .bind(project)
    .bind(id)
    .execute(connection)
    .await
    .map_err(unless_taken(url))?;
    if changed.rows_affected() == 0 {
        return Err(Error::NotFound(id));
    }
    Ok(events)
}

/// Removes an endpoint with its queue, and returns the URL it had.
pub async fn remove(
    connection: &mut AnyConnection,
    project: &str,
    id: i64,
) -> Result<String, Error> {
    sqlx::query_scalar("DELETE FROM webhooks WHERE project = $1 AND id = $2 RETURNING url")
        .bind(project)
        .bind(id)
        .fetch_optional(connection)
        .await
        .map_err(database)?
        .ok_or(Error::NotFound(id))
}

/// The project's endpoints, oldest first.
pub async fn list(connection: &mut AnyConnection, project: &str) -> Result<Vec<Webhook>, Error> {
    let rows: Vec<(i64, String, String, i64)> = sqlx::query_as(
        "SELECT id, url, events, created_at FROM webhooks WHERE project = $1 ORDER BY id",
    )
    .bind(project)
    .fetch_all(connection)
    .await
    .map_err(database)?;
    Ok(rows
        .into_iter()
        .map(|(id, url, events, created_at)| Webhook {
            id,
            url,
            events: serde_json::from_str(&events).expect("the schema holds only JSON arrays"),
            created_at,
        })
        .collect())
}

/// The endpoint's latest deliveries, newest first (IOF-220).
pub async fn deliveries(
    connection: &mut AnyConnection,
    project: &str,
    id: i64,
) -> Result<Vec<Delivery>, Error> {
    let found: Option<i64> =
        sqlx::query_scalar("SELECT id FROM webhooks WHERE project = $1 AND id = $2")
            .bind(project)
            .bind(id)
            .fetch_optional(&mut *connection)
            .await
            .map_err(database)?;
    found.ok_or(Error::NotFound(id))?;
    sqlx::query_as(
        "SELECT event_id, type, state, attempts, created_at, last_attempt_at,
             CASE WHEN state = 'pending' THEN next_attempt_at END AS next_attempt_at,
             response_status, error
         FROM webhook_deliveries WHERE webhook = $1 ORDER BY id DESC LIMIT $2",
    )
    .bind(id)
    .bind(LISTED)
    .fetch_all(connection)
    .await
    .map_err(database)
}

/// Queues the event `event_type` of `project` for every endpoint that chose it and every
/// plugin that receives it, under one new ID (IOF-218). `now` is Unix milliseconds. Call
/// it in the transaction of what it tells of. A plugin's events are `plugin.<name>.<event>`.
pub async fn emit(
    connection: &mut AnyConnection,
    project: &str,
    event_type: &str,
    data: Value,
    now: i64,
) -> Result<(), sqlx::Error> {
    emit_all(connection, project, &[(event_type, data)], now).await
}

/// As [`emit`], for each of `events` in their order.
pub async fn emit_all(
    connection: &mut AnyConnection,
    project: &str,
    events: &[(&str, Value)],
    now: i64,
) -> Result<(), sqlx::Error> {
    let events = events
        .iter()
        .map(|(event_type, data)| event(project, event_type, data, now))
        .collect::<Result<Vec<Value>, _>>()?;
    let events = Value::Array(events).to_string();
    // SQLite and PostgreSQL both give a list's items in its order.
    sqlx::query(
        "INSERT INTO webhook_deliveries
             (webhook, event_id, type, body, created_at, next_attempt_at)
         SELECT w.id, json_extract(e.value, '$.id'), json_extract(e.value, '$.type'),
             json_extract(e.value, '$.body'), $1, $1
         FROM json_each($2) e CROSS JOIN webhooks w
         WHERE w.project = $3 AND EXISTS (SELECT 1 FROM json_each(w.events) c
             WHERE c.value = json_extract(e.value, '$.chosen'))",
    )
    .bind(now)
    .bind(&events)
    .bind(project)
    .execute(&mut *connection)
    .await?;
    crate::plugins::queue(connection, project, &events).await
}

/// An event as it is queued: its `id`, `type` and `body`, what an endpoint chooses to have
/// it, and the plugin it is `from`.
fn event(project: &str, event_type: &str, data: &Value, now: i64) -> Result<Value, sqlx::Error> {
    let chosen = match event_type.split_once('.') {
        Some(("plugin", _)) => "plugin",
        _ => event_type,
    };
    // The plugin that caused the event, which is not told of its own.
    let from = match event_type.strip_prefix("plugin.") {
        Some(rest) => rest.split('.').next(),
        None if data["by_kind"] == "plugin" => data["by"].as_str(),
        None => None,
    };
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|error| sqlx::Error::Io(std::io::Error::other(error)))?;
    let id = format!("evt_{}", hex::encode(random));
    // Written out in this order, which the guide shows.
    let body = format!(
        "{{\"id\":{},\"type\":{},\"created_at\":{now},\"project\":{},\"data\":{data}}}",
        json!(id),
        json!(event_type),
        json!(project),
    );
    Ok(json!({"id": id, "type": event_type, "body": body, "chosen": chosen, "from": from}))
}

/// Whether an endpoint or a plugin of `project` may be told of anything, so that nobody
/// makes many events for no one.
pub async fn listened(connection: &mut AnyConnection, project: &str) -> Result<bool, sqlx::Error> {
    let found: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM webhooks WHERE project = $1
         UNION ALL SELECT 1 FROM plugins WHERE enabled = 1 LIMIT 1",
    )
    .bind(project)
    .fetch_optional(connection)
    .await?;
    Ok(found.is_some())
}

/// The event of a change log entry, or `None` for a change that is not told. `by` and
/// `by_kind` name who made it.
pub(crate) fn of_change(
    action: &str,
    detail: &Value,
    by: &str,
    by_kind: &str,
) -> Option<(&'static str, Value)> {
    let event_type = match action {
        "create_flag" => "flag.created",
        "delete_flag" => "flag.deleted",
        "set_limits" => "flag.limits_set",
        "set_setting" => "flag.setting_set",
        "retry" => "flag.retried",
        "disable_flag" => "flag.disabled",
        "enable_flag" => "flag.enabled",
        "freeze_flag" => "flag.frozen",
        "unfreeze_flag" => "flag.unfrozen",
        "set_state" => "flag.state_set",
        "set_flag_attachment" | "remove_flag_attachment" => "flag.attachment_set",
        _ => return None,
    };
    let mut data = detail.clone();
    // The entry of a new flag calls it by `name`; every flag event has `flag`.
    if action == "create_flag" {
        data["flag"] = detail["name"].clone();
    }
    data["by"] = json!(by);
    data["by_kind"] = json!(by_kind);
    Some((event_type, data))
}
