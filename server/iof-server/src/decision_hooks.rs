//! Decision hooks: HTTP services a project's admins register, which IoF asks to allow or
//! deny a change that can turn a flag on, before it takes effect (IOF-221 to IOF-224). See
//! `design/decision-hooks.md`.
//!
//! Which changes are asked about, and what a verdict does to one, is the operator API's.
//! This holds the registrations and asks the questions.

use std::net::UdpSocket;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use reqwest::{Client, StatusCode, Url, header, redirect};
use serde::{Deserialize, Serialize};
use sqlx::AnyConnection;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::api::Clock;
use crate::resolve::{self, Limit, Protocol, Version};
use crate::webhooks::delivery::sign;

/// How many times a question that fails for a reason that can pass is asked.
const ATTEMPTS: u32 = 3;

/// How much of a service's answer is read.
const LONGEST_ANSWER: usize = 64 * 1024;

/// How many characters of a service's reason are shown and kept.
const LONGEST_REASON: usize = 500;

/// What the server lets be registered, and how it asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    /// Whether a hook's URL may be `http`.
    pub allow_http: bool,
    /// The server's request timeout, which a hook's own must be under, or the request
    /// that waits for the hook would be given up first. `None` where nothing bounds one.
    pub request_timeout: Option<Duration>,
    /// The wait before a question is asked again; each later wait doubles it.
    pub first_wait: Duration,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            allow_http: false,
            request_timeout: None,
            first_wait: Duration::from_millis(200),
        }
    }
}

/// What happens to a change when its hook gives no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Rule {
    Allow,
    Deny,
}

impl Rule {
    fn as_str(self) -> &'static str {
        match self {
            Rule::Allow => "allow",
            Rule::Deny => "deny",
        }
    }

    fn stored(text: &str) -> Self {
        // The schema holds only the two. Anything else would be read as the safe one.
        if text == "allow" {
            Rule::Allow
        } else {
            Rule::Deny
        }
    }
}

/// What a registration states.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Registration {
    pub url: String,
    /// How long a change waits for the answer.
    pub timeout_ms: u64,
    pub on_no_answer: Rule,
}

/// A hook as it is listed, without its secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Hook {
    pub id: i64,
    pub url: String,
    pub timeout_ms: u64,
    pub on_no_answer: Rule,
    pub created_at: i64,
}

/// A new hook, with the secret nobody is shown again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Created {
    #[serde(flatten)]
    pub hook: Hook,
    pub secret: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    BadUrl,
    HttpNotAllowed,
    Credentials,
    NoTimeout,
    /// The timeout is not under the server's request timeout.
    TooLong(Duration),
    /// Another hook of the project has this URL.
    Taken(String),
    NotFound(i64),
    Database(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::BadUrl => f.write_str("a decision hook's URL is an https URL with a host"),
            Error::HttpNotAllowed => f.write_str(
                "this server takes only https decision hooks; its [decision_hooks] table can \
                 set allow_http = true",
            ),
            Error::Credentials => {
                f.write_str("a decision hook's URL can't hold a user name or a password")
            }
            Error::NoTimeout => f.write_str("a timeout is above 0 ms"),
            Error::TooLong(limit) => write!(
                f,
                "a hook's timeout is under the server's request timeout of {} ms",
                limit.as_millis()
            ),
            Error::Taken(url) => {
                write!(
                    f,
                    "a decision hook of this project already has the URL {url}"
                )
            }
            Error::NotFound(id) => write!(f, "no decision hook has the ID {id}"),
            Error::Database(message) => write!(f, "database error: {message}"),
        }
    }
}

fn database(error: sqlx::Error) -> Error {
    Error::Database(error.to_string())
}

/// `Taken` when the write of `url` hit the project's other hook with it.
fn unless_taken(url: &str) -> impl Fn(sqlx::Error) -> Error {
    move |error| match error.as_database_error() {
        Some(failure) if failure.is_unique_violation() => Error::Taken(url.to_owned()),
        _ => database(error),
    }
}

