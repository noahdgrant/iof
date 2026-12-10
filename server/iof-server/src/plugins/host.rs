//! What a running plugin can ask of the server: the functions of the interface's `host`,
//! each held to the plugin's grant (IOF-200). The grant is read again at each, so a plugin
//! turned off or changed while a call runs can do nothing more with it.

use std::sync::{Arc, LazyLock};

use axum::body::Body;
use axum::http::{Method, Request, header};
use reqwest::{Client, Url, redirect};
use tower::ServiceExt;

use super::sandbox::{Meter, interface};
use super::{Grant, Plugins, host_entry, shown};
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
    /// The call is a decision hook's, which may only read.
    pub deciding: bool,
    /// The most a response from outside may be: what the plugin could hold of it.
    pub memory_bytes: u64,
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
    async fn live(&self) -> Result<&Running, Error> {
        let Some(running) = &self.running else {
            return not_granted("a plugin is granted nothing while it is asked what it is");
        };
        let current: Option<i64> = sqlx::query_scalar(
            "SELECT 1 FROM plugins
             WHERE id = $1 AND generation = $2 AND enabled = 1 AND failure IS NULL",
        )
        .bind(running.id)
        .bind(running.generation)
        .fetch_optional(running.plugins.pool())
        .await
        .map_err(failed)?;
        match current {
            Some(_) => Ok(running),
            None => not_granted("the plugin was turned off, stopped or changed during the call"),
        }
    }

    /// As `live`, for what changes something.
    async fn changing(&self) -> Result<&Running, Error> {
        let running = self.live().await?;
        if running.deciding {
            return not_granted("a decision may only read");
        }
        Ok(running)
    }

    async fn in_project(&self, project: &str) -> Result<&Running, Error> {
        let running = self.live().await?;
        if !running.grant.projects.iter().any(|name| name == project) {
            return not_granted(format!(
                "the plugin is not granted the project \"{project}\""
            ));
        }
        Ok(running)
    }

    /// The running call, if the plugin is granted storage, with how much.
    async fn storage(&self, changes: bool) -> Result<(&Running, u64), Error> {
        let running = if changes {
            self.changing().await?
        } else {
            self.live().await?
        };
        match running.grant.storage_bytes {
            Some(most) => Ok((running, most)),
            None => not_granted("the plugin is not granted storage"),
        }
    }

    /// The running call, if the plugin is granted the clock and timers.
    async fn clock(&self, changes: bool) -> Result<&Running, Error> {
        let running = if changes {
            self.changing().await?
        } else {
            self.live().await?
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
        let running = self.in_project(&project).await?;
        let method = Method::from_bytes(method.as_bytes()).map_err(failed)?;
        if running.deciding && method != Method::GET {
            return not_granted("a decision may only read");
        }
        if !path.starts_with("/v1/") {
            return Err(failed("an operation's path starts /v1/"));
        }
        let mut connection = running.plugins.pool().acquire().await.map_err(failed)?;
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
        let running = self.live().await?;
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
        // The URL is left out of an error, since it may carry a token.
        let mut response = sent
            .send()
            .await
            .map_err(|error| failed(error.without_url()))?;
        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .filter_map(|(name, value)| {
                Some((name.as_str().to_owned(), value.to_str().ok()?.to_owned()))
            })
            .collect();
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|error| failed(error.without_url()))?
        {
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

impl interface::Host for Context {
    async fn call(
        &mut self,
        project: String,
        method: String,
        path: String,
        body: Option<String>,
    ) -> Result<Response, Error> {
        // What the operation waits for, such as a decision hook, is not the plugin's time.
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
        self.changing().await?;
        let running = self.in_project(&project).await?;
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
        let mut transaction = running.plugins.pool().begin().await.map_err(failed)?;
        crate::webhooks::emit(&mut transaction, &project, &event_type, data, now)
            .await
            .map_err(failed)?;
        transaction.commit().await.map_err(failed)
    }

    async fn storage_get(&mut self, key: String) -> Result<Option<Vec<u8>>, Error> {
        let (running, _) = self.storage(false).await?;
        sqlx::query_scalar("SELECT value FROM plugin_storage WHERE plugin = $1 AND key = $2")
            .bind(running.id)
            .bind(key)
            .fetch_optional(running.plugins.pool())
            .await
            .map_err(failed)
    }

    async fn storage_set(&mut self, key: String, value: Vec<u8>) -> Result<(), Error> {
        let (running, most) = self.storage(true).await?;
        let mut transaction = running.plugins.pool().begin().await.map_err(failed)?;
        let others: i64 = sqlx::query_scalar(
            "SELECT CAST(coalesce(sum(octet_length(key) + octet_length(value)), 0) AS BIGINT)
             FROM plugin_storage WHERE plugin = $1 AND key != $2",
        )
        .bind(running.id)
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
        sqlx::query(
            "INSERT INTO plugin_storage (plugin, key, value) VALUES ($1, $2, $3)
             ON CONFLICT (plugin, key) DO UPDATE SET value = excluded.value",
        )
        .bind(running.id)
        .bind(key)
        .bind(value)
        .execute(&mut *transaction)
        .await
        .map_err(failed)?;
        transaction.commit().await.map_err(failed)
    }

    async fn storage_delete(&mut self, key: String) -> Result<(), Error> {
        let (running, _) = self.storage(true).await?;
        sqlx::query("DELETE FROM plugin_storage WHERE plugin = $1 AND key = $2")
            .bind(running.id)
            .bind(key)
            .execute(running.plugins.pool())
            .await
            .map_err(failed)?;
        Ok(())
    }

    async fn storage_keys(&mut self) -> Result<Vec<String>, Error> {
        let (running, _) = self.storage(false).await?;
        sqlx::query_scalar("SELECT key FROM plugin_storage WHERE plugin = $1 ORDER BY key")
            .bind(running.id)
            .fetch_all(running.plugins.pool())
            .await
            .map_err(failed)
    }

    async fn now(&mut self) -> Result<u64, Error> {
        let running = self.clock(false).await?;
        Ok(u64::try_from((running.plugins.clock())()).unwrap_or_default())
    }

    async fn set_timer(&mut self, name: String, after_ms: u64) -> Result<(), Error> {
        let running = self.clock(true).await?;
        let now = (running.plugins.clock())();
        let due = now.saturating_add(i64::try_from(after_ms).unwrap_or(i64::MAX));
        // Deleted and inserted, so the timer set again has an ID of its own and the call
        // it was set from does not remove it.
        let mut transaction = running.plugins.pool().begin().await.map_err(failed)?;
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

    async fn cancel_timer(&mut self, name: String) -> Result<(), Error> {
        let running = self.clock(true).await?;
        sqlx::query("DELETE FROM plugin_timers WHERE plugin = $1 AND name = $2")
            .bind(running.id)
            .bind(name)
            .execute(running.plugins.pool())
            .await
            .map_err(failed)?;
        Ok(())
    }

    async fn fetch(&mut self, request: HttpRequest) -> Result<HttpResponse, Error> {
        self.request(request).await
    }
}
