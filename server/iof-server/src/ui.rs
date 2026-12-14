//! The web UI for operators (IOF-59, IOF-166): HTML pages rendered by the server, with one
//! stylesheet and no JavaScript, under `/ui`. See `design/ui.md`.
//!
//! People sign in with OIDC (IOF-163); see `oidc` and `people`. Every page reads, and every
//! change is made, by calling the operator API's own routes in this process as the person
//! signed in (`api::router_as`), so the UI can do nothing the API can't and the API checks
//! the person's access as it checks a key's. A change is shown for confirmation first, one
//! to a flag with the number of devices it reaches, and made only when it is confirmed.
//! The pages for the groups and devices are in `fleet`, those for roles, teams, owners and
//! access in `access`, those for webhooks in `webhooks`, that for decision hooks in `hooks`,
//! the stale flags report in `stale`, and the forms and what they post in `forms`. The web
//! application that will replace these pages is served by `app` and calls the API through
//! `browser_api`.
//!
//! Forms carry a token derived from the session, and the session cookie is `SameSite=Lax`,
//! so another site cannot make a change in a signed-in person's name.
//!
//! A page's URL and each form's action name the project it works in, as `?project=`, and
//! leave it out for the default one. The choice is in the URL and not in a cookie, so
//! choosing a project in one tab can't move a change confirmed in another.

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::rejection::QueryRejection;
use axum::extract::{DefaultBodyLimit, Form, Path, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::AnyPool;
use tower::ServiceExt;

use crate::api::{self, Clock};
use crate::config::Oidc;
use crate::decision_hooks;
use crate::keys::{Caller, DEFAULT_PROJECT};
use crate::oidc::Provider;
use crate::people;
use crate::plugins::{Options, Plugins};
use crate::projects;
use crate::resolve;
use crate::roles::{self, Permission};
use crate::signer::Credential;
use crate::webhooks::Registration;

mod access;
mod app;
mod browser_api;
mod fields;
mod fleet;
mod forms;
mod hooks;
mod install;
mod plugins;
mod schedules;
mod stale;
mod webhooks;

/// The cookie that holds a person's session token.
const SESSION: &str = "iof_session";
/// The cookie that ties a sign-in under way to the browser that began it.
const SIGN_IN: &str = "iof_sign_in";
/// The cookie that holds the page of the web application a sign-in under way returns to.
const RETURN: &str = "iof_return";
/// The longest path a sign-in returns to, which fits in a cookie.
const LONGEST_RETURN: usize = 2048;
/// The cookie that holds the choice of light or dark, which a browser keeps for a year.
const THEME: &str = "iof_theme";
const THEME_SECONDS: u64 = 31_536_000;

/// The UI's one stylesheet, served at `/ui/style.css`.
const STYLE: &str = include_str!("ui/style.css");

/// The logo and the favicon, from `docs/assets` through the crate's `assets` link, so the UI
/// shows the files the README does and `cargo package` finds them inside the crate.
const LOGO_LIGHT: &[u8] = include_bytes!("../assets/logo-light.svg");
const LOGO_DARK: &[u8] = include_bytes!("../assets/logo-dark.svg");
const FAVICON: &[u8] = include_bytes!("../assets/favicon.ico");

/// The logo as a link to `href`, in both themes: the stylesheet shows the one that suits the
/// theme, whether the person chose it or their browser prefers it.
fn logo(href: &str) -> String {
    format!(
        "<a class=\"brand\" href=\"{href}\">\
         <img class=\"logo-light\" src=\"/ui/logo-light.svg\" alt=\"IoF\" width=\"88\" height=\"40\">\
         <img class=\"logo-dark\" src=\"/ui/logo-dark.svg\" alt=\"IoF\" width=\"88\" height=\"40\"></a>"
    )
}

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

    /// What may be registered as a decision hook through the pages, and how one is asked.
    /// Without this call a hook is `https`.
    pub fn decision_hooks(mut self, settings: decision_hooks::Settings) -> Self {
        self.decision_hooks = settings;
        self
    }

    /// The plugin host the pages manage. Its options then stand in place of `webhooks`
    /// and `decision_hooks`.
    pub fn plugins(mut self, plugins: Plugins) -> Self {
        self.plugins = Some(plugins);
        self
    }

    /// What may be registered as a webhook through the pages; `None` when webhooks are
    /// off. Without this call they are on, for https endpoints.
    pub fn webhooks(mut self, registration: Option<Registration>) -> Self {
        self.webhooks = registration;
        self
    }
}

#[derive(Clone)]
struct Ui {
    pool: AnyPool,
    clock: Clock,
    sign_in: Option<Arc<SignIn>>,
    plugins: Plugins,
}

/// The host the pages' operations are served with: the one sign-in was given, or one of
/// their own.
fn host(pool: &AnyPool, restore_on_lift: bool, clock: &Clock, sign_in: Option<&SignIn>) -> Plugins {
    if let Some(plugins) = sign_in.and_then(|sign_in| sign_in.plugins.clone()) {
        return plugins;
    }
    let mapped_roles = sign_in
        .iter()
        .flat_map(|sign_in| &sign_in.oidc.map)
        .map(|entry| (entry.project().to_owned(), entry.role.clone()))
        .collect();
    let options = Options {
        restore_on_lift,
        mapped_roles,
        webhooks: sign_in.and_then(|sign_in| sign_in.webhooks),
        decision_hooks: sign_in
            .map(|sign_in| sign_in.decision_hooks)
            .unwrap_or_default(),
        sources: Default::default(),
    };
    Plugins::new(pool.clone(), clock.clone(), options)
}

/// The routes that serve `files` as the web application, from `/`. The server serves the
/// one it was built with.
pub fn app_router(files: &'static [app::File]) -> Router {
    app::router(files)
}

/// The UI's routes. Without `sign_in`, the sign-in page says sign-in is off and every
/// other page sends the browser there.
pub fn router(
    pool: AnyPool,
    restore_on_lift: bool,
    clock: Clock,
    sign_in: Option<Arc<SignIn>>,
) -> Router {
    let plugins = host(&pool, restore_on_lift, &clock, sign_in.as_deref());
    let ui = Ui {
        plugins,
        pool,
        clock,
        sign_in,
    };
    Router::new()
        .route("/ui", get(|| async { see_other("/ui/flags", None) }))
        .route("/ui/style.css", get(style))
        .route(
            "/ui/logo-light.svg",
            get(|| asset("image/svg+xml", LOGO_LIGHT)),
        )
        .route(
            "/ui/logo-dark.svg",
            get(|| asset("image/svg+xml", LOGO_DARK)),
        )
        .route("/ui/favicon.ico", get(|| asset("image/x-icon", FAVICON)))
        .route("/ui/sign-in", get(sign_in_page))
        .route("/sign-in/start", get(start_sign_in))
        .route("/callback", get(callback))
        .route("/sign-out", post(sign_out))
        .route("/ui/theme", post(set_theme))
        .route("/ui/flags", get(flags_page))
        .route("/ui/flags/{name}/change", post(change))
        .route("/ui/stale", get(stale::stale_page))
        .route("/ui/groups", get(fleet::groups_page))
        .route("/ui/devices", get(fleet::devices_page))
        .route("/ui/devices/{id}", get(fleet::device_page))
        .route("/ui/change-log", get(change_log_page))
        .route("/ui/fields", get(fields::fields_page))
        .route("/ui/schedules", get(schedules::schedules_page))
        .merge(access::routes())
        .merge(browser_api::routes())
        .route("/ui/projects", get(install::projects_page))
        // A plugin's file is far larger than any other form, so only the server's own
        // `max_body_bytes` bounds it, here and on its confirmation.
        .route(
            "/ui/plugins",
            get(plugins::plugins_page)
                .post(plugins::install)
                .layer(DefaultBodyLimit::disable()),
        )
        .route("/ui/plugins/{name}", get(plugins::plugin_page))
        .route("/ui/webhooks", get(webhooks::webhooks_page))
        .route("/ui/webhooks/{id}", get(webhooks::deliveries_page))
        .route("/ui/decision-hooks", get(hooks::hooks_page))
        .with_state(ui)
        .merge(app_router(app::BUILT))
}