/// The timeout as it is stored, once the registration is one this server takes.
fn checked(registration: &Registration, settings: Settings) -> Result<i64, Error> {
    let url = Url::parse(&registration.url).map_err(|_| Error::BadUrl)?;
    if !url.has_host() {
        return Err(Error::BadUrl);
    }
    match url.scheme() {
        "https" => {}
        "http" if settings.allow_http => {}
        "http" => return Err(Error::HttpNotAllowed),
        _ => return Err(Error::BadUrl),
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Error::Credentials);
    }
    if registration.timeout_ms == 0 {
        return Err(Error::NoTimeout);
    }
    if let Some(limit) = settings.request_timeout
        && Duration::from_millis(registration.timeout_ms) >= limit
    {
        return Err(Error::TooLong(limit));
    }
    // Longer than the database holds is longer than any server waits.
    Ok(i64::try_from(registration.timeout_ms).unwrap_or(i64::MAX))
}

/// Registers a hook of `project` with a new random secret. `now` is Unix milliseconds.
pub async fn create(
    connection: &mut AnyConnection,
    project: &str,
    registration: &Registration,
    settings: Settings,
    now: i64,
) -> Result<Created, Error> {
    let timeout = checked(registration, settings)?;
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret)
        .map_err(|error| Error::Database(format!("cannot make a secret: {error}")))?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO decision_hooks (project, url, secret, timeout_ms, on_no_answer, created_at)
         VALUES ($1, $2, $3, $4, $5, $6) RETURNING id",
    )
    .bind(project)
    .bind(&registration.url)
    .bind(&secret[..])
    .bind(timeout)
    .bind(registration.on_no_answer.as_str())
    .bind(now)
    .fetch_one(connection)
    .await
    .map_err(unless_taken(&registration.url))?;
    Ok(Created {
        hook: Hook {
            id,
            url: registration.url.clone(),
            timeout_ms: registration.timeout_ms,
            on_no_answer: registration.on_no_answer,
            created_at: now,
        },
        secret: format!("whsec_{}", BASE64.encode(secret)),
    })
}

/// Replaces a hook's URL, timeout and rule. Its secret stays.
pub async fn update(
    connection: &mut AnyConnection,
    project: &str,
    id: i64,
    registration: &Registration,
    settings: Settings,
) -> Result<(), Error> {
    let timeout = checked(registration, settings)?;
    let changed = sqlx::query(
        "UPDATE decision_hooks SET url = $1, timeout_ms = $2, on_no_answer = $3
         WHERE project = $4 AND id = $5",
    )
    .bind(&registration.url)
    .bind(timeout)
    .bind(registration.on_no_answer.as_str())
    .bind(project)
    .bind(id)
    .execute(connection)
    .await
    .map_err(unless_taken(&registration.url))?;
    if changed.rows_affected() == 0 {
        return Err(Error::NotFound(id));
    }
    Ok(())
}

/// Removes a hook, and returns the URL it had.
pub async fn remove(
    connection: &mut AnyConnection,
    project: &str,
    id: i64,
) -> Result<String, Error> {
    sqlx::query_scalar("DELETE FROM decision_hooks WHERE project = $1 AND id = $2 RETURNING url")
        .bind(project)
        .bind(id)
        .fetch_optional(connection)
        .await
        .map_err(database)?
        .ok_or(Error::NotFound(id))
}

/// A hook with what asking it needs.
#[derive(Debug, Clone)]
pub(crate) struct Registered {
    hook: Hook,
    secret: Vec<u8>,
}

/// The project's hooks, oldest first.
pub(crate) async fn registered(
    connection: &mut AnyConnection,
    project: &str,
) -> Result<Vec<Registered>, sqlx::Error> {
    let rows: Vec<(i64, String, i64, String, i64, Vec<u8>)> = sqlx::query_as(
        "SELECT id, url, timeout_ms, on_no_answer, created_at, secret FROM decision_hooks
         WHERE project = $1 ORDER BY id",
    )
    .bind(project)
    .fetch_all(connection)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(id, url, timeout_ms, rule, created_at, secret)| Registered {
                hook: Hook {
                    id,
                    url,
                    timeout_ms: u64::try_from(timeout_ms).unwrap_or_default(),
                    on_no_answer: Rule::stored(&rule),
                    created_at,
                },
                secret,
            },
        )
        .collect())
}

