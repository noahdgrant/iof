//! What the server does for the web application (IOF-59, IOF-163, IOF-164, IOF-166), called
//! as the application in a browser calls it: sign-in through a test OIDC provider, the
//! session's cookie, and the operator API under `/api`. Each test has its own database, clock
//! and provider. The application itself is tested in `web/` and `tests/ui`. See
//! design/ui.md.

#[path = "support/provider.rs"]
mod provider;
use iof_server_test_support::component as support;
use iof_server_test_support::database as test_database;

use std::num::NonZeroU64;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use iof_protocol::report::{Declared, Full, Report, State};
use provider::{CLIENT_ID, CLIENT_SECRET, TestProvider};
use serde_json::{Value, json};
use sqlx::AnyPool;
use tower::ServiceExt;

use iof_server::config::{Mapping, Oidc};
use iof_server::oidc::{Identity, Provider};
use iof_server::roles::{Access, Role};
use iof_server::signer::Credential;
use iof_server::ui::SignIn;
use iof_server::{api, database, keys, people, reports};

/// The clock's reading when a test starts, in Unix milliseconds: 2025-12-02 00:00:00 UTC.
const START: i64 = 1_764_633_600_000;

/// How long a session lasts in these tests.
const SESSION_SECONDS: u64 = 3600;

/// What a browser got back.
struct Page {
    status: StatusCode,
    location: Option<String>,
    cookies: Vec<String>,
    headers: axum::http::HeaderMap,
    body: String,
}

struct Ui {
    _dir: tempfile::TempDir,
    pool: AnyPool,
    clock: Arc<AtomicI64>,
    provider: Option<TestProvider>,
    /// The key of the admin "alice", who arranges each test through the API.
    alice: String,
    /// The server is one whose configuration has no `[webhooks]` table.
    webhooks_off: bool,
}

impl Ui {
    /// A UI with sign-in through a test provider whose group "iof-ops" maps to operator,
    /// "lab-team" to a viewer limited to "lab", and "iof-viewers" to viewer.
    async fn new() -> Self {
        Self::build(Some(TestProvider::start().await)).await
    }

    /// A UI on a server with no `[oidc]` table.
    async fn without_sign_in() -> Self {
        Self::build(None).await
    }

    async fn build(provider: Option<TestProvider>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = test_database::database(dir.path());
        database::migrate(&path).await.unwrap();
        let pool = database::pool(&path).await.unwrap();
        let mut connection = pool.acquire().await.unwrap();
        let (_, alice) = keys::create(
            &mut connection,
            "alice",
            keys::Kind::Operator,
            Some(&Access::unlimited(Role::Admin)),
            "test",
            0,
        )
        .await
        .unwrap();
        drop(connection);
        Self {
            _dir: dir,
            pool,
            clock: Arc::new(AtomicI64::new(START)),
            provider,
            alice,
            webhooks_off: false,
        }
    }

    fn oidc(&self) -> Oidc {
        let issuer = self.provider.as_ref().unwrap().issuer.clone();
        Oidc {
            issuer,
            client_id: CLIENT_ID.to_owned(),
            client_secret_file: "unused".into(),
            redirect_url: "https://iof.example/callback".to_owned(),
            session_seconds: NonZeroU64::new(SESSION_SECONDS).unwrap(),
            groups_claim: Some("groups".to_owned()),
            map: vec![
                mapping("iof-ops", Role::Operator, None),
                mapping("lab-team", Role::Viewer, Some(&["lab"])),
                mapping("iof-viewers", Role::Viewer, None),
                mapping("iof-admins", Role::Admin, None),
                Mapping {
                    own_flags: true,
                    ..mapping("devs", Role::Operator, None)
                },
                mapping("stoppers", Role::Custom("stopper".to_owned()), None),
            ],
        }
    }

    fn router(&self) -> Router {
        let clock = self.clock.clone();
        let sign_in = self.provider.as_ref().map(|provider| {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("secret");
            std::fs::write(&file, CLIENT_SECRET).unwrap();
            std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o600))
                .unwrap();
            let client = Provider::new(
                &provider.issuer,
                CLIENT_ID,
                Credential::read(&file).unwrap(),
                "https://iof.example/callback",
                Duration::from_secs(5),
                Duration::ZERO,
            )
            .unwrap();
            // A hook a test runs is local, so http, and asked again without a wait.
            let sign_in = SignIn::new(client, self.oidc()).decision_hooks(
                iof_server::decision_hooks::Settings {
                    allow_http: true,
                    first_wait: Duration::ZERO,
                    ..Default::default()
                },
            );
            Arc::new(if self.webhooks_off {
                sign_in.webhooks(None)
            } else {
                sign_in
            })
        });
        iof_server::ui::router(
            self.pool.clone(),
            false,
            Arc::new(move || clock.load(Ordering::SeqCst)),
            sign_in,
            false,
        )
    }

    /// Makes a request as a browser holding `cookies`, with a form body when given.
    async fn browse(
        &self,
        method: Method,
        uri: &str,
        cookies: &[&str],
        form: Option<&str>,
    ) -> Page {
        let mut request = Request::builder().method(method).uri(uri);
        if !cookies.is_empty() {
            request = request.header(header::COOKIE, cookies.join("; "));
        }
        let request = match form {
            Some(form) => request
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(form.to_owned())),
            None => request.body(Body::empty()),
        }
        .unwrap();
        let response = self.router().oneshot(request).await.unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let location = headers
            .get(header::LOCATION)
            .map(|value| value.to_str().unwrap().to_owned());
        let cookies = headers
            .get_all(header::SET_COOKIE)
            .iter()
            .map(|value| value.to_str().unwrap().to_owned())
            .collect();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        Page {
            status,
            location,
            cookies,
            headers,
            body: String::from_utf8(bytes.to_vec()).unwrap(),
        }
    }

    async fn get(&self, uri: &str, cookies: &[&str]) -> Page {
        self.browse(Method::GET, uri, cookies, None).await
    }

    /// Calls the operator API as alice.
    async fn api(&self, method: Method, path: &str, body: Option<Value>) -> Value {
        let clock = self.clock.clone();
        let router = api::router(
            self.pool.clone(),
            false,
            Arc::new(move || clock.load(Ordering::SeqCst)),
            Vec::new(),
        );
        let request = Request::builder()
            .method(method.clone())
            .uri(path)
            .header(header::AUTHORIZATION, format!("Bearer {}", self.alice));
        let request = match body {
            Some(body) => request
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string())),
            None => request.body(Body::empty()),
        }
        .unwrap();
        let response = router.oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        assert!(status.is_success(), "{method} {path}: {status} {value}");
        value
    }

    /// A signed-in person in the provider group `provider_group`, and the cookie that
    /// carries their session.
    async fn signed_in(&self, name: &str, provider_group: &str) -> (i64, String) {
        let identity = Identity {
            subject: format!("sub-{name}"),
            name: name.to_owned(),
            groups: vec![provider_group.to_owned()],
        };
        let mut connection = self.pool.acquire().await.unwrap();
        let person = people::sign_in(
            &mut connection,
            &self.oidc().issuer,
            &identity,
            &self.oidc().map,
            START,
        )
        .await
        .unwrap();
        let token = people::open_session(&mut connection, person, START + 1000 * 3600)
            .await
            .unwrap();
        (person, format!("iof_session={token}"))
    }

    /// The token a change of the session whose cookie is `cookie` carries.
    async fn csrf(&self, cookie: &str) -> String {
        let session = self.app_read("/api/session", cookie).await;
        session.body["csrf"].as_str().unwrap().to_owned()
    }

    /// A device that checked in with a full report declaring `new-radio` and `dark-mode`.
    async fn device(&self, id: &str, states: Vec<State>, held_set: Option<u64>) {
        let report = Report {
            version: (1, 0),
            device_id: id.to_owned(),
            sequence: 1,
            held_set,
            full: Some(Full {
                firmware_version: "1.2.0".to_owned(),
                hardware_revision: "B".to_owned(),
                declared: ["new-radio", "dark-mode"]
                    .iter()
                    .map(|name| Declared {
                        name: (*name).to_owned(),
                        restart: false,
                    })
                    .collect(),
            }),
            states,
            refusal: None,
            key_ids: Some(vec![1]),
            fields: None,
            take: None,
        };
        let mut connection = self.pool.acquire().await.unwrap();
        reports::apply(&mut connection, "default", id, Some(&report), START)
            .await
            .unwrap();
    }

    /// Two flags, the group "lab" holding "d1", and the devices "d1" and "d2".
    async fn fleet(&self) {
        self.api(
            Method::POST,
            "/v1/flags",
            Some(json!({"name": "new-radio", "description": "The <b>new</b> radio"})),
        )
        .await;
        self.api(
            Method::POST,
            "/v1/flags",
            Some(json!({"name": "dark-mode"})),
        )
        .await;
        self.api(Method::POST, "/v1/groups", Some(json!({"name": "lab"})))
            .await;
        self.api(
            Method::PUT,
            "/v1/groups/lab/devices",
            Some(json!({"devices": ["d1"]})),
        )
        .await;
        self.device("d1", vec![], None).await;
        self.device("d2", vec![], None).await;
    }

    async fn flag(&self, name: &str) -> Value {
        let flags = self.api(Method::GET, "/v1/flags", None).await;
        flags["flags"]
            .as_array()
            .unwrap()
            .iter()
            .find(|flag| flag["name"] == name)
            .unwrap()
            .clone()
    }
}

