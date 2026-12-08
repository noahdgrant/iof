//! The web UI for operators (IOF-59, IOF-166): HTML pages rendered by the server, with one
//! stylesheet and no JavaScript, under `/ui`. See `design/ui/v1.md`.
//!
//! People sign in with OIDC (IOF-163); see `oidc` and `people`. Every page reads, and every
//! change is made, by calling the operator API's own routes in this process as the person
//! signed in (`api::router_as`), so the UI can do nothing the API can't and the API checks
//! the person's access as it checks a key's. A change is shown for confirmation first, a
//! flag's with the number of devices it reaches, and made only when it is confirmed. The
//! pages for roles, teams, owners and access are in `access`: `design/roles/v1.1.md`.
//!
//! Forms carry a token derived from the session, and the session cookie is `SameSite=Lax`,
//! so another site cannot make a change in a signed-in person's name.

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Form, Path, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use tower::ServiceExt;

use crate::api::{self, Clock};
use crate::config::Oidc;
use crate::keys::Caller;
use crate::oidc::Provider;
use crate::people;
use crate::roles::{self, Permission, Role};
use crate::signer::Credential;

mod access;

/// The cookie that holds a person's session token.
const SESSION: &str = "iof_session";
/// The cookie that ties a sign-in under way to the browser that began it.
const SIGN_IN: &str = "iof_sign_in";

/// The UI's one stylesheet, served at `/ui/style.css`.
const STYLE: &str = include_str!("ui/style.css");

/// How long the server waits before it first retries a read from the OIDC provider.
const FIRST_RETRY_WAIT: std::time::Duration = std::time::Duration::from_millis(500);

/// Sign-in as the `[oidc]` table sets it up.
pub struct SignIn {
    provider: Provider,
    oidc: Oidc,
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
        Self { provider, oidc }
    }
}

#[derive(Clone)]
struct Ui {
    pool: SqlitePool,
    restore_on_lift: bool,
    clock: Clock,
    sign_in: Option<Arc<SignIn>>,
}