/// The project's hooks without their secrets, oldest first.
pub async fn list(connection: &mut AnyConnection, project: &str) -> Result<Vec<Hook>, Error> {
    let hooks = registered(connection, project).await.map_err(database)?;
    Ok(hooks
        .into_iter()
        .map(|registered| registered.hook)
        .collect())
}

/// The share of a target's devices that a stored setting, `on`, `off` or a percentage,
/// turns the flag on for.
pub(crate) fn share(value: &str) -> u8 {
    match value {
        "on" => 100,
        "off" => 0,
        percentage => resolve::percentage(percentage).unwrap_or(0),
    }
}

/// What setting a group's `current` stored setting to `new` does, where `all` is the setting
/// for all devices and `others` are the settings of the other groups that hold one of its
/// devices. A group's off holds its members off over their other groups' on, and a
/// percentage leaves a member it does not take in to them (IOF-57). So:
///
/// - Replacing an off with a percentage, `0%` included, can turn on a member another group
///   turns on, so the highest of those settings counts as its share too.
/// - Without a setting of its own, a member another group sets off, or to a percentage that
///   may leave it out, can be off though all devices are on. So what its devices get without
///   it is all devices' share only when every other group sets the flag on, and else none.
pub(crate) fn group_set<T: AsRef<str>>(
    current: Option<&str>,
    new: &str,
    all: Option<&str>,
    others: &[T],
) -> Change {
    let shares = || others.iter().map(|value| share(value.as_ref()));
    let mut new_share = share(new);
    if current == Some("off") && new != "off" {
        new_share = shares().fold(new_share, u8::max);
    }
    let beneath = if others.iter().all(|value| value.as_ref() == "on") {
        all.map_or(0, share)
    } else {
        0
    };
    Change::Set {
        current: current.map(share),
        new: new_share,
        beneath,
    }
}

/// A flag's limits. An empty list is no limit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Limits {
    pub firmware: Vec<Limit>,
    pub hardware: Vec<String>,
}

/// A change to a flag, as far as it matters to whether it can turn a device on. A target's
/// shares are those of [`share`], and `beneath` is the share its devices get from the other
/// settings: while it has none, or once it is removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Change {
    Set {
        current: Option<u8>,
        new: u8,
        beneath: u8,
    },
    Unset {
        current: Option<u8>,
        beneath: u8,
    },
    Limits {
        old: Limits,
        new: Limits,
    },
    Enable,
    /// Returning a frozen flag to its settings. Freezing it only takes devices toward off, so
    /// it is never proposed.
    Unfreeze,
    Retry,
    /// Closing a flag as kept, or reopening one closed as dropped. The other two moves only
    /// take devices toward off, so they are never proposed.
    Move,
    /// A setting that an import's other changes, of who its groups hold or of devices'
    /// values, bring to turn the flag on for a device that had it off.
    Regrouped,
    /// Removing a standing exclusion, or changing who its group holds so that devices leave
    /// it, which turns the flag on for some of them (IOF-400). Adding one only turns devices
    /// off, so it is never proposed.
    RemoveStandingExclusion,
    /// A field need no longer be known, which turns the flag on for some device (IOF-407).
    ReleaseField,
}

impl Change {
    /// Whether the change can turn a device on. One that can only move devices toward off
    /// is never put to a hook (IOF-221, IOF-224). A percentage takes in the same devices at
    /// every target, so comparing shares is enough.
    pub(crate) fn can_turn_on(&self) -> bool {
        match self {
            Change::Set {
                current,
                new,
                beneath,
            } => *new > current.unwrap_or(*beneath),
            Change::Unset { current, beneath } => current.is_some_and(|current| *beneath > current),
            Change::Limits { old, new } => {
                !(within(&old.hardware, &new.hardware, |old, new| old.contains(new))
                    && within(&old.firmware, &new.firmware, covered))
                    || reaches_older_agents(&old.firmware, &new.firmware)
            }
            Change::Enable
            | Change::Unfreeze
            | Change::Retry
            | Change::Move
            | Change::Regrouped
            | Change::RemoveStandingExclusion
            | Change::ReleaseField => true,
        }
    }
}