// Pages and their parts.

/// `text` with the characters HTML gives a meaning replaced, so it is shown as written.
fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            other => escaped.push(other),
        }
    }
    escaped
}

/// `text` as one URL path segment: every byte but the unreserved ones percent-encoded.
fn segment(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

/// Unix milliseconds as a UTC date and time, `2026-12-01 00:00:00 UTC`.
fn time(milliseconds: i64) -> String {
    let seconds = milliseconds.div_euclid(1000);
    let (days, of_day) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    // Howard Hinnant's days-to-civil algorithm.
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let of_era = shifted - era * 146_097;
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let day_of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02} UTC",
        of_day / 3600,
        of_day % 3600 / 60,
        of_day % 60
    )
}

/// The headers every UI answer carries: nothing is cached, framed, sniffed or sent on as
/// a referrer, and the page may load only its own stylesheet and post only to this server.
fn secured(mut response: Response) -> Response {
    let headers = response.headers_mut();
    for (name, value) in [
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; style-src 'self'; img-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'",
        ),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::CACHE_CONTROL, "no-store"),
        (header::X_FRAME_OPTIONS, "DENY"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    response
}

/// The look the person chose: light, dark, or the browser's own preference.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Theme {
    Auto,
    Light,
    Dark,
}

impl Theme {
    const ALL: [(Theme, &'static str, &'static str); 3] = [
        (Theme::Auto, "auto", "Auto"),
        (Theme::Light, "light", "Light"),
        (Theme::Dark, "dark", "Dark"),
    ];

    /// The theme a cookie value names; any other text is no choice.
    fn named(text: &str) -> Self {
        Self::ALL
            .iter()
            .find(|(_, name, _)| *name == text)
            .map_or(Theme::Auto, |(theme, ..)| *theme)
    }

    /// The class the page carries for it, which `style.css` answers.
    fn class(self) -> &'static str {
        match self {
            Theme::Auto => "",
            Theme::Light => " class=\"light\"",
            Theme::Dark => " class=\"dark\"",
        }
    }
}

/// A small label for a state. `kind` is `good`, `warn`, `crit` or `neutral`; `text` is
/// already escaped.
fn badge(kind: &str, text: &str) -> String {
    format!("<span class=\"badge {kind}\">{text}</span>")
}

/// A state the API names, such as a flag's report or what it resolves to, as a badge.
fn state_badge(state: &str) -> String {
    let kind = match state {
        "on" | "confirmed" => "good",
        "on_trial" | "pending" | "made_default" | "deprecated" => "warn",
        "killed" | "reverted" | "refused" => "crit",
        _ => "neutral",
    };
    badge(kind, &escape(state).replace('_', " "))
}

/// A button, secondary unless its label says it goes on (`Review`, `Confirm`) or takes
/// something away (`Delete`, `Kill`, `Remove`, `Revoke`, `Stop`).
fn button(label: &str) -> String {
    let kind = if ["Review", "Confirm"].contains(&label) {
        " class=\"primary\""
    } else if ["Delete", "Kill", "Remove", "Retire", "Revoke", "Stop"]
        .iter()
        .any(|word| label.starts_with(word))
    {
        " class=\"danger\""
    } else {
        ""
    };
    format!("<button{kind}>{label}</button>")
}

/// The navigation rail's links, a section's heading and then the links under it.
fn rail(session: &Session) -> String {
    let current = session.here.split('?').next().unwrap_or_default();
    let link = |path: &str, label: &str, project: bool| {
        let href = if project {
            session.href(path)
        } else {
            path.to_owned()
        };
        let here = if current == path {
            " aria-current=\"page\""
        } else {
            ""
        };
        format!("<a href=\"{href}\"{here}>{label}</a>")
    };
    let caller = &session.caller;
    let admin = roles::admin(caller)
        .and_then(|()| roles::unlimited(caller))
        .is_ok();
    let mut links: Vec<String> = [
        ("/ui/flags", "Flags", true),
        (
            "/ui/stale",
            "Stale flags",
            roles::has(caller, Permission::DevicesRead),
        ),
        ("/ui/devices", "Devices", true),
        ("/ui/groups", "Groups", true),
        ("/ui/fields", "Fields", true),
        ("/ui/schedules", "Schedules", session.schedules),
        ("/ui/change-log", "Change log", true),
    ]
    .iter()
    .filter(|(.., shown)| *shown)
    .map(|(path, label, _)| link(path, label, true))
    .collect();
    // What only a project's admins manage.
    if admin {
        links.push(link("/ui/webhooks", "Webhooks", true));
        links.push(link("/ui/decision-hooks", "Decision hooks", true));
    }
    links.push("<p class=\"nav-section\">Access</p>".to_owned());
    for (path, label) in [
        ("/ui/access", "Access"),
        ("/ui/teams", "Teams"),
        ("/ui/roles", "Roles"),
    ] {
        links.push(link(path, label, true));
    }
    if caller.install_admin {
        links.push("<p class=\"nav-section\">Install</p>".to_owned());
        links.push(link("/ui/projects", "Projects", false));
        links.push(link("/ui/plugins", "Plugins", false));
    }
    format!("<nav aria-label=\"Pages\">{}</nav>", links.concat())
}

/// The top bar: who is signed in, the light and dark switch, and the sign-out button.
fn top_bar(session: &Session) -> String {
    let role = session
        .caller
        .role
        .as_ref()
        .map_or("no role".to_owned(), |role| escape(role.as_str()));
    let own = if session.caller.own_flags {
        ", own flags only"
    } else {
        ""
    };
    let limited = session
        .caller
        .groups
        .as_ref()
        .map(|groups| format!(", limited to {}", escape(&groups.join(", "))))
        .unwrap_or_default();
    // A page that answers a POST has no address the browser can return to: it holds a pending
    // change or a secret shown once, so it offers no switch, and the cookie's look still applies.
    let switch = if session.answers_post {
        String::new()
    } else {
        theme_switch(session)
    };
    format!(
        "<header class=\"topbar\">{}<span class=\"who\">{} ({role}{limited}{own})</span>{switch}\
         <form method=\"post\" action=\"{}\">{}{}</form></header>",
        logo(&session.href("/ui/flags")),
        escape(&session.caller.name),
        session.href("/sign-out"),
        session.csrf_field(),
        button("Sign out"),
    )
}