fn mapping(provider_group: &str, role: Role, groups: Option<&[&str]>) -> Mapping {
    Mapping {
        provider_group: provider_group.to_owned(),
        role,
        groups: groups.map(|groups| groups.iter().map(|group| (*group).to_owned()).collect()),
        own_flags: false,
        project: None,
    }
}

/// The `name=value` part of a Set-Cookie header named `name`.
fn set_cookie<'a>(page: &'a Page, name: &str) -> &'a str {
    page.cookies
        .iter()
        .find(|cookie| cookie.starts_with(&format!("{name}=")))
        .unwrap_or_else(|| panic!("no {name} cookie in {:?}", page.cookies))
        .split(';')
        .next()
        .unwrap()
}

/// The answer to a sign-in that failed: on to the sign-in page, which says why and offers
/// another, with no session.
#[track_caller]
fn failed(page: &Page, sent_to: &str) {
    assert_eq!(page.status, StatusCode::SEE_OTHER, "{}", page.body);
    assert_eq!(page.location.as_deref(), Some(sent_to));
    assert!(
        page.cookies
            .iter()
            .all(|cookie| !cookie.starts_with("iof_session=")),
        "{:?}",
        page.cookies
    );
}

// Sign-in: IOF-163, IOF-164.

#[tokio::test]
async fn a_person_signs_in_through_the_provider_and_gets_a_session() {
    let ui = Ui::new().await;
    let provider = ui.provider.as_ref().unwrap();

    let start = ui.get("/sign-in/start", &[]).await;
    assert_eq!(start.status, StatusCode::SEE_OTHER);
    let sent = reqwest::Url::parse(start.location.as_deref().unwrap()).unwrap();
    let query: std::collections::HashMap<String, String> =
        sent.query_pairs().into_owned().collect();
    assert!(
        sent.as_str()
            .starts_with(&format!("{}/authorize?", provider.issuer))
    );
    let state_cookie = set_cookie(&start, "iof_sign_in").to_owned();
    assert_eq!(state_cookie, format!("iof_sign_in={}", query["state"]));
    // The provider signs the person in and sends the browser back with a code.
    let mut claims = provider.claims("ann", &query["nonce"], START / 1000 + 600);
    claims["name"] = json!("Ann");
    claims["groups"] = json!(["iof-ops"]);
    provider.answer_code("c-1", &provider.rs256(&claims)).await;

    let back = ui
        .get(
            &format!("/callback?code=c-1&state={}", query["state"]),
            &[&state_cookie],
        )
        .await;

    assert_eq!(back.status, StatusCode::SEE_OTHER, "{}", back.body);
    assert_eq!(back.location.as_deref(), Some("/flags"));
    let session = back
        .cookies
        .iter()
        .find(|cookie| cookie.starts_with("iof_session="))
        .unwrap();
    assert!(
        session.ends_with("; Path=/; Max-Age=3600; HttpOnly; Secure; SameSite=Lax"),
        "{session}"
    );
    let signed_in = ui
        .app_read("/api/session", set_cookie(&back, "iof_session"))
        .await;
    assert_eq!(signed_in.body["name"], "Ann", "{}", signed_in.body);
    assert_eq!(signed_in.body["role"], "operator");
    let listed = ui.api(Method::GET, "/v1/people", None).await;
    assert_eq!(listed["people"][0]["subject"], "ann");
    assert_eq!(listed["people"][0]["role"], "operator");
    assert_eq!(listed["people"][0]["access_from"], "provider");
}

#[tokio::test]
async fn a_callback_not_begun_in_this_browser_or_used_twice_is_refused() {
    let ui = Ui::new().await;
    let provider = ui.provider.as_ref().unwrap();
    let start = ui.get("/sign-in/start", &[]).await;
    let sent = reqwest::Url::parse(start.location.as_deref().unwrap()).unwrap();
    let query: std::collections::HashMap<String, String> =
        sent.query_pairs().into_owned().collect();
    let state = &query["state"];
    let cookie = format!("iof_sign_in={state}");
    let claims = provider.claims("ann", &query["nonce"], START / 1000 + 600);
    provider.answer_code("c-1", &provider.es256(&claims)).await;
    let callback = format!("/callback?code=c-1&state={state}");

    let other_browser = ui.get(&callback, &["iof_sign_in=another"]).await;
    let first = ui.get(&callback, &[&cookie]).await;
    let again = ui.get(&callback, &[&cookie]).await;

    failed(&other_browser, "/sign-in?failed=not-begun-here");
    assert_eq!(first.location.as_deref(), Some("/flags"));
    failed(&again, "/sign-in?failed=expired");
}