/// The UI's routes. Without `sign_in`, the sign-in page says sign-in is off and every
/// other page sends the browser there.
pub fn router(
    pool: SqlitePool,
    restore_on_lift: bool,
    clock: Clock,
    sign_in: Option<Arc<SignIn>>,
) -> Router {
    let ui = Ui {
        pool,
        restore_on_lift,
        clock,
        sign_in,
    };
    Router::new()
        .route("/ui", get(|| async { see_other("/ui/flags", None) }))
        .route("/ui/style.css", get(style))
        .route("/ui/sign-in", get(sign_in_page))
        .route("/ui/sign-in/start", get(start_sign_in))
        .route("/ui/callback", get(callback))
        .route("/ui/sign-out", post(sign_out))
        .route("/ui/flags", get(flags_page))
        .route("/ui/flags/{name}/change", post(change))
        .route("/ui/groups", get(groups_page))
        .route("/ui/devices", get(devices_page))
        .route("/ui/change-log", get(change_log_page))
        .merge(access::routes())
        .with_state(ui)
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
            "default-src 'none'; style-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'",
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

/// A whole page. `signed_in` adds the navigation and the sign-out button.
fn page(status: StatusCode, title: &str, signed_in: Option<&Session>, body: &str) -> Response {
    let navigation = match signed_in {
        Some(session) => {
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
            format!(
                "<nav><a href=\"/ui/flags\">Flags</a> <a href=\"/ui/groups\">Groups</a> \
                 <a href=\"/ui/devices\">Devices</a> <a href=\"/ui/change-log\">Change log</a> \
                 <a href=\"/ui/teams\">Teams</a> <a href=\"/ui/roles\">Roles</a> \
                 <a href=\"/ui/access\">Access</a>\
                 <span class=\"who\">{} ({role}{limited}{own})</span>\
                 <form method=\"post\" action=\"/ui/sign-out\">{}<button>Sign out</button></form></nav>",
                escape(&session.caller.name),
                session.csrf_field(),
            )
        }
        None => String::new(),
    };
    let html = format!(
        "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>{} · IoF</title><link rel=\"stylesheet\" href=\"/ui/style.css\"></head>\
         <body><header><strong>IoF</strong>{navigation}</header><main><h1>{}</h1>{body}</main></body></html>\n",
        escape(title),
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
    if let Some(cookie) = cookie
        && let Ok(value) = HeaderValue::from_str(&cookie)
    {
        response.headers_mut().append(header::SET_COOKIE, value);
    }
    response
}

/// A cookie for the UI's paths only, out of reach of scripts and other sites' posts.
fn cookie(name: &str, value: &str, max_age_seconds: u64) -> String {
    format!("{name}={value}; Path=/ui; Max-Age={max_age_seconds}; HttpOnly; Secure; SameSite=Lax")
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

async fn style() -> Response {
    secured(([(header::CONTENT_TYPE, "text/css; charset=utf-8")], STYLE).into_response())
}

// Sessions.

/// A signed-in person: who they are to the API, and their session token.
struct Session {
    caller: Caller,
    token: String,
}

impl Session {
    /// The token each form carries: derived from the session token, which another site
    /// cannot read, so it cannot make a form that passes.
    fn csrf(&self) -> String {
        hex::encode(Sha256::digest(format!("iof-ui-form {}", self.token)))
    }

    fn csrf_field(&self) -> String {
        format!(
            "<input type=\"hidden\" name=\"csrf\" value=\"{}\">",
            self.csrf()
        )
    }
}

impl Ui {
    /// The person whose live session the request carries, or the answer that sends the
    /// browser to sign in.
    async fn session(&self, headers: &HeaderMap) -> Result<Session, Response> {
        let to_sign_in = || see_other("/ui/sign-in", None);
        let token = cookie_value(headers, SESSION).ok_or_else(to_sign_in)?;
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|error| internal(&error))?;
        let caller = people::session(&mut connection, token, (self.clock)())
            .await
            .map_err(|error| internal(&error))?
            .ok_or_else(to_sign_in)?;
        Ok(Session {
            caller,
            token: token.to_owned(),
        })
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
        let mapped_roles: Vec<Role> = self
            .sign_in
            .iter()
            .flat_map(|sign_in| &sign_in.oidc.map)
            .map(|entry| entry.role.clone())
            .collect();
        let router = api::router_as(
            self.pool.clone(),
            self.restore_on_lift,
            self.clock.clone(),
            mapped_roles,
            session.caller.clone(),
        );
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
        Some(_) => "<p><a class=\"button\" href=\"/ui/sign-in/start\">Sign in</a></p>",
        None => {
            "<p>Sign-in to the web UI is off on this server: its configuration has no \
             <code>[oidc]</code> table. Operator keys still work with the API and \
             <code>iof</code>.</p>"
        }
    };
    page(StatusCode::OK, "Sign in", None, body)
}

/// Sends the browser to the provider, remembering the sign-in for as long as a session
/// would last.
async fn start_sign_in(State(ui): State<Ui>) -> Response {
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
    see_other(&start.url, Some(cookie(SIGN_IN, &start.state, lasts)))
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
    let mut response = see_other("/ui/flags", Some(cookie(SESSION, &token, lasts)));
    if let Ok(value) = HeaderValue::from_str(&cookie(SIGN_IN, "", 0)) {
        response.headers_mut().append(header::SET_COOKIE, value);
    }
    response
}

#[derive(Deserialize)]
struct Csrf {
    #[serde(default)]
    csrf: String,
}

async fn sign_out(State(ui): State<Ui>, headers: HeaderMap, Form(form): Form<Csrf>) -> Response {
    let session = match ui.session(&headers).await {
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
    see_other("/ui/sign-in", Some(cookie(SESSION, "", 0)))
}

// The pages: IOF-59. Each reads the API as the person signed in.

/// The setting text, or a dash for none.
fn setting(value: &Value) -> String {
    value.as_str().map_or("—".to_owned(), escape)
}

/// `name: value` pairs of a JSON object, or a dash for none.
fn pairs(object: &Value) -> String {
    let listed: Vec<String> = object
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, value)| format!("{}: {}", escape(name), setting(value)))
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

fn items(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

async fn flags_page(State(ui): State<Ui>, headers: HeaderMap) -> Response {
    let session = match ui.session(&headers).await {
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
    let mut rows = String::new();
    for flag in items(&listed["flags"]) {
        let name = flag["name"].as_str().unwrap_or_default();
        let killed = match flag["killed"].as_object() {
            Some(kill) => format!(
                "<strong class=\"killed\">killed</strong> by {} at {}",
                escape(kill["by"].as_str().unwrap_or_default()),
                time(kill["at"].as_i64().unwrap_or_default())
            ),
            None => "no".to_owned(),
        };
        let changes = !caller.own_flags || flag["owned"] == true;
        let action = format!("/ui/flags/{}/change", segment(name));
        let mut form = String::new();
        if changes && sets {
            form.push_str(&format!(
                "<form method=\"post\" action=\"{action}\">{}\
                 <select name=\"change\" aria-label=\"Setting\"><option value=\"on\">on</option>\
                 <option value=\"off\">off</option><option value=\"unset\">unset</option></select> for \
                 <select name=\"scope\" aria-label=\"Level\"><option value=\"all\">all devices</option>\
                 <option value=\"group\">the group</option><option value=\"device\">the device</option></select> \
                 <input name=\"target\" placeholder=\"group or device\" aria-label=\"Group or device\"> \
                 <button>Review</button></form>",
                session.csrf_field(),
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
                 <input type=\"hidden\" name=\"change\" value=\"{value}\"><button>{label}</button></form>",
                session.csrf_field(),
            ));
        }
        let owned_by = access::owners(&session, name, &flag["owners"], changes && owners);
        rows.push_str(&format!(
            "<tr><td><strong>{}</strong><br><small>{}</small></td><td>{killed}</td>\
             <td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{owned_by}</td><td>{form}</td></tr>",
            escape(name),
            escape(flag["description"].as_str().unwrap_or_default()),
            setting(&flag["settings"]["all_devices"]),
            pairs(&flag["settings"]["groups"]),
            pairs(&flag["settings"]["devices"]),
            limits(&flag["limits"]),
        ));
    }
    let body = if rows.is_empty() {
        "<p>No flags yet.</p>".to_owned()
    } else {
        format!(
            "<table><thead><tr><th>Flag</th><th>Killed</th><th>All devices</th><th>Groups</th>\
             <th>Devices</th><th>Limits</th><th>Owners</th><th></th></tr></thead><tbody>{rows}</tbody></table>"
        )
    };
    page(StatusCode::OK, "Flags", Some(&session), &body)
}

async fn groups_page(State(ui): State<Ui>, headers: HeaderMap) -> Response {
    let session = match ui.session(&headers).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    let listed = match ui.read(&session, "/v1/groups").await {
        Ok(listed) => listed,
        Err(response) => return response,
    };
    let rows: String = items(&listed["groups"])
        .map(|group| {
            let devices: Vec<String> = items(&group["devices"])
                .filter_map(Value::as_str)
                .map(escape)
                .collect();
            format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td></tr>",
                escape(group["name"].as_str().unwrap_or_default()),
                devices.len(),
                if devices.is_empty() {
                    "—".to_owned()
                } else {
                    devices.join(", ")
                }
            )
        })
        .collect();
    let body = if rows.is_empty() {
        "<p>No groups you can see.</p>".to_owned()
    } else {
        format!(
            "<table><thead><tr><th>Group</th><th>Devices</th><th>Members</th></tr></thead>\
             <tbody>{rows}</tbody></table>"
        )
    };
    page(StatusCode::OK, "Groups", Some(&session), &body)
}

/// The names of the device's flags for which `pick` gives some text, each with it.
fn flags_where(device: &Value, pick: impl Fn(&Value) -> Option<String>) -> String {
    let listed: Vec<String> = items(&device["flags"])
        .filter_map(|flag| {
            let name = escape(flag["name"].as_str().unwrap_or_default());
            pick(flag).map(|text| {
                if text.is_empty() {
                    name
                } else {
                    format!("{name} ({text})")
                }
            })
        })
        .collect();
    if listed.is_empty() {
        "—".to_owned()
    } else {
        listed.join("<br>")
    }
}

async fn devices_page(State(ui): State<Ui>, headers: HeaderMap) -> Response {
    let session = match ui.session(&headers).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    let listed = match ui.read(&session, "/v1/devices").await {
        Ok(listed) => listed,
        Err(response) => return response,
    };
    let text = |value: &Value| value.as_str().map_or("—".to_owned(), escape);
    let rows: String = items(&listed["devices"])
        .map(|device| {
            let held = device["held_set"]
                .as_i64()
                .map_or("none".to_owned(), |set| format!("set {set}"));
            let refusal = match device["refusal"].as_object() {
                Some(refusal) => format!(
                    "<strong class=\"refused\">set {} refused</strong>: {}",
                    refusal["set"].as_i64().unwrap_or_default(),
                    escape(refusal["reason"].as_str().unwrap_or_default())
                ),
                None => "—".to_owned(),
            };
            let reverted = flags_where(device, |flag| {
                (flag["state"] == "reverted").then(|| {
                    flag["revert_reason"]
                        .as_str()
                        .map(escape)
                        .unwrap_or_default()
                })
            });
            let on = flags_where(device, |flag| {
                matches!(flag["state"].as_str(), Some("on_trial" | "confirmed"))
                    .then(|| escape(flag["state"].as_str().unwrap_or_default()).replace('_', " "))
            });
            let pending = flags_where(device, |flag| {
                if flag["waiting_for_restart"] == true {
                    Some("waiting for a restart".to_owned())
                } else {
                    (flag["pending"] == true).then(String::new)
                }
            });
            format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{held}</td><td>{refusal}</td>\
                 <td>{on}</td><td>{reverted}</td><td>{pending}</td></tr>",
                escape(device["id"].as_str().unwrap_or_default()),
                text(&device["firmware_version"]),
                text(&device["hardware_revision"]),
                time(device["last_check_in"].as_i64().unwrap_or_default()),
            )
        })
        .collect();
    let body = if rows.is_empty() {
        "<p>No devices you can see have checked in.</p>".to_owned()
    } else {
        format!(
            "<table><thead><tr><th>Device</th><th>Firmware</th><th>Hardware</th>\
             <th>Last check-in</th><th>Held set</th><th>Refusal</th><th>On</th><th>Reverted</th>\
             <th>Pending</th></tr></thead><tbody>{rows}</tbody></table>"
        )
    };
    page(StatusCode::OK, "Devices", Some(&session), &body)
}

async fn change_log_page(State(ui): State<Ui>, headers: HeaderMap) -> Response {
    let session = match ui.session(&headers).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    let listed = match ui.read(&session, "/v1/change-log").await {
        Ok(listed) => listed,
        Err(response) => return response,
    };
    let entries: Vec<&Value> = items(&listed["entries"]).collect();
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
    let body = if rows.is_empty() {
        "<p>No changes yet.</p>".to_owned()
    } else {
        format!(
            "<p>Newest first.</p><table><thead><tr><th>When</th><th>By</th><th>Action</th>\
             <th>Detail</th></tr></thead><tbody>{rows}</tbody></table>"
        )
    };
    page(StatusCode::OK, "Change log", Some(&session), &body)
}

// Changing a flag: confirmed first, with the number of devices it reaches.

#[derive(Deserialize)]
struct Change {
    #[serde(default)]
    csrf: String,
    /// `on`, `off`, `unset`, `kill` or `lift`.
    change: String,
    /// For a setting: `all`, `group` or `device`.
    #[serde(default)]
    scope: String,
    /// The group or device a setting is for.
    #[serde(default)]
    target: String,
    /// `yes` once the person has confirmed the change.
    #[serde(default)]
    confirmed: String,
}

/// What a change does: the API call, what it is in words, and how its reach is counted.
struct Planned {
    method: Method,
    path: String,
    body: Option<Value>,
    words: String,
    reach: Reach,
}

enum Reach {
    /// Every device that has checked in.
    AllDevices,
    /// The devices in a group.
    Group(String),
    /// One device.
    Device,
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
            reach: Reach::AllDevices,
        }),
        "lift" => Ok(Planned {
            method: Method::DELETE,
            path: format!("{base}/kill"),
            body: None,
            words: format!(
                "Lift the kill on {shown}. Unless the server keeps settings on lift, this also \
                 clears its settings, so it stays off until someone sets it again."
            ),
            reach: Reach::AllDevices,
        }),
        value @ ("on" | "off" | "unset") => {
            let target = change.target.trim();
            let (path, scope, reach) = match change.scope.as_str() {
                "all" => (
                    format!("{base}/settings/all"),
                    "all devices".to_owned(),
                    Reach::AllDevices,
                ),
                "group" if !target.is_empty() => (
                    format!("{base}/settings/groups/{}", segment(target)),
                    format!("the group {}", escape(target)),
                    Reach::Group(target.to_owned()),
                ),
                "device" if !target.is_empty() => (
                    format!("{base}/settings/devices/{}", segment(target)),
                    format!("the device {}", escape(target)),
                    Reach::Device,
                ),
                "group" | "device" => {
                    return Err(format!("name the {} the setting is for", change.scope));
                }
                _ => return Err("choose all devices, a group or a device".to_owned()),
            };
            let words = match value {
                "unset" => format!("Remove the setting of {shown} for {scope}."),
                _ => format!("Set {shown} {value} for {scope}."),
            };
            Ok(Planned {
                method: Method::PUT,
                path,
                body: Some(json!({"value": value})),
                words,
                reach,
            })
        }
        _ => Err("choose on, off, unset, kill or lift".to_owned()),
    }
}