/// Whether an agent before [2, 1] can be sent the firmware limits `new` but not `old`.
/// Such an agent does not get a flag whose limits it can't be sent, so it runs the flag off
/// whatever they say, and the change can turn it on there (IOF-98).
pub(crate) fn reaches_older_agents(old: &[Limit], new: &[Limit]) -> bool {
    !Protocol::V2.carries(old) && Protocol::V2.carries(new)
}

/// Whether the limits `new` admit nothing that `old` does not.
fn within<T>(old: &[T], new: &[T], covered: impl Fn(&[T], &T) -> bool) -> bool {
    old.is_empty() || (!new.is_empty() && new.iter().all(|limit| covered(old, limit)))
}

/// Whether every firmware version `new` admits is admitted by one of `old`.
fn covered(old: &[Limit], new: &Limit) -> bool {
    let ranges = || {
        old.iter().filter_map(|limit| match limit {
            Limit::Range { min, max } => Some((min.as_ref(), max.as_ref())),
            Limit::Exact(_) => None,
        })
    };
    match new {
        Limit::Exact(text) => {
            old.contains(new)
                || Version::parse(text).is_some_and(|version| {
                    ranges().any(|(min, max)| {
                        min.is_none_or(|min| *min <= version)
                            && max.is_none_or(|max| version <= *max)
                    })
                })
        }
        Limit::Range { min, max } => {
            // Walks up from the new range's lower end through the old ranges, which may
            // overlap or touch. Versions have no next one: between any two there is another,
            // such as 1.0.0.1 between 1.0.0 and 1.0.1, so the next old range must start at
            // or below the highest version reached so far.
            let mut from = min.as_ref();
            loop {
                let reached = ranges()
                    .filter(|(low, high)| match from {
                        Some(from) => {
                            low.is_none_or(|low| low <= from)
                                && high.is_none_or(|high| from <= high)
                        }
                        None => low.is_none(),
                    })
                    // No upper end is the furthest.
                    .map(|(_, high)| high)
                    .max_by_key(|high| (high.is_none(), *high));
                let Some(reached) = reached else {
                    return false;
                };
                let Some(reached) = reached else {
                    return true;
                };
                if max.as_ref().is_some_and(|max| max <= reached) {
                    return true;
                }
                if from == Some(reached) {
                    // No old range reaches past it, so the versions just above it are new.
                    return false;
                }
                from = Some(reached);
            }
        }
    }
}

/// What a hook said of one change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Verdict {
    Allowed,
    Denied(String),
    /// It gave no decision, for this reason, so its rule applies.
    Unanswered(String, Rule),
    /// This server could not ask it, for this reason. That says nothing of the hook, so its
    /// rule does not apply: the change is refused whatever the rule.
    Unasked(String),
}

impl Verdict {
    /// Whether it refuses the change.
    pub(crate) fn denies(&self) -> bool {
        matches!(
            self,
            Verdict::Denied(_) | Verdict::Unanswered(_, Rule::Deny) | Verdict::Unasked(_)
        )
    }
}

/// A hook's verdict, with which hook it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Answer {
    pub id: i64,
    /// The hook's URL, in full: show only its origin.
    pub url: String,
    pub verdict: Verdict,
}

/// Why one attempt got no decision, and whether asking again can pass.
struct Failure {
    message: String,
    transient: bool,
    /// The server was short of something of its own, so the question never left it.
    unsent: bool,
}

/// Redirects are not followed, which would send the signed question to a place nobody
/// registered. No connection is kept, so none outlives the runtime that made it.
fn client() -> Result<Client, String> {
    static CLIENT: OnceLock<Client> = OnceLock::new();
    if let Some(client) = CLIENT.get() {
        return Ok(client.clone());
    }
    // A failure is not kept: the server may only have been short of files.
    let client = Client::builder()
        .redirect(redirect::Policy::none())
        .pool_max_idle_per_host(0)
        .build()
        .map_err(|error| format!("cannot set up calls to decision hooks: {error}"))?;
    Ok(CLIENT.get_or_init(|| client).clone())
}

/// How many questions are out at a time from the whole server, its plugins' included. More
/// could run it out of sockets, or a hook with it. The others wait their turn.
pub(crate) const AT_ONCE: usize = 16;