#[tokio::test]
async fn a_sign_in_that_takes_longer_than_a_session_has_expired() {
    let ui = Ui::new().await;
    let start = ui.get("/sign-in/start", &[]).await;
    let sent = reqwest::Url::parse(start.location.as_deref().unwrap()).unwrap();
    let query: std::collections::HashMap<String, String> =
        sent.query_pairs().into_owned().collect();
    ui.clock
        .fetch_add(1000 * SESSION_SECONDS as i64, Ordering::SeqCst);

    let back = ui
        .get(
            &format!("/callback?code=c-1&state={}", query["state"]),
            &[&format!("iof_sign_in={}", query["state"])],
        )
        .await;

    failed(&back, "/sign-in?failed=expired");
}

#[tokio::test]
async fn a_token_the_checks_refuse_gives_no_session() {
    let ui = Ui::new().await;
    let provider = ui.provider.as_ref().unwrap();
    let start = ui.get("/sign-in/start", &[]).await;
    let sent = reqwest::Url::parse(start.location.as_deref().unwrap()).unwrap();
    let query: std::collections::HashMap<String, String> =
        sent.query_pairs().into_owned().collect();
    let claims = provider.claims("ann", "some-other-nonce", START / 1000 + 600);
    provider.answer_code("c-1", &provider.es256(&claims)).await;

    let back = ui
        .get(
            &format!("/callback?code=c-1&state={}", query["state"]),
            &[&format!("iof_sign_in={}", query["state"])],
        )
        .await;

    failed(&back, "/sign-in?failed=unchecked");
    let listed = ui.api(Method::GET, "/v1/people", None).await;
    assert_eq!(listed["people"], json!([]));
}

#[tokio::test]
async fn the_providers_refusal_leads_back_to_the_sign_in_page_without_its_words() {
    let ui = Ui::new().await;

    // Anyone can make a browser come back so: the words are theirs, and are not shown.
    let back = ui
        .get("/callback?error=call%20555&state=s", &["iof_sign_in=s"])
        .await;
    let bare = ui.get("/callback", &[]).await;
    let twice = ui.get("/callback?code=a&code=b&state=s", &[]).await;

    failed(&back, "/sign-in?failed=refused");
    failed(&bare, "/sign-in?failed=incomplete");
    failed(&twice, "/sign-in?failed=incomplete");
}

#[tokio::test]
async fn a_provider_out_of_reach_leads_back_to_the_sign_in_page() {
    let mut ui = Ui::new().await;
    // Nothing listens on port 1.
    ui.provider.as_mut().unwrap().issuer = "http://127.0.0.1:1".to_owned();

    let start = ui.get("/sign-in/start?next=%2Fgroups", &[]).await;

    failed(&start, "/sign-in?failed=unreachable&back=%2Fgroups");
}

#[tokio::test]
async fn a_failed_sign_in_still_knows_the_page_it_was_for() {
    let ui = Ui::new().await;

    let back = ui
        .get(
            "/callback?error=access_denied&state=s",
            &["iof_sign_in=s", "iof_return=%2Fflags%3Fq%3Da%26project%3Dp"],
        )
        .await;
    let planted = ui
        .get(
            "/callback?error=access_denied&state=s",
            &["iof_sign_in=s", "iof_return=https%3A%2F%2Fevil.example"],
        )
        .await;

    failed(
        &back,
        "/sign-in?failed=refused&back=%2Fflags%3Fq%3Da%26project%3Dp",
    );
    failed(&planted, "/sign-in?failed=refused");
}

/// Signs "ann" in from `/sign-in/start<query>`, with the cookies `held` besides, and
/// returns the answer to the callback.
async fn signed_in_from(ui: &Ui, query: &str, held: &[&str]) -> Page {
    let provider = ui.provider.as_ref().unwrap();
    let start = ui.get(&format!("/sign-in/start{query}"), held).await;
    let sent = reqwest::Url::parse(start.location.as_deref().unwrap()).unwrap();
    let asked: std::collections::HashMap<String, String> =
        sent.query_pairs().into_owned().collect();
    let claims = provider.claims("ann", &asked["nonce"], START / 1000 + 600);
    provider.answer_code("c-1", &provider.es256(&claims)).await;
    // The browser now holds what `start` set over what it held before.
    let mut cookies: Vec<&str> = held.to_vec();
    let set: Vec<&str> = start
        .cookies
        .iter()
        .map(|cookie| cookie.split(';').next().unwrap())
        .collect();
    for cookie in &set {
        let name = cookie.split_once('=').unwrap().0;
        cookies.retain(|old| !old.starts_with(&format!("{name}=")));
        if !cookie.ends_with('=') {
            cookies.push(cookie);
        }
    }
    ui.get(
        &format!("/callback?code=c-1&state={}", asked["state"]),
        &cookies,
    )
    .await
}

#[tokio::test]
async fn a_sign_in_from_the_application_returns_to_the_page_it_left() {
    let ui = Ui::new().await;

    let back = signed_in_from(&ui, "?next=%2Fflags%3Fq%3Da%26project%3Dp%3Bx", &[]).await;

    assert_eq!(back.status, StatusCode::SEE_OTHER, "{}", back.body);
    assert_eq!(back.location.as_deref(), Some("/flags?q=a&project=p;x"));
    assert!(
        back.cookies
            .iter()
            .any(|cookie| cookie.starts_with("iof_return=; Path=/; Max-Age=0"))
    );
}

#[tokio::test]
async fn a_sign_in_returns_only_to_a_page_of_the_application() {
    let too_long = format!("/{}", "a".repeat(2048));
    for next in [
        "https://evil.example/flags",
        "//evil.example",
        "/%5Cevil.example",
        "/api/session",
        "/flags%0d%0aSet-Cookie:%20a=b",
        "/v1/flags",
        &too_long,
    ] {
        let ui = Ui::new().await;

        let back = signed_in_from(&ui, &format!("?next={next}"), &[]).await;

        assert_eq!(back.location.as_deref(), Some("/flags"), "{next}");
    }
}

#[tokio::test]
async fn a_return_cookie_is_checked_again_and_one_left_over_is_dropped() {
    let ui = Ui::new().await;

    // Begun for no page, after a sign-in for one that never ended.
    let back = signed_in_from(&ui, "", &["iof_return=%2Fgroups"]).await;

    assert_eq!(back.location.as_deref(), Some("/flags"));
    // A cookie someone else planted names another site.
    let provider = ui.provider.as_ref().unwrap();
    let start = ui.get("/sign-in/start", &[]).await;
    let sent = reqwest::Url::parse(start.location.as_deref().unwrap()).unwrap();
    let asked: std::collections::HashMap<String, String> =
        sent.query_pairs().into_owned().collect();
    let claims = provider.claims("ann", &asked["nonce"], START / 1000 + 600);
    provider.answer_code("c-2", &provider.es256(&claims)).await;
    let planted = ui
        .get(
            &format!("/callback?code=c-2&state={}", asked["state"]),
            &[
                &format!("iof_sign_in={}", asked["state"]),
                "iof_return=https%3A%2F%2Fevil.example",
            ],
        )
        .await;

    assert_eq!(planted.location.as_deref(), Some("/flags"));
}

