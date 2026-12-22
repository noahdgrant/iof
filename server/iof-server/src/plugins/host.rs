//! What a running plugin can ask of the server: the functions of the interface's `host`,
//! each held to the plugin's grant (IOF-200). The grant is read again at each, so a plugin
//! turned off or changed while a call runs can do nothing more with it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use axum::body::Body;
use axum::http::{Method, Request, header};
use reqwest::{Client, Url, redirect};
use serde_json::json;
use sqlx::AnyConnection;
use sqlx::pool::PoolConnection;
use tower::ServiceExt;

use super::sandbox::{Meter, interface};
use super::{Grant, Plugins, host_entry, shown};
use crate::database::{Turn, for_no_key_update, in_list};
use interface::{Error, HttpRequest, HttpResponse, Response};

/// How many characters of a line a plugin logs.
const LONGEST_LOG: usize = 2000;

/// Redirects are not followed, which would reach a host nobody granted.
static CLIENT: LazyLock<Result<Client, String>> = LazyLock::new(|| {
    Client::builder()
        .redirect(redirect::Policy::none())
        .pool_max_idle_per_host(0)
        .build()
        .map_err(|error| format!("cannot set up plugins' requests: {error}"))
});

/// A call of an installed plugin that is on.
pub(super) struct Running {
    pub plugins: Plugins,
    pub id: i64,
    pub generation: i64,
    pub name: String,
    pub grant: Grant,
    pub settings: Vec<(String, String)>,
    /// Whose call may only read, a decision hook's or an action's that says it changes
    /// nothing, or `None`.
    pub reading_only: Option<OnlyReads>,
    /// Set when such a call tries to change something.
    pub tried_to_change: Arc<AtomicBool>,
    /// The call is a field source's, which may read the operator API and keep its own
    /// storage, and change nothing else.
    pub supplying: bool,
    /// The most a response from outside may be: what the plugin could hold of it.
    pub memory_bytes: u64,
}

/// A call that may only read.
#[derive(Clone, Copy)]
pub(super) enum OnlyReads {
    /// A decision hook's, which may send anything to a granted host, such as a question
    /// to a service that decides.
    Decision,
    /// An action's that says it changes nothing, which may only read from a granted host
    /// too, with GET or HEAD (IOF-395), since the web UI runs it with no confirmation.
    Action,
    /// A check of an attachment's value, which reads as such an action does (IOF-403).
    Check,
}

impl OnlyReads {
    fn why(self) -> &'static str {
        match self {
            Self::Decision => "a decision may only read",
            Self::Action => "the action says it changes nothing",
            Self::Check => "a check of an attachment may only read",
        }
    }
}

impl Running {
    /// A connection to read on: the serving pool's for what a change checks first, where
    /// it is made, or one of those for what only reads.
    async fn reading(&self, changes: bool) -> Result<PoolConnection<sqlx::Any>, sqlx::Error> {
        if changes {
            self.plugins.pool().reading().await
        } else {
            self.plugins.reads().acquire().await
        }
    }

    /// Refuses a change in a call that may only read, and remembers that it tried.
    fn may_change(&self) -> Result<(), Error> {
        match self.reading_only {
            Some(only) => {
                self.tried_to_change.store(true, Ordering::Relaxed);
                not_granted(only.why())
            }
            None => Ok(()),
        }
    }

    /// Refuses a request to another host, in an action that says it changes nothing, by
    /// any method but GET or HEAD.
    fn may_send(&self, method: &str) -> Result<(), Error> {
        match self.reading_only {
            Some(OnlyReads::Action | OnlyReads::Check) if !matches!(method, "GET" | "HEAD") => {
                self.may_change()
            }
            _ => Ok(()),
        }
    }
}

pub(super) struct Context {
    /// `None` while a component is asked what it is, when it is granted nothing.
    running: Option<Running>,
    meter: Option<Arc<Meter>>,
}

fn not_granted<T>(why: impl Into<String>) -> Result<T, Error> {
    Err(Error::NotGranted(why.into()))
}