/// Asks every hook at once whether to allow the change `body` describes, whose ID is `id`,
/// and returns their answers oldest hook first. Each is bounded by its own timeout, over
/// every attempt, from when it has its turn among the server's `questions`.
pub(crate) async fn ask(
    hooks: Vec<Registered>,
    id: String,
    body: String,
    settings: Settings,
    clock: Clock,
    questions: Arc<Semaphore>,
) -> Vec<Answer> {
    let mut asking = JoinSet::new();
    for registered in hooks {
        let (id, body, clock) = (id.clone(), body.clone(), clock.clone());
        let questions = questions.clone();
        asking.spawn(async move {
            // It is never closed.
            let _turn = questions.acquire_owned().await;
            let Registered { hook, secret } = registered;
            let limit = Duration::from_millis(hook.timeout_ms);
            let question = Question {
                hook: &hook,
                secret: &secret,
                id: &id,
                body: &body,
                unsent: OnceLock::new(),
                sent: AtomicBool::new(false),
            };
            let asked = tokio::time::timeout(limit, question.ask(settings, &clock)).await;
            let verdict = match asked {
                Ok(Ok(verdict)) => verdict,
                Ok(Err(failure)) if failure.unsent => Verdict::Unasked(failure.message),
                Ok(Err(failure)) => Verdict::Unanswered(failure.message, hook.on_no_answer),
                Err(_) if let Some(why) = question.never_sent() => Verdict::Unasked(why),
                Err(_) => {
                    let why = format!("no answer within {} ms", hook.timeout_ms);
                    eprintln!("iof-server: decision hook {}: {why}", hook.id);
                    Verdict::Unanswered(why, hook.on_no_answer)
                }
            };
            Answer {
                id: hook.id,
                url: hook.url,
                verdict,
            }
        });
    }
    let mut answers = asking.join_all().await;
    answers.sort_by_key(|answer| answer.id);
    answers
}

struct Question<'a> {
    hook: &'a Hook,
    secret: &'a [u8],
    id: &'a str,
    body: &'a str,
    /// Why an attempt never left the server, for the first that did not.
    unsent: OnceLock<String>,
    /// Whether an attempt left the server and has ended.
    sent: AtomicBool,
}

impl Question<'_> {
    /// Why no attempt is known to have left the server, when one did not and none did.
    fn never_sent(&self) -> Option<String> {
        let sent = self.sent.load(Ordering::Relaxed);
        self.unsent.get().filter(|_| !sent).cloned()
    }

    /// Asks, again after a failure that can pass, and returns the decision or the last
    /// failure. One attempt that left the server is enough to have asked.
    async fn ask(&self, settings: Settings, clock: &Clock) -> Result<Verdict, Failure> {
        let mut wait = settings.first_wait;
        let mut attempt = 1;
        loop {
            let mut failure = match self.attempt(settings, clock).await {
                Ok(verdict) => return Ok(verdict),
                Err(failure) => failure,
            };
            if failure.unsent {
                self.unsent.get_or_init(|| failure.message.clone());
            } else {
                self.sent.store(true, Ordering::Relaxed);
            }
            let again = failure.transient && attempt < ATTEMPTS;
            eprintln!(
                "iof-server: decision hook {}: attempt {attempt} of {ATTEMPTS} failed: {}{}",
                self.hook.id,
                failure.message,
                if again { "; retrying" } else { "; given up" },
            );
            if !again {
                failure.unsent = self.never_sent().is_some();
                return Err(failure);
            }
            tokio::time::sleep(wait).await;
            wait = wait.saturating_mul(2);
            attempt += 1;
        }
    }

    async fn attempt(&self, settings: Settings, clock: &Clock) -> Result<Verdict, Failure> {
        let refuse = |message: String| Failure {
            message,
            transient: false,
            unsent: false,
        };
        // The hook may have been registered while http was allowed.
        if !settings.allow_http
            && Url::parse(&self.hook.url).is_ok_and(|url| url.scheme() != "https")
        {
            return Err(refuse(
                "this server's configuration does not allow http".to_owned(),
            ));
        }
        let client = client().map_err(|message| Failure {
            message,
            transient: true,
            unsent: true,
        })?;
        let timestamp = clock().div_euclid(1000);
        let mut response = client
            .post(&self.hook.url)
            .header(header::CONTENT_TYPE, "application/json")
            .header("webhook-id", self.id)
            .header("webhook-timestamp", timestamp.to_string())
            .header(
                "webhook-signature",
                sign(self.secret, self.id, timestamp, self.body),
            )
            .body(self.body.to_owned())
            .send()
            .await
            .map_err(unreached)?;
        let status = response.status();
        if !status.is_success() {
            return Err(Failure {
                message: format!("it answered {status}"),
                transient: status.is_server_error()
                    || [
                        StatusCode::REQUEST_TIMEOUT,
                        StatusCode::TOO_EARLY,
                        StatusCode::TOO_MANY_REQUESTS,
                    ]
                    .contains(&status),
                unsent: false,
            });
        }
        let mut answer = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(unreached)? {
            answer.extend_from_slice(&chunk);
            if answer.len() > LONGEST_ANSWER {
                return Err(refuse(format!(
                    "its answer is longer than {LONGEST_ANSWER} bytes"
                )));
            }
        }
        decision(&answer).ok_or_else(|| {
            refuse("its answer is not a decision: {\"allow\": true or false}".to_owned())
        })
    }
}