#[tokio::test]
async fn the_application_is_told_when_sign_in_is_off() {
    let ui = Ui::without_sign_in().await;

    let session = ui.get("/api/session", &[]).await;

    assert_eq!(session.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        serde_json::from_str::<Value>(&session.body).unwrap(),
        json!({"error": "the session has ended; sign in again", "sign_in": false})
    );
}

#[tokio::test]
async fn the_servers_routes_include_the_application() {
    let ui = Ui::without_sign_in().await;

    let page = ui.get("/flags", &[]).await;

    // Built with the application or without it, the answer is the application's: its own
    // page, or the one that says there is none.
    assert!(
        page.body.contains("<div id=\"root\">")
            || page.body.contains("built without the web application"),
        "{}",
        page.body
    );
}

#[tokio::test]
async fn without_an_oidc_table_a_sign_in_leads_to_the_page_that_says_it_is_off() {
    let ui = Ui::without_sign_in().await;

    let start = ui.get("/sign-in/start", &[]).await;
    let callback = ui.get("/callback?code=c&state=s", &["iof_sign_in=s"]).await;

    failed(&start, "/sign-in");
    failed(&callback, "/sign-in");
}

#[tokio::test]
async fn signing_out_ends_the_session() {
    let ui = Ui::new().await;
    let (_, cookie) = ui.signed_in("Ann", "iof-viewers").await;
    let csrf = ui.csrf(&cookie).await;

    let forged = ui
        .browse(Method::POST, "/sign-out", &[&cookie], Some("csrf=forged"))
        .await;
    let still = ui.app_read("/api/session", &cookie).await;
    let form = format!("csrf={csrf}");
    let out = ui
        .browse(Method::POST, "/sign-out", &[&cookie], Some(&form))
        .await;
    let after = ui.app_read("/api/session", &cookie).await;
    let again = ui
        .browse(Method::POST, "/sign-out", &[&cookie], Some(&form))
        .await;

    assert_eq!(forged.status, StatusCode::FORBIDDEN);
    assert_eq!(still.status, StatusCode::OK, "{}", still.body);
    assert_eq!(out.status, StatusCode::SEE_OTHER, "{}", out.body);
    assert_eq!(out.location.as_deref(), Some("/sign-in"));
    assert_eq!(set_cookie(&out, "iof_session"), "iof_session=");
    assert_eq!(after.status, StatusCode::UNAUTHORIZED);
    assert_eq!(again.location.as_deref(), Some("/sign-in"));
}

/// Every answer about one request is kept by nothing, loads nothing and is framed by no site.
#[tokio::test]
async fn the_servers_own_answers_carry_the_headers_that_keep_them_safe() {
    let ui = Ui::new().await;
    let (_, cookie) = ui.signed_in("Ann", "iof-viewers").await;
    let sign_out = Some("csrf=forged");
    let held = [cookie.as_str()];
    let read = |uri| ui.get(uri, &held);

    for (what, page) in [
        ("the session", read("/api/session").await),
        ("a list", read("/api/v1/flags").await),
        ("a refusal", read("/api/v1/keys").await),
        ("a sign-in", read("/sign-in/start").await),
        ("a failed sign-in", read("/callback").await),
        (
            "a refused sign-out",
            ui.browse(Method::POST, "/sign-out", &[&cookie], sign_out)
                .await,
        ),
    ] {
        for (header, value) in [
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; frame-ancestors 'none'; base-uri 'none'",
            ),
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::X_FRAME_OPTIONS, "DENY"),
        ] {
            assert_eq!(page.headers[&header], value, "{what}: {header}");
        }
    }
}

// The operator API for the web application, under `/api`.

/// What the web application got back.
struct Answer {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    body: Value,
}

impl Ui {
    /// Makes a request as the web application does in a browser holding `cookie`, with the
    /// CSRF token and the JSON body when given.
    async fn app(
        &self,
        method: Method,
        uri: &str,
        cookie: Option<&str>,
        csrf: Option<&str>,
        body: Option<Value>,
    ) -> Answer {
        let mut request = Request::builder().method(method).uri(uri);
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        if let Some(csrf) = csrf {
            request = request.header("X-IoF-CSRF", csrf);
        }
        let request = match body {
            Some(body) => request
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string())),
            None => request.body(Body::empty()),
        }
        .unwrap();
        let response = self.router().oneshot(request).await.unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        Answer {
            status,
            headers,
            body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        }
    }

    /// Reads `uri` as the person whose session `cookie` is.
    async fn app_read(&self, uri: &str, cookie: &str) -> Answer {
        self.app(Method::GET, uri, Some(cookie), None, None).await
    }

    /// Makes a change as the person whose session `cookie` is, with the token the
    /// application reads from the session route.
    async fn app_change(
        &self,
        cookie: &str,
        method: Method,
        uri: &str,
        body: Option<Value>,
    ) -> Answer {
        let session = self.app_read("/api/session", cookie).await;
        let csrf = session.body["csrf"].as_str().unwrap();
        self.app(method, uri, Some(cookie), Some(csrf), body).await
    }
}

impl Ui {
    /// The project "lab", whose flag `new-radio` has the name of the default project's,
    /// and whose one device is `lab-1`.
    async fn lab(&self) {
        let mut connection = self.pool.acquire().await.unwrap();
        iof_server::projects::create(&mut connection, "lab", START)
            .await
            .unwrap();
        sqlx::raw_sql(
            "INSERT INTO flags (name, description, created_at, project)
                 VALUES ('new-radio', 'Lab only', 1, 'lab');
             INSERT INTO devices (id, first_check_in, last_check_in, project)
                 VALUES ('lab-1', 1, 1, 'lab');",
        )
        .execute(&mut *connection)
        .await
        .unwrap();
    }

    async fn give(&self, project: &str, person: i64, role: Role) {
        let mut connection = self.pool.acquire().await.unwrap();
        people::set_access(&mut connection, project, person, &Access::unlimited(role))
            .await
            .unwrap();
    }