/// The routes that take a POST and have no page to GET: where a change is confirmed. A route
/// that is also a page, such as the plugin install, marks its session `answers_post` itself.
fn answers_a_post(here: &str) -> bool {
    let path = here.split('?').next().unwrap_or_default();
    path == "/ui/change"
        || path
            .strip_prefix("/ui/flags/")
            .is_some_and(|rest| rest.ends_with("/change"))
}

/// The light and dark switch, which returns to the page it was made on.
fn theme_switch(session: &Session) -> String {
    let choices: String = Theme::ALL
        .iter()
        .map(|(theme, name, label)| {
            let pressed = if *theme == session.theme { "true" } else { "false" };
            format!("<button name=\"theme\" value=\"{name}\" aria-pressed=\"{pressed}\">{label}</button>")
        })
        .collect();
    format!(
        "<form class=\"theme\" method=\"post\" action=\"/ui/theme\" role=\"group\" aria-label=\"Theme\">\
         <input type=\"hidden\" name=\"back\" value=\"{}\">{choices}</form>",
        escape(&session.here),
    )
}

/// A whole page. `signed_in` adds the navigation rail, the top bar and the sign-out button;
/// a page with no one signed in is the sheet alone.
fn page(status: StatusCode, title: &str, signed_in: Option<&Session>, body: &str) -> Response {
    let sheet = format!(
        "<main class=\"sheet\"><h1>{}</h1>{body}</main>",
        escape(title)
    );
    let theme = signed_in.map_or(Theme::Auto, |session| session.theme);
    let shell = match signed_in {
        Some(session) => format!(
            "<div class=\"shell\"><aside class=\"rail\">{}{}</aside>\
             <div class=\"column\">{}{sheet}</div></div>",
            session.switcher(),
            rail(session),
            top_bar(session),
        ),
        None => format!("<div class=\"bare\">{}{sheet}</div>", logo("/ui/flags")),
    };
    let html = format!(
        "<!DOCTYPE html>\n<html lang=\"en\"{}><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>{} · IoF</title><link rel=\"icon\" href=\"/ui/favicon.ico\">\
         <link rel=\"stylesheet\" href=\"/ui/style.css\"></head>\
         <body>{shell}</body></html>\n",
        theme.class(),
        escape(title),
    );
    secured(
        (
            status,
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            html,
        )
            .into_response(),
    )
}

/// A page that says what went wrong.
fn problem(status: StatusCode, signed_in: Option<&Session>, message: &str) -> Response {
    page(
        status,
        "Not done",
        signed_in,
        &format!("<p class=\"problem\">{}</p>", escape(message)),
    )
}

/// A 303 to `location`, setting `cookie` when one is given.
fn see_other(location: &str, cookie: Option<String>) -> Response {
    let mut response =
        secured((StatusCode::SEE_OTHER, [(header::LOCATION, location)]).into_response());
    if let Some(cookie) = cookie {
        add_cookie(&mut response, &cookie);
    }
    response
}

fn add_cookie(response: &mut Response, cookie: &str) {
    if let Ok(value) = HeaderValue::from_str(cookie) {
        response.headers_mut().append(header::SET_COOKIE, value);
    }
}

/// A cookie for the UI's paths only, out of reach of scripts and other sites' posts.
fn cookie(name: &str, value: &str, max_age_seconds: u64) -> String {
    format!("{name}={value}; Path=/; Max-Age={max_age_seconds}; HttpOnly; Secure; SameSite=Lax")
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

async fn asset(content_type: &'static str, bytes: &'static [u8]) -> Response {
    secured(([(header::CONTENT_TYPE, content_type)], bytes).into_response())
}

async fn style() -> Response {
    secured(([(header::CONTENT_TYPE, "text/css; charset=utf-8")], STYLE).into_response())
}

// Sessions.

/// A signed-in person: who they are to the API in the project the request names, their
/// session token and the projects they can act in.
struct Session {
    caller: Caller,
    token: String,
    projects: Vec<String>,
    /// The rollout schedules plugin is on in the project, so its page is offered.
    schedules: bool,
    /// The look the person chose, and the page they are on, which the switch returns to.
    theme: Theme,
    here: String,
    /// The page answers a POST, so it has no address to return to and offers no theme switch.
    answers_post: bool,
}

impl Session {
    /// The token each form carries: derived from the session token, which another site
    /// cannot read, so it cannot make a form that passes.
    fn csrf(&self) -> String {
        hex::encode(Sha256::digest(format!("iof-ui-form {}", self.token)))
    }

    /// `path`, in the session's project.
    fn href(&self, path: &str) -> String {
        in_project(path, &self.caller.project)
    }

    /// The links to the person's other projects, when there is more than the default one to
    /// choose from.
    fn switcher(&self) -> String {
        let current = &self.caller.project;
        if current == DEFAULT_PROJECT && self.projects.iter().all(|name| name == DEFAULT_PROJECT) {
            return String::new();
        }
        let links: String = self
            .projects
            .iter()
            .map(|name| {
                let shown = escape(name);
                if name == current {
                    format!("<strong aria-current=\"true\">{shown}</strong>")
                } else {
                    format!("<a href=\"{}\">{shown}</a>", in_project("/ui/flags", name))
                }
            })
            .collect();
        format!("<div class=\"projects\"><p class=\"nav-section\">Project</p>{links}</div>")
    }

    fn csrf_field(&self) -> String {
        format!(
            "<input type=\"hidden\" name=\"csrf\" value=\"{}\">",
            self.csrf()
        )
    }
}

/// Why a request has no session to act in.
enum Unanswered {
    /// It carries no live session.
    SignedOut,
    /// An install admin named a project that does not exist.
    NoProject(String),
    Failed(String),
}

fn failed(error: impl std::fmt::Display) -> Unanswered {
    Unanswered::Failed(error.to_string())
}

impl Ui {
    /// The person whose live session the request carries, standing in the project its URL
    /// names, or the page that sends the browser to sign in or says why not.
    async fn session(&self, headers: &HeaderMap, uri: &Uri) -> Result<Session, Response> {
        self.find_session(headers, uri)
            .await
            .map_err(|unanswered| match unanswered {
                Unanswered::SignedOut => see_other("/ui/sign-in", None),
                Unanswered::NoProject(message) => problem(StatusCode::NOT_FOUND, None, &message),
                Unanswered::Failed(message) => internal(&message),
            })
    }

    /// The person whose live session the request carries, standing in the project its URL
    /// names.
    async fn find_session(&self, headers: &HeaderMap, uri: &Uri) -> Result<Session, Unanswered> {
        let token = cookie_value(headers, SESSION).ok_or(Unanswered::SignedOut)?;
        let mut connection = self.pool.acquire().await.map_err(failed)?;
        // A project's name needs no escaping in a URL, so any other text names none.
        let project = named_project(uri).unwrap_or(DEFAULT_PROJECT);
        let caller = people::session_in(&mut connection, token, project, (self.clock)())
            .await
            .map_err(failed)?
            .ok_or(Unanswered::SignedOut)?;
        let listed = if caller.install_admin {
            projects::list(&mut connection).await
        } else {
            projects::of_person(&mut connection, caller.id).await
        }
        .map_err(failed)?;
        let schedules =
            crate::plugins::is_on_in(&mut connection, crate::plugins::ROLLOUT_SCHEDULES, project)
                .await
                .map_err(failed)?;
        let session = Session {
            projects: listed.into_iter().map(|project| project.name).collect(),
            caller,
            token: token.to_owned(),
            schedules,
            theme: Theme::named(cookie_value(headers, THEME).unwrap_or_default()),
            here: uri
                .path_and_query()
                .map_or_else(|| uri.path().to_owned(), ToString::to_string),
            answers_post: answers_a_post(uri.path()),
        };
        // Only an install admin is told that a project does not exist; anyone else is
        // refused as for one they have no role in.
        if session.caller.install_admin && !session.projects.contains(&session.caller.project) {
            let message = format!("no project is named \"{}\"", session.caller.project);
            return Err(Unanswered::NoProject(message));
        }
        Ok(session)
    }

    /// As `session`, for a page. A person who has no role in the default project, and asked
    /// for no other, is sent to the first one they have a role in.
    async fn reading(&self, headers: &HeaderMap, uri: &Uri) -> Result<Session, Response> {
        let session = self.session(headers, uri).await?;
        if named_project(uri).is_none()
            && session.caller.role.is_none()
            && let Some(first) = session.projects.first()
        {
            return Err(see_other(&in_project(uri.path(), first), None));
        }
        Ok(session)
    }

    /// Calls an operator API route as the signed-in person, and returns its answer, or
    /// its status and error sentence.
    async fn call(
        &self,
        session: &Session,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value, (StatusCode, String)> {
        let router =
            api::router_as_hosting(&self.plugins, session.caller.clone(), Some(&session.token));
        let request = Request::builder().method(method).uri(path);
        let request = match body {
            Some(body) => request
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string())),
            None => request.body(Body::empty()),
        }
        .map_err(|error| (StatusCode::BAD_REQUEST, error.to_string()))?;
        let response = router
            .oneshot(request)
            .await
            .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
        let answer: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        if status.is_success() {
            Ok(answer)
        } else {
            let message = answer["error"]
                .as_str()
                .unwrap_or("the API refused the request")
                .to_owned();
            Err((status, message))
        }
    }

    /// Reads an operator API route for a page, or answers with the page that says why not.
    async fn read(&self, session: &Session, path: &str) -> Result<Value, Response> {
        self.call(session, Method::GET, path, None)
            .await
            .map_err(|(status, message)| problem(status, Some(session), &message))
    }
}

