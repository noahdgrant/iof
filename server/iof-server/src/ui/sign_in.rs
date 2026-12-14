//! Signing a person in with the OIDC provider and out again (IOF-163, IOF-164). See
//! "Sign-in" in `design/ui.md`. The sign-in page is the web application's, at `/sign-in`:
//! each way a sign-in can fail leads back there, and the page says what went wrong.

use axum::Router;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Form, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use serde::Deserialize;

use super::app::{is_page, plain};
use super::{SESSION, Ui, Unanswered, cookie_value, private};
use crate::people;

/// The cookie that ties a sign-in under way to the browser that began it.
const SIGN_IN: &str = "iof_sign_in";
/// The cookie that holds the page of the web application a sign-in under way returns to.
const RETURN: &str = "iof_return";
/// The longest path a sign-in returns to, which fits in a cookie.
const LONGEST_RETURN: usize = 2048;
/// The application's page that offers a sign-in.
const PAGE: &str = "/sign-in";

pub(super) fn routes() -> Router<Ui> {
    Router::new()
        .route("/sign-in/start", get(start))
        .route("/callback", get(callback))
        .route("/sign-out", post(sign_out))
}

/// Why a sign-in did not finish. The sign-in page has words for each (`web/src/signin/`), so
/// that a link to it can't make it say anything else.
#[derive(Clone, Copy)]
enum Failure {
    /// The provider could not be reached.
    Unreachable,
    /// The provider answered that it signs the person in to nothing.
    Refused,
    /// The browser came back without a code and state.
    Incomplete,
    /// The browser came back with the state of no sign-in it began.
    NotBegunHere,
    /// It took longer than a session lasts, or came back twice.
    Expired,
    /// The provider's answer failed the checks on it.
    Unchecked,
    /// The server failed, and its log says how.
    Server,
}

impl Failure {
    fn code(self) -> &'static str {
        match self {
            Failure::Unreachable => "unreachable",
            Failure::Refused => "refused",
            Failure::Incomplete => "incomplete",
            Failure::NotBegunHere => "not-begun-here",
            Failure::Expired => "expired",
            Failure::Unchecked => "unchecked",
            Failure::Server => "server",
        }
    }

    /// The answer to a sign-in that failed: on to the sign-in page, which says why and
    /// offers another, still for the page `next`.
    fn answer(self, next: Option<&str>) -> Response {
        let back = next
            .map(|next| format!("&back={}", utf8_percent_encode(next, NON_ALPHANUMERIC)))
            .unwrap_or_default();
        see_other(&format!("{PAGE}?failed={}{back}", self.code()))
    }
}

/// Notes a failure of the server's own in its log.
fn logged(error: impl std::fmt::Display) -> Failure {
    eprintln!("iof-server: web UI sign-in: {error}");
    Failure::Server
}

/// A 303 to `location`.
fn see_other(location: &str) -> Response {
    private((StatusCode::SEE_OTHER, [(header::LOCATION, location)]).into_response())
}

/// Sets a cookie for `max_age_seconds`, out of reach of scripts and other sites' posts.
fn set_cookie(response: &mut Response, name: &str, value: &str, max_age_seconds: u64) {
    let cookie = format!(
        "{name}={value}; Path=/; Max-Age={max_age_seconds}; HttpOnly; Secure; SameSite=Lax"
    );
    if let Ok(value) = HeaderValue::from_str(&cookie) {
        response.headers_mut().append(header::SET_COOKIE, value);
    }
}

/// `path` if it is a page of the web application, so a sign-in sends the browser nowhere
/// else.
fn returnable(path: &str) -> Option<&str> {
    let plain = path.len() <= LONGEST_RETURN && path.bytes().all(|byte| byte.is_ascii_graphic());
    (is_page(path) && plain).then_some(path)
}

#[derive(Deserialize)]
struct Start {
    /// The page of the web application to return to.
    next: Option<String>,
}

/// Sends the browser to the provider, remembering the sign-in for as long as a session
/// would last.
async fn start(State(ui): State<Ui>, headers: HeaderMap, uri: Uri) -> Response {
    let next = Query::<Start>::try_from_uri(&uri)
        .ok()
        .and_then(|Query(start)| start.next);
    let next = next.as_deref().and_then(returnable);
    let Some(sign_in) = &ui.sign_in else {
        return see_other(PAGE);
    };
    let lasts = sign_in.oidc.session_seconds.get();
    let begun = match begin(&ui, sign_in, lasts).await {
        Ok(begun) => begun,
        Err(failure) => return failure.answer(next),
    };
    let mut response = see_other(&begun.url);
    set_cookie(&mut response, SIGN_IN, &begun.state, lasts);
    match next {
        Some(next) => {
            let next = utf8_percent_encode(next, NON_ALPHANUMERIC).to_string();
            set_cookie(&mut response, RETURN, &next, lasts);
        }
        // One left by a sign-in that never ended would send this one there.
        None if cookie_value(&headers, RETURN).is_some() => {
            set_cookie(&mut response, RETURN, "", 0);
        }
        None => {}
    }
    response
}