fn failed(why: impl std::fmt::Display) -> Error {
    Error::Failed(why.to_string())
}

/// The projects the call's grant names now, in the grant's order, read on `connection`: a
/// rename since the call began changes a name in place (IOF-386).
async fn granted_now(
    running: &Running,
    connection: &mut AnyConnection,
) -> Result<Vec<String>, Error> {
    let grants: Option<String> =
        sqlx::query_scalar("SELECT grants FROM plugins WHERE id = $1 AND generation = $2")
            .bind(running.id)
            .bind(running.generation)
            .fetch_optional(connection)
            .await
            .map_err(failed)?;
    match grants {
        // Only the plugins module writes it. One that can't be read grants nothing.
        Some(grants) => Ok(serde_json::from_str::<Grant>(&grants)
            .unwrap_or_default()
            .projects),
        None => not_granted("the plugin was turned off, stopped or changed during the call"),
    }
}

/// The name `project` has now, read on `connection`, so that what is written there in the
/// same transaction lands in the project the plugin is granted. A call names a project as
/// the grant named it when the call began. A rename since changes only its name, in place
/// in the grant, and any other change of the grant ends the call, so the project now at the
/// same place in the grant is the same one (IOF-386).
async fn named_now(
    running: &Running,
    connection: &mut AnyConnection,
    project: &str,
) -> Result<String, Error> {
    let not_this = || {
        not_granted(format!(
            "the plugin is not granted the project \"{project}\""
        ))
    };
    let Some(at) = running
        .grant
        .projects
        .iter()
        .position(|name| name == project)
    else {
        return not_this();
    };
    match granted_now(running, connection).await?.into_iter().nth(at) {
        Some(name) => Ok(name),
        None => not_this(),
    }
}

/// [`named_now`] for a project's keys, or `None` for the install's.
async fn keys_of(
    running: &Running,
    connection: &mut AnyConnection,
    project: Option<String>,
) -> Result<Option<String>, Error> {
    match project {
        Some(project) => Ok(Some(named_now(running, connection, &project).await?)),
        None => Ok(None),
    }
}

impl Context {
    pub(super) fn describing() -> Self {
        Self {
            running: None,
            meter: None,
        }
    }

    pub(super) fn running(running: Running) -> Self {
        Self {
            running: Some(running),
            meter: None,
        }
    }

    pub(super) fn meter(&mut self, meter: Arc<Meter>) {
        self.meter = Some(meter);
    }

    pub(super) fn has_clock(&self) -> bool {
        self.running
            .as_ref()
            .is_some_and(|running| running.grant.clock)
    }

    /// The call, once the plugin is seen to still be on and as it was when the call began.
    /// It is seen where what follows is done: a change's check takes its turn with the
    /// other changes, and a read's waits for none of them.
    async fn live(&self, changes: bool) -> Result<&Running, Error> {
        let Some(running) = &self.running else {
            return not_granted("a plugin is granted nothing while it is asked what it is");
        };
        let current: Option<i64> = sqlx::query_scalar(
            "SELECT 1 FROM plugins
             WHERE id = $1 AND generation = $2 AND enabled = 1 AND failure IS NULL",
        )
        .bind(running.id)
        .bind(running.generation)
        .fetch_optional(&mut *running.reading(changes).await.map_err(failed)?)
        .await
        .map_err(failed)?;
        match current {
            Some(_) => Ok(running),
            None => not_granted("the plugin was turned off, stopped or changed during the call"),
        }
    }

    /// As `live`, for what changes something.
    async fn changing(&self) -> Result<&Running, Error> {
        let running = self.live(true).await?;
        running.may_change()?;
        Ok(running)
    }

    /// As `changing`, for what changes more than the plugin's own storage.
    async fn changing_more(&self) -> Result<&Running, Error> {
        let running = self.changing().await?;
        if running.supplying {
            return not_granted("a field source changes nothing but its storage");
        }
        Ok(running)
    }