/// The project a URL's query names.
fn named_project(uri: &Uri) -> Option<&str> {
    uri.query()?
        .split('&')
        .find_map(|pair| pair.strip_prefix("project="))
}

/// `path`, which has no query, in `project`.
fn in_project(path: &str, project: &str) -> String {
    if project == DEFAULT_PROJECT {
        path.to_owned()
    } else {
        format!("{path}?project={}", segment(project))
    }
}

fn internal(error: &dyn std::fmt::Display) -> Response {
    eprintln!("iof-server: web UI: {error}");
    problem(
        StatusCode::INTERNAL_SERVER_ERROR,
        None,
        "the server could not complete the request; see its log",
    )
}

// Sign-in: IOF-163, IOF-164.

async fn sign_in_page(State(ui): State<Ui>) -> Response {
    let body = match ui.sign_in {
        Some(_) => "<p><a class=\"button primary\" href=\"/sign-in/start\">Sign in</a></p>",
        None => {
            "<p>Sign-in to the web UI is off on this server: its configuration has no \
             <code>[oidc]</code> table. Operator keys still work with the API and \
             <code>iof</code>.</p>"
        }
    };
    page(StatusCode::OK, "Sign in", None, body)
}

#[derive(Deserialize)]
struct Start {
    /// The page of the web application to return to.
    next: Option<String>,
}

/// `path` if it is a page of the web application, so a sign-in sends the browser nowhere
/// else.
fn returnable(path: &str) -> Option<&str> {
    let plain = path.len() <= LONGEST_RETURN && path.bytes().all(|byte| byte.is_ascii_graphic());
    (app::is_page(path) && plain).then_some(path)
}

/// Sends the browser to the provider, remembering the sign-in for as long as a session
/// would last.
async fn start_sign_in(State(ui): State<Ui>, headers: HeaderMap, uri: Uri) -> Response {
    let Some(sign_in) = ui.sign_in.clone() else {
        return see_other("/ui/sign-in", None);
    };
    let start = match sign_in.provider.start().await {
        Ok(start) => start,
        Err(message) => {
            eprintln!("iof-server: web UI sign-in: {message}");
            return problem(
                StatusCode::BAD_GATEWAY,
                None,
                "the identity provider could not be reached; try again, or see the server's log",
            );
        }
    };
    let lasts = sign_in.oidc.session_seconds.get();
    let now = (ui.clock)();
    let expires = now.saturating_add(milliseconds(lasts));
    let recorded = match ui.pool.acquire().await {
        Ok(mut connection) => {
            people::begin_sign_in(
                &mut connection,
                &start.state,
                &start.nonce,
                &start.verifier,
                expires,
                now,
            )
            .await
        }
        Err(error) => return internal(&error),
    };
    if let Err(error) = recorded {
        return internal(&error);
    }
    let mut response = see_other(&start.url, Some(cookie(SIGN_IN, &start.state, lasts)));
    let next = Query::<Start>::try_from_uri(&uri)
        .ok()
        .and_then(|Query(start)| start.next);
    match next.as_deref().and_then(returnable) {
        Some(next) => {
            let next = utf8_percent_encode(next, NON_ALPHANUMERIC).to_string();
            add_cookie(&mut response, &cookie(RETURN, &next, lasts));
        }
        // One left by a sign-in that never ended would send this one there.
        None if cookie_value(&headers, RETURN).is_some() => {
            add_cookie(&mut response, &cookie(RETURN, "", 0));
        }
        None => {}
    }
    response
}

fn milliseconds(seconds: u64) -> i64 {
    i64::try_from(seconds.saturating_mul(1000)).unwrap_or(i64::MAX)
}

