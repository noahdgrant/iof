//! The web UI for operators (IOF-59, IOF-166): what the server does for the web application
//! that runs in a person's browser. See `design/ui.md`.
//!
//! `app` serves the application's files, `sign_in` signs a person in with OIDC (IOF-163) and
//! out, and `browser_api` gives the application the operator API as the person signed in, so
//! the application can do nothing the API can't and the API checks the person's access as it
//! checks a key's.
//!
//! A change carries a token derived from the session, and the session cookie is
//! `SameSite=Lax`, so another site cannot make a change in a signed-in person's name.
//!
//! A request's URL names the project it works in, as `?project=`, and leaves it out for the
//! default one. The choice is in the URL and not in a cookie, so choosing a project in one
//! tab can't move a change confirmed in another.

use std::sync::Arc;

use axum::Router;
use axum::http::{HeaderMap, HeaderValue, Uri, header};
use axum::response::Response;
use sha2::{Digest, Sha256};

use crate::database::Pool;

use crate::api::Clock;
use crate::config::Oidc;
use crate::decision_hooks;
use crate::keys::Caller;
use crate::oidc::Provider;
use crate::people;
use crate::plugins::{Options, Plugins};
use crate::projects;
use crate::signer::Credential;
use crate::webhooks::Registration;

mod app;
mod browser_api;
mod sign_in;

/// The cookie that holds a person's session token.
const SESSION: &str = "iof_session";

/// How long the server waits before it first retries a read from the OIDC provider.
const FIRST_RETRY_WAIT: std::time::Duration = std::time::Duration::from_millis(500);

/// Sign-in as the `[oidc]` table sets it up.
pub struct SignIn {
    provider: Provider,
    oidc: Oidc,
    webhooks: Option<Registration>,
    decision_hooks: decision_hooks::Settings,
    plugins: Option<Plugins>,
    refresh: std::time::Duration,
}

impl SignIn {
    /// Reads the client secret and sets up calls to the provider. `timeout` bounds each
    /// call; the server uses its request timeout. The server does not start when this
    /// fails.
    pub fn open(oidc: &Oidc, timeout: std::time::Duration) -> Result<Self, String> {
        let secret = Credential::read_named("OIDC client secret file", &oidc.client_secret_file)?;
        let provider = Provider::new(
            &oidc.issuer,
            &oidc.client_id,
            secret,
            &oidc.redirect_url,
            timeout,
            FIRST_RETRY_WAIT,
        )?;
        Ok(Self::new(provider, oidc.clone()))
    }

    /// Sign-in with `provider`, as `oidc` says.
    pub fn new(provider: Provider, oidc: Oidc) -> Self {
        Self {
            provider,
            oidc,
            webhooks: Some(Registration { allow_http: false }),
            decision_hooks: decision_hooks::Settings::default(),
            plugins: None,
            refresh: crate::config::DEFAULT_UI_REFRESH,
        }
    }

    /// How often a visible page of the web application reads what it shows again.
    pub fn refresh(mut self, every: std::time::Duration) -> Self {
        self.refresh = every;
        self
    }

    /// What may be registered as a decision hook through the application, and how one is asked.
    /// Without this call a hook is `https`.
    pub fn decision_hooks(mut self, settings: decision_hooks::Settings) -> Self {
        self.decision_hooks = settings;
        self
    }

    /// The plugin host the application manages. Its options then stand in place of `webhooks`
    /// and `decision_hooks`.
    pub fn plugins(mut self, plugins: Plugins) -> Self {
        self.plugins = Some(plugins);
        self
    }

    /// What may be registered as a webhook through the application; `None` when webhooks are
    /// off. Without this call they are on, for https endpoints.
    pub fn webhooks(mut self, registration: Option<Registration>) -> Self {
        self.webhooks = registration;
        self
    }
}

#[derive(Clone)]
struct Ui {
    pool: Pool,
    clock: Clock,
    sign_in: Option<Arc<SignIn>>,
    plugins: Plugins,
}

/// The host the application's calls are served with: the one sign-in was given, or one of
/// their own.
fn host(pool: &Pool, restore_on_enable: bool, clock: &Clock, sign_in: Option<&SignIn>) -> Plugins {
    if let Some(plugins) = sign_in.and_then(|sign_in| sign_in.plugins.clone()) {
        return plugins;
    }
    let mapped_projects = sign_in
        .iter()
        .flat_map(|sign_in| &sign_in.oidc.map)
        .map(|entry| entry.project.clone())
        .collect();
    let options = Options {
        restore_on_enable,
        mapped_projects,
        webhooks: sign_in.and_then(|sign_in| sign_in.webhooks),
        decision_hooks: sign_in
            .map(|sign_in| sign_in.decision_hooks)
            .unwrap_or_default(),
        sources: Default::default(),
        signing: Default::default(),
    };
    Plugins::new(pool.clone(), clock.clone(), options)
}

/// The routes that serve `files` as the web application, from `/`. The server serves the
/// one it was built with. Every page says so when the install is `not_for_production`.
pub fn app_router(files: &'static [app::File], not_for_production: bool) -> Router {
    app::router(files, not_for_production)
}