async fn change(
    State(ui): State<Ui>,
    headers: HeaderMap,
    Path(flag): Path<String>,
    Form(change): Form<Change>,
) -> Response {
    let session = match ui.session(&headers).await {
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
            Ok(_) => see_other("/ui/flags", None),
            Err((status, message)) => problem(status, Some(&session), &message),
        };
    }
    // A role without devices.read may change a flag it can't count the devices of.
    let counts = roles::has(&session.caller, Permission::DevicesRead);
    let reach = match &planned.reach {
        Reach::Device => "It reaches 1 device.".to_owned(),
        Reach::AllDevices if !counts => "It reaches every device that has checked in.".to_owned(),
        Reach::Group(_) if !counts => "It reaches the devices in the group.".to_owned(),
        Reach::AllDevices => match ui.read(&session, "/v1/devices").await {
            Ok(listed) => {
                let count = items(&listed["devices"]).count();
                format!(
                    "It reaches {}: every device that has checked in.",
                    devices(count)
                )
            }
            Err(response) => return response,
        },
        Reach::Group(group) => match ui.read(&session, "/v1/groups").await {
            Ok(listed) => {
                let count = items(&listed["groups"])
                    .find(|listed| listed["name"] == group.as_str())
                    .map_or(0, |listed| items(&listed["devices"]).count());
                format!("It reaches {}: those in the group.", devices(count))
            }
            Err(response) => return response,
        },
    };
    let hidden = |name: &str, value: &str| {
        format!(
            "<input type=\"hidden\" name=\"{name}\" value=\"{}\">",
            escape(value)
        )
    };
    let body = format!(
        "<p>{}</p><p class=\"reach\">{reach}</p>\
         <form method=\"post\" action=\"/ui/flags/{}/change\">{}{}{}{}{}\
         <button>Confirm</button> <a href=\"/ui/flags\">Cancel</a></form>",
        planned.words,
        segment(&flag),
        session.csrf_field(),
        hidden("change", &change.change),
        hidden("scope", &change.scope),
        hidden("target", &change.target),
        hidden("confirmed", "yes"),
    );
    page(StatusCode::OK, "Confirm the change", Some(&session), &body)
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