#[derive(Deserialize)]
struct Callback {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

/// Finishes a sign-in: the state must be the one this browser began, the code is
/// exchanged and the ID token checked, and the person gets a session.
async fn callback(
    State(ui): State<Ui>,
    headers: HeaderMap,
    query: Result<Query<Callback>, QueryRejection>,
) -> Response {
    let refused = |message: &str| problem(StatusCode::BAD_REQUEST, None, message);
    let Some(sign_in) = ui.sign_in.clone() else {
        return see_other("/ui/sign-in", None);
    };
    let Ok(Query(callback)) = query else {
        return refused("the sign-in came back without its code and state");
    };
    if let Some(error) = callback.error {
        return refused(&format!(
            "the identity provider refused the sign-in: {error}"
        ));
    }
    let (Some(code), Some(state)) = (callback.code, callback.state) else {
        return refused("the sign-in came back without its code and state");
    };
    if cookie_value(&headers, SIGN_IN) != Some(state.as_str()) {
        return refused("this sign-in was not begun in this browser; sign in again");
    }
    let now = (ui.clock)();
    let pending = match ui.pool.acquire().await {
        Ok(mut connection) => people::take_sign_in(&mut connection, &state, now).await,
        Err(error) => return internal(&error),
    };
    let (nonce, verifier) = match pending {
        Ok(Some(pending)) => pending,
        Ok(None) => return refused("this sign-in has expired or was used; sign in again"),
        Err(error) => return internal(&error),
    };
    let identity = match sign_in
        .provider
        .finish(
            &code,
            &verifier,
            &nonce,
            now.div_euclid(1000),
            sign_in.oidc.groups_claim.as_deref(),
        )
        .await
    {
        Ok(identity) => identity,
        Err(message) => {
            eprintln!("iof-server: web UI sign-in: {message}");
            return refused("the identity provider's answer could not be checked; sign in again");
        }
    };
    let lasts = sign_in.oidc.session_seconds.get();
    let opened = match ui.pool.acquire().await {
        Ok(mut connection) => {
            match people::sign_in(
                &mut connection,
                sign_in.provider.issuer(),
                &identity,
                &sign_in.oidc.map,
                now,
            )
            .await
            {
                Ok(person) => {
                    people::open_session(
                        &mut connection,
                        person,
                        now.saturating_add(milliseconds(lasts)),
                    )
                    .await
                }
                Err(error) => Err(error),
            }
        }
        Err(error) => return internal(&error),
    };
    let token = match opened {
        Ok(token) => token,
        Err(error) => return internal(&error),
    };
    // The cookie is the browser's to change, so what it names is checked again.
    let next =
        cookie_value(&headers, RETURN).and_then(|next| percent_decode_str(next).decode_utf8().ok());
    let next = next.as_deref().and_then(returnable).unwrap_or("/flags");
    let mut response = see_other(next, Some(cookie(SESSION, &token, lasts)));
    add_cookie(&mut response, &cookie(SIGN_IN, "", 0));
    if cookie_value(&headers, RETURN).is_some() {
        add_cookie(&mut response, &cookie(RETURN, "", 0));
    }
    response
}

#[derive(Deserialize)]
struct SignOut {
    #[serde(default)]
    csrf: String,
    /// The page of the web application to go to, in place of the server's sign-in page.
    next: Option<String>,
}

async fn sign_out(
    State(ui): State<Ui>,
    headers: HeaderMap,
    uri: Uri,
    Form(form): Form<SignOut>,
) -> Response {
    let session = match ui.session(&headers, &uri).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    if form.csrf != session.csrf() {
        return problem(
            StatusCode::FORBIDDEN,
            Some(&session),
            "this form did not come from this server's page; go back and try again",
        );
    }
    let closed = match ui.pool.acquire().await {
        Ok(mut connection) => people::close_session(&mut connection, &session.token).await,
        Err(error) => return internal(&error),
    };
    if let Err(error) = closed {
        return internal(&error);
    }
    let next = form.next.as_deref().and_then(returnable);
    see_other(next.unwrap_or("/ui/sign-in"), Some(cookie(SESSION, "", 0)))
}

#[derive(Deserialize)]
struct ThemeChoice {
    #[serde(default)]
    theme: String,
    /// The page the choice was made on.
    #[serde(default)]
    back: String,
}

/// Remembers the look the person chose in a cookie, and returns to the page they were on.
/// A look is no one's secret and changes nothing, so it needs no session. Only a path under
/// `/ui` is returned to.
async fn set_theme(Form(choice): Form<ThemeChoice>) -> Response {
    let theme = Theme::ALL
        .iter()
        .find(|(_, name, _)| *name == choice.theme)
        .map_or("auto", |(_, name, _)| *name);
    let back = if choice.back.starts_with("/ui")
        && !choice.back.starts_with("//")
        && choice.back.bytes().all(|byte| byte.is_ascii_graphic())
    {
        choice.back.as_str()
    } else {
        "/ui/flags"
    };
    see_other(back, Some(cookie(THEME, theme, THEME_SECONDS)))
}

// The pages: IOF-59. Each reads the API as the person signed in.

/// The setting text, or a dash for none.
fn setting(value: &Value) -> String {
    value.as_str().map_or("—".to_owned(), escape)
}

/// A target's setting, with how many of its devices are in when it is a percentage the
/// person may count.
fn target(value: &Value, rollout: &Value) -> String {
    match (rollout["in"].as_u64(), rollout["devices"].as_u64()) {
        (Some(taken), Some(of)) => format!(
            "{} <small>({taken} of {} in)</small>",
            setting(value),
            devices(of as usize)
        ),
        _ => setting(value),
    }
}

/// `name: value` pairs of a JSON object, or a dash for none, each with its count in
/// `rollouts`.
fn pairs(object: &Value, rollouts: &Value) -> String {
    let listed: Vec<String> = object
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, value)| format!("{}: {}", escape(name), target(value, &rollouts[name])))
        .collect();
    if listed.is_empty() {
        "—".to_owned()
    } else {
        listed.join("<br>")
    }
}

fn limits(limits: &Value) -> String {
    let mut listed: Vec<String> = limits["firmware"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|limit| {
            match (
                limit["exact"].as_str(),
                limit["min"].as_str(),
                limit["max"].as_str(),
            ) {
                (Some(exact), ..) => format!("firmware {}", escape(exact)),
                (None, min, max) => format!(
                    "firmware {} to {}",
                    min.map_or("any".to_owned(), escape),
                    max.map_or("any".to_owned(), escape)
                ),
            }
        })
        .collect();
    listed.extend(
        limits["hardware"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|revision| format!("hardware {}", escape(revision))),
    );
    if listed.is_empty() {
        "none".to_owned()
    } else {
        listed.join("<br>")
    }
}

/// The boxes of the limits form, filled with the flag's limits, so a change to one kind
/// keeps the others.
fn limit_boxes(limits: &Value) -> String {
    let exact: Vec<&str> = items(&limits["firmware"])
        .filter_map(|limit| limit["exact"].as_str())
        .collect();
    let ranges: Vec<String> = items(&limits["firmware"])
        .filter(|limit| limit["exact"].is_null())
        .map(|limit| {
            format!(
                "{}..{}",
                limit["min"].as_str().unwrap_or_default(),
                limit["max"].as_str().unwrap_or_default()
            )
        })
        .collect();
    let hardware: Vec<&str> = items(&limits["hardware"])
        .filter_map(Value::as_str)
        .collect();
    let ranges: Vec<&str> = ranges.iter().map(String::as_str).collect();
    [
        forms::textarea("firmware_exact", "firmware versions, one a line", &exact),
        forms::textarea(
            "firmware_ranges",
            "firmware ranges, min..max, one a line",
            &ranges,
        ),
        forms::textarea("hardware", "hardware revisions, one a line", &hardware),
    ]
    .join(" ")
}

