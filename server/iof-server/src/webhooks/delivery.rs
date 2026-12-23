//! Sending the queue: each delivery is signed with its endpoint's secret (IOF-217) and
//! retried with a doubling wait (IOF-219). See "A delivery" in `design/webhooks.md`.
//!
//! The database connection, which every request takes in turn, is held to read and write
//! the queue and never while a receiver is called, so no receiver delays a change or a
//! check-in. Each endpoint has at most one delivery under way, so a slow one holds up
//! only itself.

use std::collections::{HashMap, HashSet};
use std::error::Error as _;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use reqwest::{Client, StatusCode, header, redirect};

use tokio::task::JoinSet;

use crate::api::Clock;
use crate::config;
use crate::database::{Pool, Turn};
use crate::stop::Stop;

/// How long the running dispatcher waits before it looks at the queue again.
const TICK: Duration = Duration::from_secs(1);

/// The `webhook-signature` of a delivery: `v1,` and the base64 HMAC-SHA256, keyed with the
/// secret's bytes, of `<id>.<timestamp>.<body>`, as Standard Webhooks has it.
pub fn sign(secret: &[u8], id: &str, timestamp: i64, body: &str) -> String {
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, secret);
    let signature = ring::hmac::sign(&key, format!("{id}.{timestamp}.{body}").as_bytes());
    format!("v1,{}", BASE64.encode(signature))
}

/// A delivery that is due.
#[derive(sqlx::FromRow)]
struct Due {
    id: i64,
    webhook: i64,
    /// The endpoint's project, whose turn recording the attempt shares.
    project: String,
    url: String,
    secret: Vec<u8>,
    event_id: String,
    body: String,
    attempts: i64,
}

/// Why an attempt failed, and whether making it again can pass.
struct Failure {
    status: Option<u16>,
    message: String,
    transient: bool,
}

pub struct Dispatcher {
    pool: Pool,
    client: Client,
    settings: config::Webhooks,
    clock: Clock,
    /// Until when each endpoint whose last result could not be saved is sent nothing.
    /// Its delivery is still queued as due, and a database that refused the result would
    /// refuse a hold too.
    unrecorded: Mutex<HashMap<i64, i64>>,
}

fn milliseconds(duration: Duration) -> i64 {
    i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
}

impl Dispatcher {
    pub fn new(pool: Pool, settings: config::Webhooks, clock: Clock) -> Result<Self, String> {
        let client = Client::builder()
            .timeout(settings.timeout)
            // A redirect would send the signed event to a place nobody registered.
            .redirect(redirect::Policy::none())
            .build()
            .map_err(|error| format!("cannot set up webhook deliveries: {error}"))?;
        Ok(Self {
            pool,
            client,
            settings,
            clock,
            unrecorded: Mutex::default(),
        })
    }

    fn unrecorded(&self) -> MutexGuard<'_, HashMap<i64, i64>> {
        // Each use is one call on the map, so a panic leaves it whole.
        self.unrecorded
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Makes one attempt at the oldest due delivery of each endpoint, all at once, and
    /// returns when each is recorded.
    pub async fn deliver_due(self: &Arc<Self>) {
        let mut sending = JoinSet::new();
        for due in self.pool.timed(self.due(&HashSet::new())).await {
            let dispatcher = self.clone();
            sending.spawn(async move { dispatcher.pool.timed(dispatcher.attempt(due)).await });
        }
        sending.join_all().await;
    }

    /// Sends the queue until the task is dropped. An endpoint whose delivery is under way
    /// waits for it, and no endpoint waits for another.
    pub async fn run(self: Arc<Self>) {
        self.run_until(Stop::never()).await;
    }

    /// As [`Self::run`], until `stop` is told: then it starts no delivery, and returns once
    /// those under way are recorded, so none is sent again.
    pub(crate) async fn run_until(self: Arc<Self>, stop: Stop) {
        let mut sending = JoinSet::new();
        let mut busy = HashMap::new();
        while !stop.is_told() {
            let under_way: HashSet<i64> = busy.values().copied().collect();
            for due in self.pool.timed(self.due(&under_way)).await {
                let dispatcher = self.clone();
                let webhook = due.webhook;
                let task = sending
                    .spawn(async move { dispatcher.pool.timed(dispatcher.attempt(due)).await });
                busy.insert(task.id(), webhook);
            }
            tokio::select! {
                Some(done) = sending.join_next_with_id() => {
                    let task = match done {
                        Ok((task, ())) => task,
                        Err(error) => {
                            eprintln!("iof-server: a webhook delivery stopped: {error}");
                            error.id()
                        }
                    };
                    busy.remove(&task);
                }
                () = tokio::time::sleep(TICK) => {}
                () = stop.told() => {}
            }
        }
        while let Some(done) = sending.join_next().await {
            if let Err(error) = done {
                eprintln!("iof-server: a webhook delivery stopped: {error}");
            }
        }
    }