    /// The running call and the name `project` has now, read on a connection of its own.
    /// What writes in the project reads the name with [`named_now`] in its own transaction.
    async fn in_project(&self, project: &str, changes: bool) -> Result<(&Running, String), Error> {
        let running = self.live(changes).await?;
        let mut connection = running.reading(changes).await.map_err(failed)?;
        let name = named_now(running, &mut connection, project).await?;
        Ok((running, name))
    }

    /// The running call, if the plugin is granted storage, with how much.
    async fn storage(&self, changes: bool) -> Result<(&Running, u64), Error> {
        let running = if changes {
            self.changing().await?
        } else {
            self.live(false).await?
        };
        match running.grant.storage_bytes {
            Some(most) => Ok((running, most)),
            None => not_granted("the plugin is not granted storage"),
        }
    }

    /// The running call, if the plugin is granted the clock and timers.
    async fn clock(&self, changes: bool) -> Result<&Running, Error> {
        let running = if changes {
            self.changing_more().await?
        } else {
            self.live(false).await?
        };
        if !running.grant.clock {
            return not_granted("the plugin is not granted a clock and timers");
        }
        Ok(running)
    }

    async fn operate(
        &self,
        project: String,
        method: String,
        path: String,
        body: Option<String>,
    ) -> Result<Response, Error> {
        let changes = method != "GET";
        let (running, project) = self.in_project(&project, changes).await?;
        let method = Method::from_bytes(method.as_bytes()).map_err(failed)?;
        if changes {
            running.may_change()?;
        }
        if running.supplying && changes {
            return not_granted("a field source may only read the operator API");
        }
        if !path.starts_with("/v1/") {
            return Err(failed("an operation's path starts /v1/"));
        }
        let mut connection = running.reading(changes).await.map_err(failed)?;
        let caller = super::caller(&mut connection, running.id, &project)
            .await
            .map_err(failed)?;
        drop(connection);
        let Some(caller) = caller else {
            return not_granted(format!(
                "the plugin is not granted the project \"{project}\""
            ));
        };
        let router = crate::api::router_as_hosting(&running.plugins, caller, None);
        let mut request = Request::builder().method(method).uri(path);
        if body.is_some() {
            request = request.header(header::CONTENT_TYPE, "application/json");
        }
        let request = request
            .body(body.map_or_else(Body::empty, Body::from))
            .map_err(failed)?;
        let response = match router.oneshot(request).await {
            Ok(response) => response,
            Err(never) => match never {},
        };
        let status = response.status().as_u16();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .map_err(failed)?;
        Ok(Response {
            status,
            body: String::from_utf8_lossy(&body).into_owned(),
        })
    }

    async fn request(&self, request: HttpRequest) -> Result<HttpResponse, Error> {
        // The check reads the database, and the request that follows is the plugin's time.
        let running = self.operating(self.live(false)).await?;
        running.may_send(&request.method)?;
        let url = Url::parse(&request.url).map_err(failed)?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(failed("a request is http or https"));
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(failed("a URL can't hold a user name or a password"));
        }
        let host = url.host_str().unwrap_or_default().to_owned();
        let port = url.port_or_known_default();
        let granted = running.grant.hosts.iter().any(|entry| {
            host_entry(entry).is_some_and(|(name, only)| {
                name == host && only.is_none_or(|only| Some(only) == port)
            })
        });
        if !granted {
            return not_granted(format!(
                "the plugin is not granted the host {host}:{}",
                port.unwrap_or_default()
            ));
        }
        let client = CLIENT.as_ref().map_err(failed)?;
        let method = Method::from_bytes(request.method.as_bytes()).map_err(failed)?;
        let mut sent = client.request(method, url);
        for (name, value) in &request.headers {
            // The Host header would pick another site on the granted host's address.
            if !name.eq_ignore_ascii_case("host") {
                sent = sent.header(name, value);
            }
        }
        if let Some(body) = request.body {
            sent = sent.body(body);
        }
        // The plugin's own wait, and no longer than its call may still run, so that a service
        // that does not answer fails the request and does not stop the plugin.
        let given = request
            .timeout_ms
            .map(|most| Duration::from_millis(u64::from(most)));
        let left = self.meter.as_ref().map(|meter| meter.request_may_take());
        let most = match (given, left) {
            (Some(given), Some(left)) => Some(given.min(left)),
            (given, left) => given.or(left),
        };
        if let Some(most) = most {
            if most.is_zero() {
                return Err(failed("the call has no time left to wait for an answer"));
            }
            sent = sent.timeout(most);
        }
        // The URL is left out of an error, since it may carry a token.
        let unanswered = |error: reqwest::Error| match most {
            Some(most) if error.is_timeout() => {
                failed(format!("no answer came within its {} ms", most.as_millis()))
            }
            _ => failed(error.without_url()),
        };
        let mut response = sent.send().await.map_err(unanswered)?;
        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .filter_map(|(name, value)| {
                Some((name.as_str().to_owned(), value.to_str().ok()?.to_owned()))
            })
            .collect();
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(unanswered)? {
            body.extend_from_slice(&chunk);
            if u64::try_from(body.len()).unwrap_or(u64::MAX) > running.memory_bytes {
                return Err(failed(
                    "the answer is longer than the plugin's memory limit",
                ));
            }
        }
        Ok(HttpResponse {
            status,
            headers,
            body,
        })
    }
}