/// The limits the boxes hold, as the API takes them.
fn new_limits(change: &Change) -> Result<Value, String> {
    let lines = |text: &str| -> Vec<String> {
        text.lines()
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let mut firmware: Vec<Value> = lines(&change.firmware_exact)
        .into_iter()
        .map(|version| json!({"exact": version}))
        .collect();
    for line in lines(&change.firmware_ranges) {
        let (min, max) = line
            .split_once("..")
            .ok_or_else(|| format!("\"{line}\" is not a range: write min..max"))?;
        let mut range = json!({});
        for (end, version) in [("min", min.trim()), ("max", max.trim())] {
            if !version.is_empty() {
                range[end] = json!(version);
            }
        }
        firmware.push(range);
    }
    Ok(json!({"firmware": firmware, "hardware": lines(&change.hardware)}))
}

fn items(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

async fn flags_page(State(ui): State<Ui>, headers: HeaderMap, uri: Uri) -> Response {
    let session = match ui.reading(&headers, &uri).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    let listed = match ui.read(&session, "/v1/flags").await {
        Ok(listed) => listed,
        Err(response) => return response,
    };
    let caller = &session.caller;
    // The forms offered follow the person's access; the API checks each change again.
    let everywhere = caller.groups.is_none();
    let sets = roles::has(caller, Permission::FlagsSet)
        || everywhere && roles::has(caller, Permission::FlagsSetAll);
    let kills = everywhere && roles::has(caller, Permission::FlagsKill);
    let owners = everywhere && roles::has(caller, Permission::FlagsOwners);
    let deletes = everywhere && roles::has(caller, Permission::FlagsDelete);
    let limiting = everywhere && roles::has(caller, Permission::FlagsLimits);
    let retries = roles::has(caller, Permission::FlagsRetry);
    let describes = everywhere && roles::has(caller, Permission::FlagsCreate);
    let mut rows = String::new();
    for flag in items(&listed["flags"]) {
        let name = flag["name"].as_str().unwrap_or_default();
        let killed = match flag["killed"].as_object() {
            Some(kill) => format!(
                "{} by {} at {}",
                badge("crit", "killed"),
                escape(kill["by"].as_str().unwrap_or_default()),
                time(kill["at"].as_i64().unwrap_or_default())
            ),
            None => "no".to_owned(),
        };
        let owns = !caller.own_flags || flag["owned"] == true;
        // Nothing changes a retired flag but who owns it and its fields.
        let state = flag["state"].as_str().unwrap_or_default();
        let changes = owns && state != "retired";
        let action = session.href(&format!("/ui/flags/{}/change", segment(name)));
        let mut form = String::new();
        if changes && sets {
            form.push_str(&format!(
                "<form method=\"post\" action=\"{action}\">{}\
                 <select name=\"change\" aria-label=\"Setting\"><option value=\"on\">on</option>\
                 <option value=\"off\">off</option><option value=\"unset\">unset</option>\
                 <option value=\"percentage\">a percentage</option></select> \
                 <input name=\"percentage\" type=\"number\" min=\"0\" max=\"100\" \
                 placeholder=\"%\" aria-label=\"Percentage\"> for \
                 <select name=\"scope\" aria-label=\"Level\"><option value=\"all\">all devices</option>\
                 <option value=\"group\">the group</option><option value=\"device\">the device</option></select> \
                 <input name=\"target\" placeholder=\"group or device\" aria-label=\"Group or device\"> \
                 {}</form>",
                session.csrf_field(),
                button("Review"),
            ));
        }
        if changes && kills {
            let (value, label) = if flag["killed"].is_object() {
                ("lift", "Lift the kill")
            } else {
                ("kill", "Kill")
            };
            form.push_str(&format!(
                "<form method=\"post\" action=\"{action}\">{}\
                 <input type=\"hidden\" name=\"change\" value=\"{value}\">{}</form>",
                session.csrf_field(),
                button(label),
            ));
        }
        // A form that posts the change `value` to this flag.
        let posting = |value: &str, inputs: &str, label: &str| {
            format!(
                "<form method=\"post\" action=\"{action}\">{}\
                 <input type=\"hidden\" name=\"change\" value=\"{value}\">{inputs} \
                 {}</form>",
                session.csrf_field(),
                button(label),
            )
        };
        if changes && retries {
            let inputs = forms::input("target", "device; empty for all that reverted", "");
            form.push_str(&posting("retry", &inputs, "Retry"));
        }
        if changes && limiting {
            form.push_str(&format!(
                "<details><summary>Limits</summary>{}</details>",
                posting("limits", &limit_boxes(&flag["limits"]), "Review")
            ));
        }
        if owns && describes {
            let values = fields::boxed("fields", &flag["fields"]);
            form.push_str(&format!(
                "<details><summary>Fields</summary>{}</details>",
                forms::form(
                    &session,
                    "flag-fields",
                    &[("flag", name)],
                    &values,
                    "Review"
                )
            ));
        }
        if changes && deletes {
            let moves = posting(
                "state",
                "<select name=\"state\" aria-label=\"Lifecycle state\">\
                 <option value=\"active\">active</option>\
                 <option value=\"made_default\">made default</option>\
                 <option value=\"deprecated\">deprecated</option></select>",
                "Change state",
            );
            let retires = posting(
                "retire",
                &forms::checkbox("force", "on", "even if devices still declare it", false),
                "Retire",
            );
            form.push_str(&format!(
                "<details><summary>Lifecycle</summary>{moves}{retires}</details>"
            ));
            form.push_str(&posting("delete", "", "Delete"));
        }
        let carried = fields::under(&flag["fields"]);
        let stage = match state {
            "active" => String::new(),
            state => format!(" {}", state_badge(state)),
        };
        let owned_by = access::owners(&session, name, &flag["owners"], owns && owners);
        rows.push_str(&format!(
            "<tr><td><strong>{}</strong>{stage}<br><small>{}</small>{carried}</td><td>{killed}</td>\
             <td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{owned_by}</td><td>{form}</td></tr>",
            escape(name),
            escape(flag["description"].as_str().unwrap_or_default()),
            target(
                &flag["settings"]["all_devices"],
                &flag["rollouts"]["all_devices"]
            ),
            pairs(&flag["settings"]["groups"], &flag["rollouts"]["groups"]),
            pairs(&flag["settings"]["devices"], &Value::Null),
            limits(&flag["limits"]),
        ));
    }
    let mut body = if rows.is_empty() {
        "<p class=\"empty\">No flags yet.</p>".to_owned()
    } else {
        format!(
            "<table><thead><tr><th>Flag</th><th>Killed</th><th>All devices</th><th>Groups</th>\
             <th>Devices</th><th>Limits</th><th>Owners</th><th></th></tr></thead><tbody>{rows}</tbody></table>"
        )
    };
    if roles::has(caller, Permission::FlagsCreate) {
        let inputs = format!(
            "{} {}",
            forms::input("name", "name", ""),
            forms::input("description", "description", "")
        );
        body.push_str("<h2>New flag</h2>");
        body.push_str(&forms::form(&session, "flag-new", &[], &inputs, "Review"));
    }
    page(StatusCode::OK, "Flags", Some(&session), &body)
}

/// The entries of a change log, newest first.
fn change_rows(listed: &Value) -> String {
    let entries: Vec<&Value> = items(listed).collect();
    let rows: String = entries
        .iter()
        .rev()
        .map(|entry| {
            format!(
                "<tr><td>{}</td><td>{} <small>({})</small></td><td>{}</td><td><code>{}</code></td></tr>",
                time(entry["at"].as_i64().unwrap_or_default()),
                escape(entry["by"].as_str().unwrap_or_default()),
                escape(entry["by_kind"].as_str().unwrap_or_default()),
                escape(entry["action"].as_str().unwrap_or_default()),
                escape(&entry["detail"].to_string()),
            )
        })
        .collect();
    if rows.is_empty() {
        "<p class=\"empty\">No changes yet.</p>".to_owned()
    } else {
        format!(
            "<p>Newest first.</p><table><thead><tr><th>When</th><th>By</th><th>Action</th>\
             <th>Detail</th></tr></thead><tbody>{rows}</tbody></table>"
        )
    }
}

async fn change_log_page(State(ui): State<Ui>, headers: HeaderMap, uri: Uri) -> Response {
    let session = match ui.reading(&headers, &uri).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    let listed = match ui.read(&session, "/v1/change-log").await {
        Ok(listed) => listed,
        Err(response) => return response,
    };
    let body = change_rows(&listed["entries"]);
    page(StatusCode::OK, "Change log", Some(&session), &body)
}

// Changing a flag that exists: confirmed first, with the number of devices it reaches.

#[derive(Deserialize)]
struct Change {
    #[serde(default)]
    csrf: String,
    /// `on`, `off`, `unset`, `percentage`, `kill`, `lift`, `limits`, `retry`, `state`,
    /// `retire` or `delete`.
    change: String,
    /// For `state`: the state to move to.
    #[serde(default)]
    state: String,
    /// For `retire`: `on` to retire a flag that devices still declare.
    #[serde(default)]
    force: String,
    /// For a percentage: the share of the target's devices.
    #[serde(default)]
    percentage: String,
    /// For a setting: `all`, `group` or `device`.
    #[serde(default)]
    scope: String,
    /// The group or device a setting is for, or the device to retry on.
    #[serde(default)]
    target: String,
    /// For `limits`: exact firmware versions, ranges and hardware revisions, one a line.
    #[serde(default)]
    firmware_exact: String,
    #[serde(default)]
    firmware_ranges: String,
    #[serde(default)]
    hardware: String,
    /// `yes` once the person has confirmed the change.
    #[serde(default)]
    confirmed: String,
}

/// What a change does: the API call, what it is in words, and the change to preview.
struct Planned {
    method: Method,
    path: String,
    body: Option<Value>,
    words: String,
    /// The body the preview route takes for this change.
    previewed: Value,
}

/// The percentage the box holds, with or without its percent sign.
fn share(text: &str) -> Result<u8, String> {
    let text = text.trim();
    let digits = text.strip_suffix('%').unwrap_or(text);
    resolve::percentage(&format!("{digits}%"))
        .ok_or_else(|| "give a percentage, a whole number from 0 to 100".to_owned())
}

fn plan(flag: &str, change: &Change) -> Result<Planned, String> {
    let base = format!("/v1/flags/{}", segment(flag));
    let shown = escape(flag);
    match change.change.as_str() {
        "kill" => Ok(Planned {
            method: Method::PUT,
            path: format!("{base}/kill"),
            body: None,
            words: format!("Kill {shown}: off on every device, whatever its settings say."),
            previewed: json!({"change": "kill"}),
        }),
        "lift" => Ok(Planned {
            method: Method::DELETE,
            path: format!("{base}/kill"),
            body: None,
            words: format!(
                "Lift the kill on {shown}. Unless the server keeps settings on lift, this also \
                 clears its settings, so it stays off until someone sets it again."
            ),
            previewed: json!({"change": "lift"}),
        }),
        "delete" => Ok(Planned {
            method: Method::DELETE,
            path: base,
            body: None,
            words: format!(
                "Delete {shown}, with its settings, limits, kill and owners. A device turns it \
                 off when it receives its next flag set."
            ),
            previewed: json!({"change": "delete"}),
        }),
        "state" => {
            let state = match change.state.as_str() {
                state @ ("active" | "made_default" | "deprecated") => state,
                _ => return Err("choose active, made default or deprecated".to_owned()),
            };
            Ok(Planned {
                method: Method::PUT,
                path: format!("{base}/state"),
                body: Some(json!({"state": state})),
                words: format!(
                    "Move {shown} to {}. No device runs anything different.",
                    state.replace('_', " ")
                ),
                previewed: json!({"change": "state", "state": state}),
            })
        }
        "retire" => {
            let force = change.force == "on";
            let declared = if force {
                " Devices that still declare it turn it off."
            } else {
                " It is refused while any device still declares it."
            };
            Ok(Planned {
                method: Method::PUT,
                path: format!("{base}/state"),
                body: Some(json!({"state": "retired", "force": force})),
                words: format!(
                    "Retire {shown} for good: it is off on every device and its name is never \
                     used again.{declared}"
                ),
                previewed: json!({"change": "state", "state": "retired", "force": force}),
            })
        }
        "limits" => {
            let body = new_limits(change)?;
            let listed = limits(&body).replace("<br>", "; ");
            let words = if listed == "none" {
                format!("Remove every limit of {shown}.")
            } else {
                format!(
                    "Replace the limits of {shown} with: {listed}. It stays off on a device \
                     outside them."
                )
            };
            let mut previewed = body.clone();
            previewed["change"] = json!("limits");
            Ok(Planned {
                method: Method::PUT,
                path: format!("{base}/limits"),
                body: Some(body),
                words,
                previewed,
            })
        }
        "retry" => {
            let target = change.target.trim();
            let (body, on) = if target.is_empty() {
                (json!({}), "every device that reverted it".to_owned())
            } else {
                (
                    json!({"device": target}),
                    format!("the device {}", escape(target)),
                )
            };
            let mut previewed = body.clone();
            previewed["change"] = json!("retry");
            Ok(Planned {
                method: Method::POST,
                path: format!("{base}/retries"),
                body: Some(body),
                words: format!("Retry {shown} on {on}."),
                previewed,
            })
        }
        value @ ("on" | "off" | "unset" | "percentage") => {
            let share = match value {
                "percentage" => Some(share(&change.percentage)?),
                _ => None,
            };
            if share.is_some() && change.scope == "device" {
                return Err(
                    "a percentage is for all devices or a group, not for one device".to_owned(),
                );
            }
            let target = change.target.trim();
            let mut previewed = json!({"change": "set"});
            let (path, scope) = match change.scope.as_str() {
                "all" => (format!("{base}/settings/all"), "all devices".to_owned()),
                "group" if !target.is_empty() => {
                    previewed["group"] = json!(target);
                    (
                        format!("{base}/settings/groups/{}", segment(target)),
                        format!("the group {}", escape(target)),
                    )
                }
                "device" if !target.is_empty() => {
                    previewed["device"] = json!(target);
                    (
                        format!("{base}/settings/devices/{}", segment(target)),
                        format!("the device {}", escape(target)),
                    )
                }
                "group" | "device" => {
                    return Err(format!("name the {} the setting is for", change.scope));
                }
                _ => return Err("choose all devices, a group or a device".to_owned()),
            };
            let value = share.map_or(value.to_owned(), |share| format!("{share}%"));
            let words = match (value.as_str(), share) {
                ("unset", _) => format!("Remove the setting of {shown} for {scope}."),
                (_, Some(_)) => format!(
                    "Set {shown} to {value} for {scope}. It is on for that share of the devices \
                     and off for the rest."
                ),
                _ => format!("Set {shown} {value} for {scope}."),
            };
            previewed["value"] = json!(value);
            Ok(Planned {
                method: Method::PUT,
                path,
                body: Some(json!({"value": value})),
                words,
                previewed,
            })
        }
        _ => Err("choose on, off, unset, kill or lift".to_owned()),
    }
}

async fn change(
    State(ui): State<Ui>,
    headers: HeaderMap,
    uri: Uri,
    Path(flag): Path<String>,
    Form(change): Form<Change>,
) -> Response {
    let session = match ui.session(&headers, &uri).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    if change.csrf != session.csrf() {
        return problem(
            StatusCode::FORBIDDEN,
            Some(&session),
            "this form did not come from this server's page; go back and try again",
        );
    }
    let planned = match plan(&flag, &change) {
        Ok(planned) => planned,
        Err(message) => return problem(StatusCode::BAD_REQUEST, Some(&session), &message),
    };
    if change.confirmed == "yes" {
        return match ui
            .call(&session, planned.method, &planned.path, planned.body)
            .await
        {
            // A retry may find nothing to retry, so its answer is shown.
            Ok(answer) if change.change == "retry" => {
                let count = answer["retried"].as_u64().unwrap_or_default();
                let body = format!(
                    "<p>Retried on {}.</p><p><a href=\"{}\">Back to flags</a></p>",
                    devices(count as usize),
                    session.href("/ui/flags")
                );
                page(StatusCode::OK, "Retried", Some(&session), &body)
            }
            Ok(_) => see_other(&session.href("/ui/flags"), None),
            Err((status, message)) => problem(status, Some(&session), &message),
        };
    }
    let preview = format!("/v1/flags/{}/preview", segment(&flag));
    let asked = planned.previewed.clone();
    let previewed = match ui.call(&session, Method::POST, &preview, Some(asked)).await {
        Ok(previewed) => previewed,
        Err((status, message)) => return problem(status, Some(&session), &message),
    };
    let reach = reach_in_words(&previewed, &planned.previewed);
    let hidden = |name: &str, value: &str| {
        format!(
            "<input type=\"hidden\" name=\"{name}\" value=\"{}\">",
            escape(value)
        )
    };
    let body = format!(
        "<div class=\"dialog\">{}<p>{}</p><p class=\"reach\">{reach}</p>\
         <form method=\"post\" action=\"{}\">{}{}{}{}{}{}{}{}{}{}{}\
         {} <a href=\"{}\">Cancel</a></form></div>",
        in_words(&session),
        planned.words,
        session.href(&format!("/ui/flags/{}/change", segment(&flag))),
        session.csrf_field(),
        hidden("change", &change.change),
        hidden("state", &change.state),
        hidden("force", &change.force),
        hidden("percentage", &change.percentage),
        hidden("scope", &change.scope),
        hidden("target", &change.target),
        hidden("firmware_exact", &change.firmware_exact),
        hidden("firmware_ranges", &change.firmware_ranges),
        hidden("hardware", &change.hardware),
        hidden("confirmed", "yes"),
        button("Confirm"),
        session.href("/ui/flags"),
    );
    page(StatusCode::OK, "Confirm the change", Some(&session), &body)
}

/// What the preview route answered, as the confirmation says it. A caller that may not
/// read devices is told which devices, and not how many.
fn reach_in_words(previewed: &Value, asked: &Value) -> String {
    let count = previewed["devices"].as_u64().map(|count| count as usize);
    // Only a percentage has a count of the devices it takes in.
    let taken = previewed["in"].as_u64().map_or_else(String::new, |taken| {
        let share = asked["value"].as_str().unwrap_or_default();
        format!(" In at {share}: {taken} of them.")
    });
    match (previewed["reach"].as_str().unwrap_or_default(), count) {
        ("device", Some(count)) => format!("It reaches {}.", devices(count)),
        // A retry reaches the device only if it reverted the flag.
        ("device", None) if asked["change"] == "retry" => {
            "It reaches that device, if it reverted the flag.".to_owned()
        }
        ("device", None) => "It reaches 1 device.".to_owned(),
        ("group", Some(count)) => {
            format!("It reaches {}: those in the group.{taken}", devices(count))
        }
        ("group", None) => "It reaches the devices in the group.".to_owned(),
        ("reverted", Some(count)) => {
            format!("It reaches {}: those that reverted it.", devices(count))
        }
        ("reverted", None) => "It reaches the devices that reverted it.".to_owned(),
        (_, Some(count)) => format!(
            "It reaches {}: every device that has checked in.{taken}",
            devices(count)
        ),
        (_, None) => "It reaches every device that has checked in.".to_owned(),
    }
}

/// The line that says which project a change is made in, for any but the default one.
fn in_words(session: &Session) -> String {
    let project = &session.caller.project;
    if project == DEFAULT_PROJECT {
        String::new()
    } else {
        format!(
            "<p class=\"project\">In the project <strong>{}</strong>.</p>",
            escape(project)
        )
    }
}

fn devices(count: usize) -> String {
    if count == 1 {
        "1 device".to_owned()
    } else {
        format!("{count} devices")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_leaves_no_markup() {
        assert_eq!(
            escape("<a href='x'>\"&\"</a>"),
            "&lt;a href=&#39;x&#39;&gt;&quot;&amp;&quot;&lt;/a&gt;"
        );
    }

    #[test]
    fn segment_encodes_all_but_the_unreserved_bytes() {
        assert_eq!(segment("a b/c?é.~_-"), "a%20b%2Fc%3F%C3%A9.~_-");
    }

    #[test]
    fn time_reads_unix_milliseconds_as_utc() {
        assert_eq!(time(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(time(1_764_633_600_000), "2025-12-02 00:00:00 UTC");
        assert_eq!(time(951_782_400_000 + 3_723_000), "2000-02-29 01:02:03 UTC");
    }
}