    /// Whether `new-radio` of `project` is disabled.
    async fn disabled(&self, project: &str) -> bool {
        let rows: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM disabled_flags WHERE project = $1 AND flag = 'new-radio'",
        )
        .bind(project)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        rows == 1
    }

    /// Limits the person in `project` to `groups` and, when `own_flags`, to their flags.
    async fn limit(&self, project: &str, person: i64, groups: Option<&[&str]>, own_flags: bool) {
        let access = Access {
            role: Role::Operator,
            groups: groups.map(|groups| groups.iter().map(|group| (*group).to_owned()).collect()),
            own_flags,
        };
        let mut connection = self.pool.acquire().await.unwrap();
        people::set_access(&mut connection, project, person, &access)
            .await
            .unwrap();
    }

    async fn install_admin(&self, person: i64) {
        let mut connection = self.pool.acquire().await.unwrap();
        people::set_install_admin(&mut connection, person, true)
            .await
            .unwrap();
    }

    async fn log(&self) -> Vec<Value> {
        let log = self.api(Method::GET, "/v1/change-log", None).await;
        log["entries"].as_array().unwrap().clone()
    }

    async fn install_plugin(&self, name: &str, built: &str) {
        let mut connection = self.pool.acquire().await.unwrap();
        let (_, installer) =
            keys::create_install_admin(&mut connection, "installer", "test", START)
                .await
                .unwrap();
        drop(connection);
        let body = json!({
            "name": name,
            "component": BASE64.encode(support::component(built)),
            "memory_bytes": 33_554_432,
            "call_timeout_ms": 60_000,
        });
        let request = Request::post("/v1/plugins")
            .header(header::AUTHORIZATION, format!("Bearer {installer}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let router = api::router(self.pool.clone(), false, Arc::new(|| START), Vec::new());
        let response = router.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);
    }

    /// Installs the rollout schedules plugin, grants it the default project and turns it
    /// on, and creates a schedule of `new-radio`.
    async fn schedules(&self) {
        self.schedules_on().await;
        let steps = json!([{"percent": 10, "wait_seconds": 3600}]);
        let body = json!({"flag": "new-radio", "steps": steps, "confirmed_percent": 90});
        self.api(
            Method::POST,
            "/v1/plugins/rollout-schedules/actions/create",
            Some(body),
        )
        .await;
    }

    /// Installs the rollout schedules plugin, grants it the default project and turns it on.
    async fn schedules_on(&self) {
        self.install_plugin("rollout-schedules", "rollout_schedules")
            .await;
        let (_, root) = {
            let mut connection = self.pool.acquire().await.unwrap();
            keys::create_install_admin(&mut connection, "granter", "test", START)
                .await
                .unwrap()
        };
        let router = api::router(self.pool.clone(), false, Arc::new(|| START), Vec::new());
        let grant = json!({
            "projects": ["default"], "role": "operator", "storage_bytes": 1_048_576,
            "clock": true, "events": ["flag.setting_set", "flag.limits_set", "flag.disabled"],
        });
        for (path, body) in [
            ("/v1/plugins/rollout-schedules/grant", grant),
            (
                "/v1/plugins/rollout-schedules/enabled",
                json!({"enabled": true}),
            ),
        ] {
            let request = Request::put(path)
                .header(header::AUTHORIZATION, format!("Bearer {root}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap();
            let response = router.clone().oneshot(request).await.unwrap();
            assert!(response.status().is_success(), "{path}");
        }
    }
}

fn names(list: &Value, field: &str) -> Vec<String> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|entry| entry[field].as_str().unwrap().to_owned())
        .collect()
}

#[track_caller]
fn refused_needing(answer: &Answer, needed: &str) {
    assert_eq!(answer.status, StatusCode::FORBIDDEN, "{}", answer.body);
    let message = answer.body["error"].as_str().unwrap();
    assert!(message.contains(needed), "{message}");
}