async fn begin(
    ui: &Ui,
    sign_in: &super::SignIn,
    lasts: u64,
) -> Result<crate::oidc::Start, Failure> {
    let begun = sign_in.provider.start().await.map_err(|message| {
        logged(message);
        Failure::Unreachable
    })?;
    let now = (ui.clock)();
    let mut connection = ui.pool.acquire().await.map_err(logged)?;
    people::begin_sign_in(
        &mut connection,
        &begun.state,
        &begun.nonce,
        &begun.verifier,
        now.saturating_add(milliseconds(lasts)),
        now,
    )
    .await
    .map_err(logged)?;
    Ok(begun)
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
    let Some(sign_in) = &ui.sign_in else {
        return see_other(PAGE);
    };
    // The cookie is the browser's to change, so what it names is checked again.
    let next =
        cookie_value(&headers, RETURN).and_then(|next| percent_decode_str(next).decode_utf8().ok());
    let next = next.as_deref().and_then(returnable);
    let callback = query.ok().map(|Query(callback)| callback);
    let token = match finish(&ui, sign_in, &headers, callback).await {
        Ok(token) => token,
        Err(failure) => return failure.answer(next),
    };
    let mut response = see_other(next.unwrap_or("/flags"));
    let lasts = sign_in.oidc.session_seconds.get();
    set_cookie(&mut response, SESSION, &token, lasts);
    set_cookie(&mut response, SIGN_IN, "", 0);
    if cookie_value(&headers, RETURN).is_some() {
        set_cookie(&mut response, RETURN, "", 0);
    }
    response
}

/// The token of the session the person gets.
async fn finish(
    ui: &Ui,
    sign_in: &super::SignIn,
    headers: &HeaderMap,
    callback: Option<Callback>,
) -> Result<String, Failure> {
    let callback = callback.ok_or(Failure::Incomplete)?;
    if let Some(error) = callback.error {
        // Anyone can call this route, so what it was sent is logged as data.
        logged(format!("the identity provider refused it: {error:?}"));
        return Err(Failure::Refused);
    }
    let (Some(code), Some(state)) = (callback.code, callback.state) else {
        return Err(Failure::Incomplete);
    };
    if cookie_value(headers, SIGN_IN) != Some(state.as_str()) {
        return Err(Failure::NotBegunHere);
    }
    let now = (ui.clock)();
    let pending = {
        let mut connection = ui.pool.acquire().await.map_err(logged)?;
        people::take_sign_in(&mut connection, &state, now)
            .await
            .map_err(logged)?
    };
    let (nonce, verifier) = pending.ok_or(Failure::Expired)?;
    let groups_claim = sign_in.oidc.groups_claim.as_deref();
    let identity = sign_in
        .provider
        .finish(&code, &verifier, &nonce, now.div_euclid(1000), groups_claim)
        .await
        .map_err(|message| {
            logged(message);
            Failure::Unchecked
        })?;
    let mut connection = ui.pool.acquire().await.map_err(logged)?;
    let issuer = sign_in.provider.issuer();
    let person = people::sign_in(&mut connection, issuer, &identity, &sign_in.oidc.map, now)
        .await
        .map_err(logged)?;
    let ends = now.saturating_add(milliseconds(sign_in.oidc.session_seconds.get()));
    people::open_session(&mut connection, person, ends)
        .await
        .map_err(logged)
}

#[derive(Deserialize)]
struct SignOut {
    #[serde(default)]
    csrf: String,
}

/// Ends the session, and goes to the sign-in page.
async fn sign_out(
    State(ui): State<Ui>,
    headers: HeaderMap,
    uri: Uri,
    Form(form): Form<SignOut>,
) -> Response {
    let failed = |error: String| {
        eprintln!("iof-server: web UI: {error}");
        plain(
            StatusCode::INTERNAL_SERVER_ERROR,
            "The server could not sign you out; see its log.\n",
        )
    };
    let session = match ui.find_session(&headers, &uri).await {
        Ok(session) => session,
        Err(Unanswered::SignedOut) => return see_other(PAGE),
        Err(Unanswered::NoProject(error) | Unanswered::Failed(error)) => return failed(error),
    };
    if form.csrf != session.csrf() {
        return plain(
            StatusCode::FORBIDDEN,
            "This did not come from this session's own page. Go back, load the page again and sign out.\n",
        );
    }
    let closed = match ui.pool.acquire().await {
        Ok(mut connection) => people::close_session(&mut connection, &session.token).await,
        Err(error) => return failed(error.to_string()),
    };
    if let Err(error) = closed {
        return failed(error.to_string());
    }
    let mut response = see_other(PAGE);
    set_cookie(&mut response, SESSION, "", 0);
    response
}