    /// Drops what has been kept long enough, and returns the oldest due delivery of each
    /// endpoint that is neither held nor in `busy`.
    async fn due(&self, busy: &HashSet<i64>) -> Vec<Due> {
        let now = (self.clock)();
        let read: Result<Vec<Due>, sqlx::Error> = async {
            let mut connection = self.pool.begin(Turn::Work).await?;
            sqlx::query(
                "DELETE FROM webhook_deliveries
                 WHERE state IN ('delivered', 'failed') AND last_attempt_at <= $1",
            )
            .bind(now.saturating_sub(milliseconds(self.settings.keep)))
            .execute(&mut *connection)
            .await?;
            let due = sqlx::query_as(
                "SELECT d.id, d.webhook, w.project, w.url, w.secret, d.event_id, d.body, d.attempts
                 FROM webhooks w JOIN webhook_deliveries d ON d.id =
                     (SELECT min(id) FROM webhook_deliveries
                      WHERE webhook = w.id AND state = 'pending' AND next_attempt_at <= $1)
                 WHERE w.held_until <= $1",
            )
            .bind(now)
            .fetch_all(&mut *connection)
            .await;
            connection.commit().await?;
            due
        }
        .await;
        match read {
            Ok(due) => {
                let mut unrecorded = self.unrecorded();
                unrecorded.retain(|_, until| *until > now);
                due.into_iter()
                    .filter(|due| {
                        !busy.contains(&due.webhook) && !unrecorded.contains_key(&due.webhook)
                    })
                    .collect()
            }
            Err(error) => {
                eprintln!("iof-server: cannot read the webhook queue: {error}");
                Vec::new()
            }
        }
    }

    /// Sends one delivery and records how it went. Should the record fail, the delivery is
    /// still queued and is sent again with the same ID, after the first retry's wait.
    async fn attempt(&self, due: Due) {
        let outcome = self.send(&due).await;
        if let Err(error) = self.record(&due, outcome).await {
            let until = (self.clock)().saturating_add(milliseconds(self.settings.first_retry));
            self.unrecorded().insert(due.webhook, until);
            eprintln!(
                "iof-server: webhook {}: cannot record the delivery of {}: {error}",
                due.webhook, due.event_id
            );
        }
    }

    /// Posts the event. Only the answer's status is read.
    async fn send(&self, due: &Due) -> Result<u16, Failure> {
        // The endpoint may have been registered while http was allowed.
        if !self.settings.allow_http
            && reqwest::Url::parse(&due.url).is_ok_and(|url| url.scheme() != "https")
        {
            return Err(Failure {
                status: None,
                message: "this server's configuration does not allow http endpoints".to_owned(),
                transient: false,
            });
        }
        let timestamp = (self.clock)().div_euclid(1000);
        let response = self
            .client
            .post(&due.url)
            .header(header::CONTENT_TYPE, "application/json")
            .header("webhook-id", &due.event_id)
            .header("webhook-timestamp", timestamp.to_string())
            .header(
                "webhook-signature",
                sign(&due.secret, &due.event_id, timestamp, &due.body),
            )
            .body(due.body.clone())
            .send()
            .await
            .map_err(unsent)?;
        let status = response.status();
        if status.is_success() {
            return Ok(status.as_u16());
        }
        Err(Failure {
            status: Some(status.as_u16()),
            message: format!("the receiver answered {status}"),
            transient: status.is_server_error()
                || [
                    StatusCode::REQUEST_TIMEOUT,
                    StatusCode::TOO_EARLY,
                    StatusCode::TOO_MANY_REQUESTS,
                ]
                .contains(&status),
        })
    }

    async fn record(&self, due: &Due, outcome: Result<u16, Failure>) -> Result<(), sqlx::Error> {
        let now = (self.clock)();
        let attempts = due.attempts.saturating_add(1);
        let first = milliseconds(self.settings.first_retry);
        let (state, status, error, next, held_until) = match outcome {
            Ok(status) => ("delivered", Some(status), None, now, 0),
            Err(failure) => {
                let again = failure.transient
                    && u64::try_from(attempts).is_ok_and(|made| made < self.settings.attempts);
                eprintln!(
                    "iof-server: webhook {}: attempt {attempts} of {} to deliver {} failed: {}{}",
                    due.webhook,
                    self.settings.attempts,
                    due.event_id,
                    failure.message,
                    if again { "; retrying" } else { "; given up" },
                );
                // The first wait, doubled for each attempt before this one.
                let doublings = u32::try_from(due.attempts).unwrap_or(u32::MAX);
                let wait = first.saturating_mul(2i64.saturating_pow(doublings));
                (
                    if again { "pending" } else { "failed" },
                    failure.status,
                    Some(failure.message),
                    now.saturating_add(wait),
                    now.saturating_add(first),
                )
            }
        };
        // The endpoint's row is its project's: a delivery whose endpoint was removed
        // meanwhile updates nothing.
        let mut connection = self.pool.begin(Turn::Shared(&due.project)).await?;
        sqlx::query(
            "UPDATE webhook_deliveries SET state = $1, attempts = $2, next_attempt_at = $3,
                 last_attempt_at = $4, response_status = $5, error = $6
             WHERE id = $7",
        )
        .bind(state)
        .bind(attempts)
        .bind(next)
        .bind(now)
        .bind(status.map(i64::from))
        .bind(error)
        .bind(due.id)
        .execute(&mut *connection)
        .await?;
        sqlx::query("UPDATE webhooks SET held_until = $1 WHERE id = $2")
            .bind(held_until)
            .bind(due.webhook)
            .execute(&mut *connection)
            .await?;
        connection.commit().await
    }
}

/// Why a request got no answer. The URL is left out, since it may carry a token.
fn unsent(error: reqwest::Error) -> Failure {
    // A request that could not be built, such as to a URL with no host, can't pass.
    let transient = error.is_timeout() || error.is_connect() || error.is_request();
    if error.is_timeout() {
        return Failure {
            status: None,
            message: "no answer within the timeout".to_owned(),
            transient,
        };
    }
    let error = error.without_url();
    let mut message = format!("cannot reach the receiver: {error}");
    let mut source = error.source();
    while let Some(cause) = source {
        message.push_str(&format!(": {cause}"));
        source = cause.source();
    }
    Failure {
        status: None,
        message,
        transient,
    }
}