/// `{"allow": bool, "reason": string}`, the reason optional and anything else ignored.
fn decision(answer: &[u8]) -> Option<Verdict> {
    #[derive(Deserialize)]
    struct Decision {
        allow: bool,
        #[serde(default)]
        reason: Option<String>,
    }
    let decision: Decision = serde_json::from_slice(answer).ok()?;
    if decision.allow {
        return Some(Verdict::Allowed);
    }
    Some(Verdict::Denied(reason(
        &decision.reason.unwrap_or_default(),
    )))
}

/// A denial's reason as it is shown and kept. It is shown in terminals and pages, so it
/// keeps no control character.
pub(crate) fn reason(given: &str) -> String {
    let reason: String = given
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(LONGEST_REASON)
        .collect();
    if reason.trim().is_empty() {
        "it gave no reason".to_owned()
    } else {
        reason.trim().to_owned()
    }
}

/// Why a request got no answer. The URL is left out, since it may carry a token.
fn unreached(error: reqwest::Error) -> Failure {
    let transient = error.is_timeout() || error.is_connect() || error.is_request();
    // A name that can't be looked up for want of a file can come with no such reason, so
    // whether there is a socket to have is tried.
    let unsent = error.is_connect()
        && (is_of_this_server(&error)
            || UdpSocket::bind("127.0.0.1:0").is_err_and(|error| is_of_this_server(&error)));
    let error = error.without_url();
    Failure {
        message: if unsent {
            format!("this server could not open a connection: {error}")
        } else {
            format!("cannot reach it: {error}")
        },
        transient: transient || error.is_body() || error.is_decode(),
        unsent,
    }
}