#[tokio::test]
async fn the_session_route_says_who_is_signed_in_and_what_they_may_do() {
    let ui = Ui::new().await;
    ui.api(Method::POST, "/v1/groups", Some(json!({"name": "lab"})))
        .await;
    let (_, cookie) = ui.signed_in("Lee", "lab-team").await;

    let mut session = ui.app_read("/api/session", &cookie).await;

    assert_eq!(session.status, StatusCode::OK, "{}", session.body);
    assert_eq!(session.headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(session.headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    let csrf = session.body.as_object_mut().unwrap().remove("csrf");
    assert_eq!(csrf, Some(json!(ui.csrf(&cookie).await)));
    assert_eq!(
        session.body,
        json!({
            "name": "Lee",
            "project": "default",
            "projects": ["default"],
            "default_project": "default",
            "role": "viewer",
            "permissions": ["devices.read", "change-log.read"],
            "groups": ["lab"],
            "own_flags": false,
            "install_admin": false,
            "schedules": false,
            "refresh_seconds": 10,
            "webhooks": true,
        })
    );
}

#[tokio::test]
async fn the_session_route_says_when_rollout_schedules_are_on() {
    let ui = Ui::new().await;
    ui.schedules_on().await;
    let (_, cookie) = ui.signed_in("Vic", "iof-viewers").await;

    let session = ui.app_read("/api/session", &cookie).await;

    assert_eq!(session.body["schedules"], json!(true), "{}", session.body);
}

#[tokio::test]
async fn the_session_route_says_when_webhooks_are_off() {
    let mut ui = Ui::new().await;
    ui.webhooks_off = true;
    let (_, cookie) = ui.signed_in("Ada", "iof-admins").await;

    let session = ui.app_read("/api/session", &cookie).await;

    assert_eq!(session.body["webhooks"], json!(false), "{}", session.body);
}

#[tokio::test]
async fn each_built_in_role_is_allowed_and_refused_as_a_key_of_it_is() {
    let ui = Ui::new().await;
    ui.fleet().await;
    let (_, viewer) = ui.signed_in("Vic", "iof-viewers").await;
    let (_, operator) = ui.signed_in("Ops", "iof-ops").await;
    let (_, admin) = ui.signed_in("Ada", "iof-admins").await;
    let (_, nobody) = ui.signed_in("Noa", "no-such-group").await;

    let read = ui.app_read("/api/v1/flags", &viewer).await;
    let flag = Some(json!({"name": "new-led"}));
    let viewer_made = ui
        .app_change(&viewer, Method::POST, "/api/v1/flags", flag.clone())
        .await;
    let operator_made = ui
        .app_change(&operator, Method::POST, "/api/v1/flags", flag)
        .await;
    let key = Some(json!({"name": "ci", "kind": "operator", "role": "viewer"}));
    let operator_keyed = ui
        .app_change(&operator, Method::POST, "/api/v1/keys", key.clone())
        .await;
    let admin_keyed = ui
        .app_change(&admin, Method::POST, "/api/v1/keys", key)
        .await;
    let no_role = ui.app_read("/api/v1/flags", &nobody).await;
    let no_role_session = ui.app_read("/api/session", &nobody).await;

    assert_eq!(read.status, StatusCode::OK, "{}", read.body);
    assert_eq!(read.headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(
        names(&read.body["flags"], "name"),
        ["dark-mode", "new-radio"]
    );
    refused_needing(&viewer_made, "flags.create");
    assert_eq!(
        operator_made.status,
        StatusCode::CREATED,
        "{}",
        operator_made.body
    );
    refused_needing(&operator_keyed, "keys.manage");
    assert_eq!(
        admin_keyed.status,
        StatusCode::CREATED,
        "{}",
        admin_keyed.body
    );
    refused_needing(&no_role, "no role");
    assert_eq!(no_role_session.body["role"], Value::Null);
    assert_eq!(no_role_session.body["permissions"], json!([]));
    assert_eq!(no_role_session.body["projects"], json!([]));
    let entry = ui.log().await.pop().unwrap();
    assert_eq!(entry["action"], "create_key", "{entry}");
    assert_eq!(entry["by"], "Ada", "{entry}");
    assert_eq!(entry["by_kind"], "person", "{entry}");
}

#[tokio::test]
async fn a_custom_role_allows_only_its_permissions() {
    let ui = Ui::new().await;
    ui.fleet().await;
    ui.api(
        Method::POST,
        "/v1/roles",
        Some(json!({"name": "stopper", "permissions": ["flags.disable"]})),
    )
    .await;
    let (_, cookie) = ui.signed_in("Kim", "stoppers").await;

    let disabled = ui
        .app_change(
            &cookie,
            Method::PUT,
            "/api/v1/flags/new-radio/disable",
            None,
        )
        .await;
    let made = ui
        .app_change(
            &cookie,
            Method::POST,
            "/api/v1/flags",
            Some(json!({"name": "new-led"})),
        )
        .await;

    assert_eq!(disabled.status, StatusCode::NO_CONTENT, "{}", disabled.body);
    refused_needing(&made, "flags.create");
    assert_eq!(ui.flag("new-radio").await["disabled"]["by"], "Kim");
}

#[tokio::test]
async fn a_person_limited_to_groups_reaches_only_their_groups() {
    let ui = Ui::new().await;
    ui.fleet().await;
    let (person, cookie) = ui.signed_in("Gil", "iof-ops").await;
    ui.api(
        Method::PUT,
        &format!("/v1/people/{person}/access"),
        Some(json!({"role": "operator", "groups": ["lab"]})),
    )
    .await;

    let devices = ui.app_read("/api/v1/devices", &cookie).await;
    let on = Some(json!({"value": "on"}));
    let for_group = ui
        .app_change(
            &cookie,
            Method::PUT,
            "/api/v1/flags/new-radio/settings/groups/lab",
            on.clone(),
        )
        .await;
    let for_all = ui
        .app_change(
            &cookie,
            Method::PUT,
            "/api/v1/flags/new-radio/settings/all",
            on.clone(),
        )
        .await;
    let outside = ui
        .app_change(
            &cookie,
            Method::PUT,
            "/api/v1/flags/new-radio/settings/devices/d2",
            on,
        )
        .await;

    assert_eq!(names(&devices.body["devices"], "id"), ["d1"]);
    assert_eq!(
        for_group.status,
        StatusCode::NO_CONTENT,
        "{}",
        for_group.body
    );
    refused_needing(&for_all, "not limited to groups");
    refused_needing(&outside, "lab");
}

#[tokio::test]
async fn a_person_limited_to_their_own_flags_changes_only_those() {
    let ui = Ui::new().await;
    ui.fleet().await;
    let (_, cookie) = ui.signed_in("Dee", "devs").await;

    let made = ui
        .app_change(
            &cookie,
            Method::POST,
            "/api/v1/flags",
            Some(json!({"name": "new-led"})),
        )
        .await;
    let own = ui
        .app_change(&cookie, Method::PUT, "/api/v1/flags/new-led/disable", None)
        .await;
    let other = ui
        .app_change(
            &cookie,
            Method::PUT,
            "/api/v1/flags/new-radio/disable",
            None,
        )
        .await;
    let session = ui.app_read("/api/session", &cookie).await;

    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    assert_eq!(own.status, StatusCode::NO_CONTENT, "{}", own.body);
    refused_needing(&other, "own");
    assert_eq!(session.body["own_flags"], true);
}

#[tokio::test]
async fn the_project_is_the_one_the_url_names_and_the_role_is_the_persons_there() {
    let ui = Ui::new().await;
    ui.fleet().await;
    let (person, ada) = ui.signed_in("Ada", "iof-viewers").await;
    let project = Some(json!({"name": "acme"}));
    let not_yet = ui
        .app_change(&ada, Method::POST, "/api/v1/projects", project.clone())
        .await;
    ui.install_admin(person).await;
    let made = ui
        .app_change(&ada, Method::POST, "/api/v1/projects", project)
        .await;
    let flag = ui
        .app_change(
            &ada,
            Method::POST,
            "/api/v1/flags?project=acme",
            Some(json!({"name": "acme-led"})),
        )
        .await;

    let there = ui.app_read("/api/v1/flags?project=acme", &ada).await;
    let here = ui.app_read("/api/v1/flags", &ada).await;
    // The route refuses a query parameter it doesn't know, so `project` must not reach it.
    let stale = ui
        .app_read("/api/v1/stale-flags?project=acme&active_days=1", &ada)
        .await;
    // Every other parameter does reach it: the route refuses this value.
    let passed_on = ui
        .app_read(
            "/api/v1/stale-flags?project=acme&not_declared_from=nope",
            &ada,
        )
        .await;
    let session = ui.app_read("/api/session?project=acme", &ada).await;
    let unknown = ui.app_read("/api/v1/flags?project=nope", &ada).await;
    let (_, vic) = ui.signed_in("Vic", "iof-viewers").await;
    let no_role_there = ui.app_read("/api/v1/flags?project=acme", &vic).await;

    refused_needing(&not_yet, "install admin");
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    assert_eq!(flag.status, StatusCode::CREATED, "{}", flag.body);
    assert_eq!(names(&there.body["flags"], "name"), ["acme-led"]);
    assert_eq!(
        names(&here.body["flags"], "name"),
        ["dark-mode", "new-radio"]
    );
    assert_eq!(stale.status, StatusCode::OK, "{}", stale.body);
    assert_eq!(passed_on.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        passed_on.body,
        json!({"error": "\"nope\" is not a version"})
    );
    assert_eq!(session.body["install_admin"], true);
    assert_eq!(session.body["project"], "acme");
    assert_eq!(session.body["role"], "admin");
    assert_eq!(session.body["projects"], json!(["acme", "default"]));
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    assert_eq!(
        unknown.body,
        json!({"error": "no project is named \"nope\""})
    );
    refused_needing(&no_role_there, "no role");
}

#[tokio::test]
async fn a_change_without_the_sessions_csrf_token_is_refused() {
    let ui = Ui::new().await;
    let (_, cookie) = ui.signed_in("Ada", "iof-admins").await;
    let (_, other) = ui.signed_in("Bo", "iof-admins").await;
    let others_token = ui.csrf(&other).await;
    let flag = Some(json!({"name": "new-led"}));

    for csrf in [None, Some("forged"), Some(others_token.as_str())] {
        let refused = ui
            .app(
                Method::POST,
                "/api/v1/flags",
                Some(&cookie),
                csrf,
                flag.clone(),
            )
            .await;

        refused_needing(&refused, "X-IoF-CSRF");
    }

    let flags = ui.app_read("/api/v1/flags", &cookie).await;
    assert_eq!(flags.body["flags"], json!([]));
}

#[tokio::test]
async fn without_a_live_session_every_call_is_answered_401() {
    let ui = Ui::new().await;
    let (_, cookie) = ui.signed_in("Ada", "iof-admins").await;
    let csrf = ui.csrf(&cookie).await;
    let ended = json!({"error": "the session has ended; sign in again"});

    for cookie in [None, Some("iof_session=forged")] {
        let read = ui
            .app(Method::GET, "/api/v1/flags", cookie, None, None)
            .await;

        assert_eq!(read.status, StatusCode::UNAUTHORIZED);
        assert_eq!(read.body, ended);
    }

    ui.clock.fetch_add(1000 * 3600, Ordering::SeqCst);
    let session = ui.app_read("/api/session", &cookie).await;
    let change = ui
        .app(
            Method::POST,
            "/api/v1/flags",
            Some(&cookie),
            Some(&csrf),
            Some(json!({"name": "new-led"})),
        )
        .await;

    assert_eq!(session.status, StatusCode::UNAUTHORIZED);
    assert_eq!(session.body, ended);
    assert_eq!(change.status, StatusCode::UNAUTHORIZED);
    assert_eq!(change.headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(
        ui.api(Method::GET, "/v1/flags", None).await["flags"],
        json!([])
    );
}

#[tokio::test]
async fn the_operator_api_at_v1_takes_only_keys() {
    let ui = Ui::new().await;
    let (_, cookie) = ui.signed_in("Ada", "iof-admins").await;
    let csrf = ui.csrf(&cookie).await;
    let clock = ui.clock.clone();
    let server = api::router(
        ui.pool.clone(),
        false,
        Arc::new(move || clock.load(Ordering::SeqCst)),
        Vec::new(),
    )
    .merge(ui.router());
    let request = Request::builder()
        .uri("/v1/flags")
        .header(header::COOKIE, &cookie)
        .header("X-IoF-CSRF", &csrf)
        .body(Body::empty())
        .unwrap();

    let response = server.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

/// A hook is asked, and the person's session is checked again after the wait.
#[tokio::test]
async fn a_change_a_hook_allows_is_made_for_the_person() {
    let ui = Ui::new().await;
    let (_, cookie) = ui.signed_in("Ada", "iof-admins").await;
    ui.api(Method::POST, "/v1/flags", Some(json!({"name": "new-led"})))
        .await;
    let server = wiremock::MockServer::start().await;
    wiremock::Mock::given(wiremock::matchers::method("POST"))
        .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(json!({"allow": true})))
        .expect(1)
        .mount(&server)
        .await;
    register_hook(&ui, &server.uri(), 5000).await;

    let set = ui
        .app_change(
            &cookie,
            Method::PUT,
            "/api/v1/flags/new-led/settings/all",
            Some(json!({"value": "on"})),
        )
        .await;

    assert_eq!(set.status, StatusCode::NO_CONTENT, "{}", set.body);
}

#[tokio::test]
async fn a_role_the_provider_mapping_names_is_not_deleted() {
    let ui = Ui::new().await;
    for name in ["stopper", "spare"] {
        let role = json!({"name": name, "permissions": ["flags.disable"]});
        ui.api(Method::POST, "/v1/roles", Some(role)).await;
    }
    let (_, cookie) = ui.signed_in("Ada", "iof-admins").await;

    let named = ui
        .app_change(&cookie, Method::DELETE, "/api/v1/roles/stopper", None)
        .await;
    let spare = ui
        .app_change(&cookie, Method::DELETE, "/api/v1/roles/spare", None)
        .await;

    assert_eq!(named.status, StatusCode::CONFLICT, "{}", named.body);
    let message = named.body["error"].as_str().unwrap();
    assert!(message.contains("1 OIDC mapping entry"), "{message}");
    assert_eq!(spare.status, StatusCode::NO_CONTENT, "{}", spare.body);
}

#[tokio::test]
async fn a_name_with_markup_or_a_slash_reaches_its_own_flag() {
    let ui = Ui::new().await;
    for name in ["a", "a/<b>"] {
        ui.api(Method::POST, "/v1/flags", Some(json!({ "name": name })))
            .await;
    }
    let (_, cookie) = ui.signed_in("Ann", "iof-ops").await;

    let disabled = ui
        .app_change(
            &cookie,
            Method::PUT,
            "/api/v1/flags/a%2F%3Cb%3E/disable",
            None,
        )
        .await;

    assert_eq!(disabled.status, StatusCode::NO_CONTENT, "{}", disabled.body);
    assert_eq!(ui.flag("a/<b>").await["disabled"]["by"], "Ann");
    assert_eq!(ui.flag("a").await["disabled"], Value::Null);
}

#[tokio::test]
async fn a_person_limited_to_groups_is_not_told_of_a_device_outside_them() {
    let ui = Ui::new().await;
    ui.fleet().await;
    let (_, cookie) = ui.signed_in("Lee", "lab-team").await;

    let inside = ui.app_read("/api/v1/devices/d1", &cookie).await;
    let outside = ui.app_read("/api/v1/devices/d2", &cookie).await;

    assert_eq!(inside.status, StatusCode::OK, "{}", inside.body);
    refused_needing(&outside, "a group that holds the device \"d2\"");
}

// Projects: IOF-193, IOF-194, IOF-239.

#[tokio::test]
async fn a_person_of_one_project_can_neither_read_nor_change_another() {
    let ui = Ui::new().await;
    ui.fleet().await;
    ui.lab().await;
    let (person, cookie) = ui.signed_in("Ann", "iof-ops").await;

    for path in [
        "flags",
        "groups",
        "devices",
        "devices/lab-1",
        "change-log",
        "roles",
        "teams",
        "people",
        "keys",
    ] {
        let read = ui
            .app_read(&format!("/api/v1/{path}?project=lab"), &cookie)
            .await;
        refused_needing(&read, "no role");
    }
    let disable = "/api/v1/flags/new-radio/disable?project=lab";
    let disabled = ui.app_change(&cookie, Method::PUT, disable, None).await;
    let made = ui
        .app_change(
            &cookie,
            Method::POST,
            "/api/v1/flags?project=lab",
            Some(json!({"name": "sneaky"})),
        )
        .await;
    refused_needing(&disabled, "no role");
    refused_needing(&made, "no role");
    assert!(!ui.disabled("lab").await && !ui.disabled("default").await);

    // With a role there, the same calls reach that project and no other.
    ui.give("lab", person, Role::Operator).await;
    let disabled = ui.app_change(&cookie, Method::PUT, disable, None).await;
    assert_eq!(disabled.status, StatusCode::NO_CONTENT, "{}", disabled.body);
    assert!(ui.disabled("lab").await && !ui.disabled("default").await);
}

#[tokio::test]
async fn a_person_has_other_groups_in_each_project() {
    let ui = Ui::new().await;
    ui.fleet().await;
    ui.lab().await;
    sqlx::raw_sql(
        "INSERT INTO groups (name, created_at, project) VALUES ('bench', 1, 'lab');
         INSERT INTO group_devices (group_name, device_id, project)
             VALUES ('bench', 'lab-1', 'lab');
         INSERT INTO devices (id, first_check_in, last_check_in, project)
             VALUES ('lab-2', 1, 1, 'lab');",
    )
    .execute(&ui.pool)
    .await
    .unwrap();
    let (person, cookie) = ui.signed_in("Ann", "iof-ops").await;
    // The group "lab" of the default project holds d1; lab's group "bench" holds lab-1.
    ui.limit("default", person, Some(&["lab"]), false).await;
    ui.limit("lab", person, Some(&["bench"]), false).await;

    let here = ui.app_read("/api/v1/devices", &cookie).await;
    let there = ui.app_read("/api/v1/devices?project=lab", &cookie).await;

    assert_eq!(names(&here.body["devices"], "id"), ["d1"]);
    assert_eq!(names(&there.body["devices"], "id"), ["lab-1"]);
}

#[tokio::test]
async fn owning_a_flag_in_one_project_owns_no_flag_of_that_name_in_another() {
    let ui = Ui::new().await;
    ui.fleet().await;
    ui.lab().await;
    let (person, cookie) = ui.signed_in("Ann", "iof-ops").await;
    ui.limit("default", person, None, true).await;
    ui.limit("lab", person, None, true).await;
    let path = format!("/v1/flags/new-radio/owners/person/{person}");
    ui.api(Method::PUT, &path, None).await;

    let there = "/api/v1/flags/new-radio/disable?project=lab";
    let refused = ui.app_change(&cookie, Method::PUT, there, None).await;
    refused_needing(&refused, "own");
    assert!(!ui.disabled("lab").await);

    let here = "/api/v1/flags/new-radio/disable";
    let done = ui.app_change(&cookie, Method::PUT, here, None).await;
    assert_eq!(done.status, StatusCode::NO_CONTENT, "{}", done.body);
    assert!(ui.disabled("default").await);
}

// Decision hooks and rollout schedules, when a person makes the change.

/// Registers a hook of the default project whose rule is to deny.
async fn register_hook(ui: &Ui, url: &str, timeout_ms: u64) {
    let mut connection = ui.pool.acquire().await.unwrap();
    iof_server::decision_hooks::create(
        &mut connection,
        "default",
        &iof_server::decision_hooks::Registration {
            url: url.to_owned(),
            timeout_ms,
            on_no_answer: iof_server::decision_hooks::Rule::Deny,
        },
        iof_server::decision_hooks::Settings {
            allow_http: true,
            ..Default::default()
        },
        START,
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn a_change_a_hook_denies_is_refused_with_its_reason_and_logged() {
    let ui = Ui::new().await;
    let (_, cookie) = ui.signed_in("Ada", "iof-admins").await;
    ui.api(Method::POST, "/v1/flags", Some(json!({"name": "new-led"})))
        .await;
    let server = wiremock::MockServer::start().await;
    let denial = json!({"allow": false, "reason": "release freeze"});
    wiremock::Mock::given(wiremock::matchers::method("POST"))
        .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(denial))
        .mount(&server)
        .await;
    register_hook(&ui, &server.uri(), 5000).await;

    let denied = ui
        .app_change(
            &cookie,
            Method::PUT,
            "/api/v1/flags/new-led/settings/all",
            Some(json!({"value": "on"})),
        )
        .await;

    refused_needing(&denied, "denied the change: release freeze");
    let entry = ui.log().await.pop().unwrap();
    assert_eq!(entry["action"], "deny_change", "{entry}");
    assert_eq!(entry["by"], "Ada", "{entry}");
    assert!(entry.to_string().contains("release freeze"), "{entry}");
    let settings = &ui.flag("new-led").await["settings"];
    assert_eq!(settings["all_devices"], Value::Null);
}

/// A person's change is checked against their session again once the hook has answered.
#[tokio::test]
async fn a_change_that_waited_for_a_hook_needs_the_session_to_still_be_live() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    for signed_out in [false, true] {
        let ui = Arc::new(Ui::new().await);
        let (_, cookie) = ui.signed_in("Ada", "iof-admins").await;
        ui.api(Method::POST, "/v1/flags", Some(json!({"name": "new-led"})))
            .await;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (reached, was_reached) = tokio::sync::oneshot::channel();
        let (release, released) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut read = [0u8; 4096];
            let _ = stream.read(&mut read).await.unwrap();
            reached.send(()).unwrap();
            released.await.unwrap();
            let answer = "HTTP/1.1 200 OK\r\ncontent-length: 14\r\nconnection: close\r\n\r\n\
                          {\"allow\":true}";
            stream.write_all(answer.as_bytes()).await.unwrap();
        });
        register_hook(&ui, &url, 600_000).await;
        let waiting = tokio::spawn({
            let (ui, cookie) = (ui.clone(), cookie.clone());
            async move {
                let setting = "/api/v1/flags/new-led/settings/all";
                let on = Some(json!({"value": "on"}));
                ui.app_change(&cookie, Method::PUT, setting, on).await
            }
        });
        was_reached.await.unwrap();

        if signed_out {
            let mut connection = ui.pool.acquire().await.unwrap();
            let token = cookie.strip_prefix("iof_session=").unwrap();
            people::close_session(&mut connection, token).await.unwrap();
        }
        release.send(()).unwrap();
        let answered = waiting.await.unwrap();

        let flags = ui.api(Method::GET, "/v1/flags", None).await;
        let setting = &flags["flags"][0]["settings"]["all_devices"];
        if signed_out {
            assert_eq!(
                answered.status,
                StatusCode::UNAUTHORIZED,
                "{}",
                answered.body
            );
            assert_eq!(
                answered.body["error"],
                "the session has ended; sign in again"
            );
            assert_eq!(setting, &Value::Null);
        } else {
            assert_eq!(answered.status, StatusCode::NO_CONTENT, "{}", answered.body);
            assert_eq!(setting, "on");
        }
    }
}

#[tokio::test]
async fn a_change_by_a_person_in_the_web_ui_pauses_a_schedule() {
    let ui = Ui::new().await;
    ui.fleet().await;
    ui.schedules().await;
    let (_, cookie) = ui.signed_in("Ada", "iof-admins").await;
    let plugins = || {
        let options = iof_server::plugins::Options::default();
        iof_server::plugins::Plugins::new(ui.pool.clone(), Arc::new(|| START), options)
    };
    plugins().run_due().await;
    let listed = |answer: &Value| answer["schedules"][0].clone();
    let before = ui
        .api(
            Method::POST,
            "/v1/plugins/rollout-schedules/actions/list",
            Some(json!({})),
        )
        .await;
    assert_eq!(listed(&before)["state"], "running", "{before}");

    let done = ui
        .app_change(
            &cookie,
            Method::PUT,
            "/api/v1/flags/new-radio/settings/all",
            Some(json!({"value": "off"})),
        )
        .await;
    assert_eq!(done.status, StatusCode::NO_CONTENT, "{}", done.body);
    plugins().run_due().await;

    let after = ui
        .api(
            Method::POST,
            "/v1/plugins/rollout-schedules/actions/list",
            Some(json!({})),
        )
        .await;
    assert_eq!(listed(&after)["state"], "paused", "{after}");
    assert!(
        listed(&after)["reason"]
            .as_str()
            .unwrap()
            .contains("Ada changed the flag"),
        "{after}"
    );
}

// Guides: IOF-396.

#[tokio::test]
async fn a_person_who_is_not_signed_in_reads_iofs_guides_and_nothing_else() {
    let ui = Ui::new().await;
    let list = ui.get("/api/v1/guides", &[]).await;
    assert_eq!(list.status, StatusCode::OK, "{}", list.body);
    let listed: Value = serde_json::from_str(&list.body).unwrap();
    assert_eq!(
        listed["guides"].as_array().unwrap().len(),
        iof_guides::all().len()
    );
    let read = ui.get("/api/v1/guides/zephyr?project=lab", &[]).await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.body);
    assert_eq!(read.headers[header::CACHE_CONTROL], "no-store");

    for path in ["/api/v1/plugin-guides/probe", "/api/v1/flags"] {
        assert_eq!(
            ui.get(path, &[]).await.status,
            StatusCode::UNAUTHORIZED,
            "{path}"
        );
    }
}