impl Context {
    /// Runs `work`, which waits on the server, such as its database, with the plugin's clock
    /// stopped, up to as long again as the call's time limit in all: the limit is for the
    /// plugin's own work and its requests, so a server that is busy does not stop the
    /// plugin, and one that loops on a host function is still stopped. Every host function
    /// that waits on the database goes through it, except `call`, whose wait the operator API
    /// holds to its own limits and which is not counted at all.
    async fn operating<T>(&self, work: impl Future<Output = T>) -> T {
        if let Some(meter) = &self.meter {
            meter.wait_starts();
        }
        let answer = work.await;
        if let Some(meter) = &self.meter {
            meter.wait_ends();
        }
        answer
    }

    async fn emit_operation(
        &self,
        project: String,
        event: String,
        data: String,
    ) -> Result<(), Error> {
        let running = self.changing_more().await?;
        if !running.grant.projects.contains(&project) {
            return not_granted(format!(
                "the plugin is not granted the project \"{project}\""
            ));
        }
        let named = !event.is_empty()
            && event
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte));
        if !named {
            return Err(failed(
                "an event's name has ASCII letters, digits, \"-\", \"_\" and \".\"",
            ));
        }
        let data: serde_json::Value =
            serde_json::from_str(&data).map_err(|error| failed(format!("not JSON: {error}")))?;
        let event_type = format!("plugin.{}.{event}", running.name);
        let now = (running.plugins.clock())();
        // Timed work's rows, which check-ins queue too.
        let mut transaction = running
            .plugins
            .pool()
            .begin(Turn::Work)
            .await
            .map_err(failed)?;
        let project = named_now(running, &mut transaction, &project).await?;
        crate::webhooks::emit(&mut transaction, &project, &event_type, data, now)
            .await
            .map_err(failed)?;
        transaction.commit().await.map_err(failed)
    }

    async fn storage_get_operation(
        &self,
        project: Option<String>,
        key: String,
    ) -> Result<Option<Vec<u8>>, Error> {
        let (running, _) = self.storage(false).await?;
        let mut transaction = running.plugins.reads().begin().await.map_err(failed)?;
        let project = keys_of(running, &mut transaction, project).await?;
        sqlx::query_scalar(
            "SELECT value FROM plugin_storage
             WHERE plugin = $1 AND coalesce(project, '') = coalesce($2, '') AND key = $3",
        )
        .bind(running.id)
        .bind(project)
        .bind(key)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(failed)
    }

    async fn storage_set_operation(
        &self,
        project: Option<String>,
        key: String,
        value: Vec<u8>,
    ) -> Result<(), Error> {
        let (running, most) = self.storage(true).await?;
        let mut transaction = running
            .plugins
            .pool()
            .begin(Turn::Work)
            .await
            .map_err(failed)?;
        // The plugin's row first, held to the end, so calls of a field source, which run
        // beside the plugin's others and on every copy, sum its storage one at a time. Not
        // `FOR UPDATE`, which would wait for every check-in that queued an event for it.
        let lock = format!(
            "SELECT id FROM plugins WHERE id = $1{}",
            for_no_key_update(&transaction)
        );
        sqlx::query(sqlx::AssertSqlSafe(lock))
            .bind(running.id)
            .execute(&mut *transaction)
            .await
            .map_err(failed)?;
        let project = keys_of(running, &mut transaction, project).await?;
        // What the plugin can reach counts: the install's keys and those of the projects it
        // is granted. A project's keys it isn't granted are kept, and count again once it is.
        let granted = json!(granted_now(running, &mut transaction).await?).to_string();
        let others: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT CAST(coalesce(sum(octet_length(key) + octet_length(value)), 0) AS BIGINT)
             FROM plugin_storage
             WHERE plugin = $1 AND (project IS NULL OR {})
               AND NOT (coalesce(project, '') = coalesce($3, '') AND key = $4)",
            in_list(&transaction, "project", "$2"),
        )))
        .bind(running.id)
        .bind(granted)
        .bind(&project)
        .bind(&key)
        .fetch_one(&mut *transaction)
        .await
        .map_err(failed)?;
        let held = u64::try_from(others)
            .unwrap_or_default()
            .saturating_add(u64::try_from(key.len() + value.len()).unwrap_or(u64::MAX));
        if held > most {
            return Err(failed(format!(
                "this would pass the plugin's storage of {most} bytes"
            )));
        }
        // The key is unique by the expression, as no project is named ''.
        sqlx::query(
            "INSERT INTO plugin_storage (plugin, project, key, value) VALUES ($1, $2, $3, $4)
             ON CONFLICT (plugin, (coalesce(project, '')), key)
             DO UPDATE SET value = excluded.value",
        )
        .bind(running.id)
        .bind(project)
        .bind(key)
        .bind(value)
        .execute(&mut *transaction)
        .await
        .map_err(failed)?;
        transaction.commit().await.map_err(failed)
    }

    async fn storage_delete_operation(
        &self,
        project: Option<String>,
        key: String,
    ) -> Result<(), Error> {
        let (running, _) = self.storage(true).await?;
        let mut transaction = running
            .plugins
            .pool()
            .begin(Turn::Work)
            .await
            .map_err(failed)?;
        let project = keys_of(running, &mut transaction, project).await?;
        sqlx::query(
            "DELETE FROM plugin_storage
             WHERE plugin = $1 AND coalesce(project, '') = coalesce($2, '') AND key = $3",
        )
        .bind(running.id)
        .bind(project)
        .bind(key)
        .execute(&mut *transaction)
        .await
        .map_err(failed)?;
        transaction.commit().await.map_err(failed)
    }

    async fn storage_keys_operation(&self, project: Option<String>) -> Result<Vec<String>, Error> {
        let (running, _) = self.storage(false).await?;
        let mut transaction = running.plugins.reads().begin().await.map_err(failed)?;
        let project = keys_of(running, &mut transaction, project).await?;
        sqlx::query_scalar(
            "SELECT key FROM plugin_storage
             WHERE plugin = $1 AND coalesce(project, '') = coalesce($2, '') ORDER BY key",
        )
        .bind(running.id)
        .bind(project)
        .fetch_all(&mut *transaction)
        .await
        .map_err(failed)
    }

    async fn now_operation(&self) -> Result<u64, Error> {
        let running = self.clock(false).await?;
        Ok(u64::try_from((running.plugins.clock())()).unwrap_or_default())
    }

    async fn set_timer_operation(&self, name: String, after_ms: u64) -> Result<(), Error> {
        let running = self.clock(true).await?;
        let now = (running.plugins.clock())();
        let due = now.saturating_add(i64::try_from(after_ms).unwrap_or(i64::MAX));
        // Deleted and inserted, so the timer set again has an ID of its own and the call
        // it was set from does not remove it.
        let mut transaction = running
            .plugins
            .pool()
            .begin(Turn::Work)
            .await
            .map_err(failed)?;
        sqlx::query("DELETE FROM plugin_timers WHERE plugin = $1 AND name = $2")
            .bind(running.id)
            .bind(&name)
            .execute(&mut *transaction)
            .await
            .map_err(failed)?;
        sqlx::query("INSERT INTO plugin_timers (plugin, name, due_at) VALUES ($1, $2, $3)")
            .bind(running.id)
            .bind(name)
            .bind(due)
            .execute(&mut *transaction)
            .await
            .map_err(failed)?;
        transaction.commit().await.map_err(failed)
    }

    async fn cancel_timer_operation(&self, name: String) -> Result<(), Error> {
        let running = self.clock(true).await?;
        let mut transaction = running
            .plugins
            .pool()
            .begin(Turn::Work)
            .await
            .map_err(failed)?;
        sqlx::query("DELETE FROM plugin_timers WHERE plugin = $1 AND name = $2")
            .bind(running.id)
            .bind(name)
            .execute(&mut *transaction)
            .await
            .map_err(failed)?;
        transaction.commit().await.map_err(failed)
    }
}