/// Whether `error`, or what caused it, is that this machine has no file, buffer, port or
/// memory left to make a connection with.
fn is_of_this_server(error: &(dyn std::error::Error + 'static)) -> bool {
    std::iter::successors(Some(error), |error| error.source()).any(|error| {
        let Some(error) = error.downcast_ref::<std::io::Error>() else {
            return false;
        };
        matches!(
            error.raw_os_error(),
            Some(libc::EMFILE | libc::ENFILE | libc::ENOBUFS | libc::ENOMEM | libc::EADDRNOTAVAIL)
        ) || error
            .get_ref()
            .is_some_and(|inner| is_of_this_server(inner))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_shortage_of_this_server_means_a_hook_was_not_asked() {
        let of = |code| std::io::Error::from_raw_os_error(code);
        assert!(is_of_this_server(&of(libc::EMFILE)));
        assert!(is_of_this_server(&std::io::Error::other(of(libc::ENOBUFS))));
        for code in [libc::ECONNREFUSED, libc::ETIMEDOUT, libc::EHOSTUNREACH] {
            assert!(!is_of_this_server(&std::io::Error::other(of(code))));
        }
    }

    /// A group's current and new setting, all devices', its members' other groups', and
    /// whether the change is asked about.
    type GroupCase = (
        Option<&'static str>,
        &'static str,
        Option<&'static str>,
        &'static [&'static str],
        bool,
    );

    /// IOF-57, IOF-221, IOF-224: a group's change, judged against its members' other groups.
    #[test]
    fn a_groups_setting_is_judged_against_its_members_other_groups() {
        #[rustfmt::skip]
        let cases: &[GroupCase] = &[
            // Replacing an off with a percentage unmasks another group's on or percentage.
            (Some("off"), "0%",  None,       &["on"],  true),
            (Some("off"), "0%",  None,       &["10%"], true),
            (Some("off"), "0%",  Some("on"), &[],      false),
            (Some("off"), "0%",  None,       &["off"], false),
            (Some("off"), "off", None,       &["on"],  false),
            (Some("off"), "10%", None,       &[],      true),
            // Lowering a percentage, or setting off, only moves devices toward off.
            (Some("10%"), "0%",  None,       &["on"],  false),
            (Some("on"),  "off", None,       &["on"],  false),
            // A first setting: all devices' share is what the members get only when every
            // other group of theirs is on.
            (None,        "on",  Some("on"), &[],      false),
            (None,        "on",  Some("on"), &["on"],  false),
            (None,        "on",  Some("on"), &["0%"],  true),
            (None,        "on",  Some("on"), &["off"], true),
            (None,        "50%", Some("on"), &["50%"], true),
            (None,        "0%",  Some("on"), &["0%"],  false),
            (None,        "50%", Some("on"), &[],      false),
        ];
        for (current, new, all, others, asked) in cases {
            let change = group_set(*current, new, *all, others);
            assert_eq!(
                change.can_turn_on(),
                *asked,
                "{current:?} to {new} over all {all:?} and {others:?}"
            );
        }
    }

    #[test]
    fn only_a_setting_that_can_turn_a_device_on_is_asked_about() {
        for (current, new, beneath, asked) in [
            (None, Some("on"), "off", true),
            (None, Some("1%"), "off", true),
            (None, Some("off"), "off", false),
            (None, Some("0%"), "off", false),
            (None, Some("50%"), "on", false),
            (None, Some("50%"), "50%", false),
            (None, Some("51%"), "50%", true),
            (None, Some("on"), "on", false),
            (Some("off"), Some("on"), "on", true),
            (Some("on"), Some("on"), "off", false),
            (Some("on"), Some("100%"), "off", false),
            (Some("100%"), Some("on"), "off", false),
            (Some("on"), Some("99%"), "off", false),
            (Some("10%"), Some("9%"), "off", false),
            (Some("10%"), Some("10%"), "off", false),
            (Some("10%"), Some("11%"), "off", true),
            (Some("10%"), Some("on"), "off", true),
            (None, None, "on", false),
            (Some("on"), None, "on", false),
            (Some("100%"), None, "on", false),
            (Some("off"), None, "off", false),
            (Some("off"), None, "on", true),
            (Some("off"), None, "1%", true),
            (Some("10%"), None, "10%", false),
            (Some("10%"), None, "11%", true),
        ] {
            let (current_share, beneath_share) = (current.map(share), share(beneath));
            let change = match new {
                Some(new) => Change::Set {
                    current: current_share,
                    new: share(new),
                    beneath: beneath_share,
                },
                None => Change::Unset {
                    current: current_share,
                    beneath: beneath_share,
                },
            };
            assert_eq!(
                change.can_turn_on(),
                asked,
                "{current:?} to {new:?} over {beneath}"
            );
        }
    }

    #[test]
    fn only_limits_that_admit_something_new_are_asked_about() {
        let version = |text: &str| Version::parse(text).unwrap();
        // `a..b` is a range, either end left out for none, and anything else is exact.
        let limits = |firmware: &[&str], hardware: &[&str]| Limits {
            firmware: firmware
                .iter()
                .map(|text| match text.split_once("..") {
                    Some((min, max)) => Limit::Range {
                        min: (!min.is_empty()).then(|| version(min)),
                        max: (!max.is_empty()).then(|| version(max)),
                    },
                    None => Limit::Exact((*text).to_owned()),
                })
                .collect(),
            hardware: hardware.iter().map(|text| (*text).to_owned()).collect(),
        };
        type Pair<'a> = (&'a [&'a str], &'a [&'a str]);
        let cases: &[(Pair, Pair, bool)] = &[
            ((&[], &[]), (&[], &[]), false),
            ((&[], &[]), (&["1.0.0"], &["A"]), false),
            ((&[], &["A", "B"]), (&[], &["A"]), false),
            ((&[], &["A"]), (&[], &["A", "B"]), true),
            ((&[], &["A"]), (&[], &[]), true),
            ((&["beta"], &[]), (&["beta"], &[]), false),
            ((&["beta"], &[]), (&["rc"], &[]), true),
            ((&["1.0.0.."], &[]), (&["2.0.0"], &[]), false),
            ((&["..2.0.0"], &[]), (&["2.0.1"], &[]), true),
            ((&["1.0.0..3.0.0"], &[]), (&["1.5.0..2.0.0"], &[]), false),
            ((&["1.0.0..3.0.0"], &[]), (&["0.9.0..2.0.0"], &[]), true),
            ((&["1.0.0..3.0.0"], &[]), (&["2.0.0..3.0.1"], &[]), true),
            ((&["1.0.0..3.0.0"], &[]), (&["2.0.0.."], &[]), true),
            ((&["1.0.0..3.0.0"], &[]), (&["..2.0.0"], &[]), true),
            (
                (&["..2.0.0", "1.0.0.."], &[]),
                (&["0.1.0..9.0.0"], &[]),
                false,
            ),
            ((&["..1.0.0", "1.0.0.."], &[]), (&["0.1.0.."], &[]), false),
            // 1.0.0.1 is between them.
            ((&["..1.0.0", "1.0.1.."], &[]), (&["0.1.0.."], &[]), true),
            ((&["..1.0.0", "1.0.2.."], &[]), (&["0.1.0.."], &[]), true),
            ((&["1.0.0..1.0.0"], &[]), (&["1.0.0..1.0.1"], &[]), true),
            ((&["1.0.0..1.0.0"], &[]), (&["1.0..1.0.0.0"], &[]), false),
            // Versions of two, three and four numbers.
            ((&["38.30.."], &[]), (&["38.30.0.1.."], &[]), false),
            ((&["38.30.0.1.."], &[]), (&["38.30.."], &[]), true),
            (
                (&["1.2.3.4..1.2.3.9"], &[]),
                (&["1.2.3.5..1.2.3.9"], &[]),
                false,
            ),
            (
                (&["1.2.3.4..1.2.3.9"], &[]),
                (&["1.2.3.4..1.2.4"], &[]),
                true,
            ),
            (
                (&["..38.30", "38.30..39"], &[]),
                (&["38.0..38.99"], &[]),
                false,
            ),
            ((&["38.30.."], &[]), (&["38.31"], &[]), false),
            ((&["38.30.."], &[]), (&["38.29.9.9"], &[]), true),
            // An agent before [2, 1] can't be sent an end of four numbers, so the flag is off
            // on every such agent until its limits can be sent (IOF-98).
            ((&["1.0.0..1.2.3.4"], &[]), (&["1.0.0..1.2.0"], &[]), true),
            (
                (&["1.0.0..1.2.3.4"], &[]),
                (&["1.0.0..1.2.3.3"], &[]),
                false,
            ),
            ((&["1.0.0..1.2.3"], &[]), (&["1.0.0..1.2.0.0"], &[]), false),
        ];
        for &((old_firmware, old_hardware), (new_firmware, new_hardware), asked) in cases {
            let change = Change::Limits {
                old: limits(old_firmware, old_hardware),
                new: limits(new_firmware, new_hardware),
            };
            assert_eq!(change.can_turn_on(), asked, "{change:?}");
        }
    }

    #[test]
    fn a_reason_is_cut_short_and_keeps_no_control_character() {
        let answer = serde_json::json!({"allow": false, "reason": "a\u{1b}[2Jb\nc"});
        assert_eq!(
            decision(answer.to_string().as_bytes()),
            Some(Verdict::Denied("a [2Jb c".to_owned()))
        );
        let long = serde_json::json!({"allow": false, "reason": "é".repeat(600)});
        assert_eq!(
            decision(long.to_string().as_bytes()),
            Some(Verdict::Denied("é".repeat(500)))
        );
        assert_eq!(
            decision(br#"{"allow": false}"#),
            Some(Verdict::Denied("it gave no reason".to_owned()))
        );
    }
}