/// The UI's routes. Without `sign_in`, the application's sign-in page says sign-in is off.
pub fn router(
    pool: Pool,
    restore_on_enable: bool,
    clock: Clock,
    sign_in: Option<Arc<SignIn>>,
    not_for_production: bool,
) -> Router {
    let plugins = host(&pool, restore_on_enable, &clock, sign_in.as_deref());
    let ui = Ui {
        plugins,
        pool,
        clock,
        sign_in,
    };
    Router::new()
        .merge(sign_in::routes())
        .merge(browser_api::routes())
        .with_state(ui)
        .merge(app_router(app::BUILT, not_for_production))
}

/// What an answer that is no page of the application may load: nothing.
const LOADS_NOTHING: &str = "default-src 'none'; frame-ancestors 'none'; base-uri 'none'";

/// `response` with the headers every answer of the UI carries: it is cached as `cache` says,
/// loads only what `policy` allows, and is neither framed, sniffed nor sent on as a referrer.
fn secured(mut response: Response, cache: &str, policy: &str) -> Response {
    let headers = response.headers_mut();
    for (name, value) in [
        (header::CACHE_CONTROL, cache),
        (header::CONTENT_SECURITY_POLICY, policy),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::X_FRAME_OPTIONS, "DENY"),
    ] {
        // Each is this module's own words, or base64.
        if let Ok(value) = HeaderValue::from_str(value) {
            headers.insert(name, value);
        }
    }
    response
}

/// An answer about this request alone, which is not cached and may load nothing.
fn private(response: Response) -> Response {
    secured(response, "no-store", LOADS_NOTHING)
}

/// The value of the cookie `name`, if the request carries it.
fn cookie_value<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value)
}

/// A signed-in person: who they are to the API in the project the request names, their
/// session token and the projects they can act in.
struct Session {
    caller: Caller,
    token: String,
    projects: Vec<String>,
    /// The default project's name now, which a page that names no project is of.
    default_project: String,
    /// The rollout schedules plugin is on in the project, so its page is offered.
    schedules: bool,
}

impl Session {
    /// The token each change carries: derived from the session token, which another site
    /// cannot read, so it cannot make a request that passes.
    fn csrf(&self) -> String {
        hex::encode(Sha256::digest(format!("iof-ui-form {}", self.token)))
    }
}

/// Why a request has no session to act in.
enum Unanswered {
    /// It carries no live session.
    SignedOut,
    /// A system admin named a project that does not exist.
    NoProject(String),
    Failed(String),
}

fn failed(error: impl std::fmt::Display) -> Unanswered {
    Unanswered::Failed(error.to_string())
}

impl Ui {
    /// The person whose live session the request carries, standing in the project its URL
    /// names.
    async fn find_session(&self, headers: &HeaderMap, uri: &Uri) -> Result<Session, Unanswered> {
        let token = cookie_value(headers, SESSION).ok_or(Unanswered::SignedOut)?;
        // It only reads, with no turn, on a connection for authentication: beside the
        // requests, so it waits for no change or check-in to be served.
        let mut tries = self.pool.authentication_tries();
        loop {
            let mut connection = self.pool.authenticating().await.map_err(failed)?;
            let read = self.read_session(&mut connection, token, uri).await;
            // A connection is not pinged before it is lent: one found broken is put aside.
            if matches!(read, Err(Unanswered::Failed(_)))
                && tries > 0
                && crate::database::broken(connection).await
            {
                tries -= 1;
                continue;
            }
            return read;
        }
    }

    /// As [`Self::find_session`], on `connection`.
    async fn read_session(
        &self,
        connection: &mut sqlx::AnyConnection,
        token: &str,
        uri: &Uri,
    ) -> Result<Session, Unanswered> {
        let default = projects::default_name(&mut *connection)
            .await
            .map_err(failed)?;
        // A project's name needs no escaping in a URL, so any other text names none.
        let project = named_project(uri).unwrap_or(&default);
        let caller = people::session_in(&mut *connection, token, project, (self.clock)())
            .await
            .map_err(failed)?
            .ok_or(Unanswered::SignedOut)?;
        let listed = if caller.system_admin {
            projects::list(&mut *connection).await
        } else {
            projects::of_person(&mut *connection, caller.id).await
        }
        .map_err(failed)?;
        let schedules =
            crate::plugins::is_on_in(&mut *connection, crate::plugins::ROLLOUT_SCHEDULES, project)
                .await
                .map_err(failed)?;
        let session = Session {
            projects: listed.into_iter().map(|project| project.name).collect(),
            default_project: default,
            caller,
            token: token.to_owned(),
            schedules,
        };
        // Only a system admin is told that a project does not exist; anyone else is
        // refused as for one they have no role in.
        if session.caller.system_admin && !session.projects.contains(&session.caller.project) {
            let message = format!("no project is named \"{}\"", session.caller.project);
            return Err(Unanswered::NoProject(message));
        }
        Ok(session)
    }
}

/// The project a URL's query names.
fn named_project(uri: &Uri) -> Option<&str> {
    uri.query()?
        .split('&')
        .find_map(|pair| pair.strip_prefix("project="))
}