impl interface::Host for Context {
    async fn call(
        &mut self,
        project: String,
        method: String,
        path: String,
        body: Option<String>,
    ) -> Result<Response, Error> {
        // What the operation waits for, such as a decision hook, is not the plugin's time,
        // however long, as the operator API holds it to its own limits.
        let meter = self.meter.clone();
        if let Some(meter) = &meter {
            meter.operation_starts();
        }
        let answer = self.operate(project, method, path, body).await;
        if let Some(meter) = &meter {
            meter.operation_ends();
        }
        answer
    }

    async fn projects(&mut self) -> Vec<String> {
        self.running
            .as_ref()
            .map_or_else(Vec::new, |running| running.grant.projects.clone())
    }

    async fn settings(&mut self) -> Vec<(String, String)> {
        self.running
            .as_ref()
            .map_or_else(Vec::new, |running| running.settings.clone())
    }

    async fn log(&mut self, message: String) {
        let name = self
            .running
            .as_ref()
            .map_or("being installed", |running| running.name.as_str());
        eprintln!(
            "iof-server: plugin {name}: {}",
            shown(&message, LONGEST_LOG)
        );
    }

    async fn emit(&mut self, project: String, event: String, data: String) -> Result<(), Error> {
        self.operating(self.emit_operation(project, event, data))
            .await
    }

    async fn storage_get(
        &mut self,
        project: Option<String>,
        key: String,
    ) -> Result<Option<Vec<u8>>, Error> {
        self.operating(self.storage_get_operation(project, key))
            .await
    }

    async fn storage_set(
        &mut self,
        project: Option<String>,
        key: String,
        value: Vec<u8>,
    ) -> Result<(), Error> {
        self.operating(self.storage_set_operation(project, key, value))
            .await
    }

    async fn storage_delete(&mut self, project: Option<String>, key: String) -> Result<(), Error> {
        self.operating(self.storage_delete_operation(project, key))
            .await
    }

    async fn storage_keys(&mut self, project: Option<String>) -> Result<Vec<String>, Error> {
        self.operating(self.storage_keys_operation(project)).await
    }

    async fn now(&mut self) -> Result<u64, Error> {
        self.operating(self.now_operation()).await
    }

    async fn set_timer(&mut self, name: String, after_ms: u64) -> Result<(), Error> {
        self.operating(self.set_timer_operation(name, after_ms))
            .await
    }

    async fn cancel_timer(&mut self, name: String) -> Result<(), Error> {
        self.operating(self.cancel_timer_operation(name)).await
    }

    async fn fetch(&mut self, request: HttpRequest) -> Result<HttpResponse, Error> {
        self.request(request).await
    }
}
