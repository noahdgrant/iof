//! The web UI (IOF-59, IOF-163, IOF-164, IOF-166), driven as a browser drives it: pages,
//! forms and cookies, with sign-in through a test OIDC provider. Each test has its own
//! database, clock and provider. See design/ui/v1.md.

#[path = "support/provider.rs"]
mod provider;

use std::num::NonZeroU64;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use iof_protocol::report::{Declared, FlagState, Full, Report, RevertReason, State};
use provider::{CLIENT_ID, CLIENT_SECRET, TestProvider};
use serde_json::{Value, json};
use sqlx::SqlitePool;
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
    pool: SqlitePool,
    clock: Arc<AtomicI64>,
    provider: Option<TestProvider>,
    /// The key of the admin "alice", who arranges each test through the API.
    alice: String,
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
        let path = dir.path().join("iof.db");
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
        }
    }

    fn oidc(&self) -> Oidc {
        let issuer = self.provider.as_ref().unwrap().issuer.clone();
        Oidc {
            issuer,
            client_id: CLIENT_ID.to_owned(),
            client_secret_file: "unused".into(),
            redirect_url: "https://iof.example/ui/callback".to_owned(),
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
                mapping("killers", Role::Custom("killer".to_owned()), None),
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
                "https://iof.example/ui/callback",
                Duration::from_secs(5),
                Duration::ZERO,
            )
            .unwrap();
            Arc::new(SignIn::new(client, self.oidc()))
        });
        iof_server::ui::router(
            self.pool.clone(),
            false,
            Arc::new(move || clock.load(Ordering::SeqCst)),
            sign_in,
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

    /// The form token of the session whose cookie is `cookie`, read from a page as a
    /// browser would.
    async fn csrf(&self, cookie: &str) -> String {
        let page = self.get("/ui/flags", &[cookie]).await;
        let at = page.body.find("name=\"csrf\" value=\"").unwrap() + 19;
        page.body[at..at + 64].to_owned()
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
        };
        let mut connection = self.pool.acquire().await.unwrap();
        reports::apply(&mut connection, id, Some(&report), START)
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

// Sign-in: IOF-163, IOF-164.

#[tokio::test]
async fn a_page_without_a_session_sends_the_browser_to_sign_in() {
    let ui = Ui::new().await;

    for path in ["/ui/flags", "/ui/groups", "/ui/devices", "/ui/change-log"] {
        let page = ui.get(path, &[]).await;
        assert_eq!(page.status, StatusCode::SEE_OTHER, "{path}");
        assert_eq!(page.location.as_deref(), Some("/ui/sign-in"), "{path}");
    }
    let unknown = ui.get("/ui/flags", &["iof_session=not-a-session"]).await;
    assert_eq!(unknown.location.as_deref(), Some("/ui/sign-in"));
}

#[tokio::test]
async fn a_person_signs_in_through_the_provider_and_gets_a_session() {
    let ui = Ui::new().await;
    let provider = ui.provider.as_ref().unwrap();

    let start = ui.get("/ui/sign-in/start", &[]).await;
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
            &format!("/ui/callback?code=c-1&state={}", query["state"]),
            &[&state_cookie],
        )
        .await;

    assert_eq!(back.status, StatusCode::SEE_OTHER, "{}", back.body);
    assert_eq!(back.location.as_deref(), Some("/ui/flags"));
    let session = back
        .cookies
        .iter()
        .find(|cookie| cookie.starts_with("iof_session="))
        .unwrap();
    assert!(
        session.ends_with("; Path=/ui; Max-Age=3600; HttpOnly; Secure; SameSite=Lax"),
        "{session}"
    );
    let flags = ui
        .get("/ui/flags", &[set_cookie(&back, "iof_session")])
        .await;
    assert_eq!(flags.status, StatusCode::OK);
    assert!(flags.body.contains("Ann (operator)"), "{}", flags.body);
    let listed = ui.api(Method::GET, "/v1/people", None).await;
    assert_eq!(listed["people"][0]["subject"], "ann");
    assert_eq!(listed["people"][0]["role"], "operator");
    assert_eq!(listed["people"][0]["access_from"], "provider");
}

#[tokio::test]
async fn a_callback_not_begun_in_this_browser_or_used_twice_is_refused() {
    let ui = Ui::new().await;
    let provider = ui.provider.as_ref().unwrap();
    let start = ui.get("/ui/sign-in/start", &[]).await;
    let sent = reqwest::Url::parse(start.location.as_deref().unwrap()).unwrap();
    let query: std::collections::HashMap<String, String> =
        sent.query_pairs().into_owned().collect();
    let state = &query["state"];
    let cookie = format!("iof_sign_in={state}");
    let claims = provider.claims("ann", &query["nonce"], START / 1000 + 600);
    provider.answer_code("c-1", &provider.es256(&claims)).await;
    let callback = format!("/ui/callback?code=c-1&state={state}");

    let other_browser = ui.get(&callback, &["iof_sign_in=another"]).await;
    let first = ui.get(&callback, &[&cookie]).await;
    let again = ui.get(&callback, &[&cookie]).await;

    assert_eq!(other_browser.status, StatusCode::BAD_REQUEST);
    assert!(other_browser.body.contains("was not begun in this browser"));
    assert_eq!(first.status, StatusCode::SEE_OTHER);
    assert_eq!(again.status, StatusCode::BAD_REQUEST);
    assert!(
        again.body.contains("has expired or was used"),
        "{}",
        again.body
    );
}

#[tokio::test]
async fn a_sign_in_that_takes_longer_than_a_session_has_expired() {
    let ui = Ui::new().await;
    let start = ui.get("/ui/sign-in/start", &[]).await;
    let sent = reqwest::Url::parse(start.location.as_deref().unwrap()).unwrap();
    let query: std::collections::HashMap<String, String> =
        sent.query_pairs().into_owned().collect();
    ui.clock
        .fetch_add(1000 * SESSION_SECONDS as i64, Ordering::SeqCst);

    let back = ui
        .get(
            &format!("/ui/callback?code=c-1&state={}", query["state"]),
            &[&format!("iof_sign_in={}", query["state"])],
        )
        .await;

    assert_eq!(back.status, StatusCode::BAD_REQUEST);
    assert!(back.body.contains("has expired or was used"));
}

#[tokio::test]
async fn a_token_the_checks_refuse_gives_no_session() {
    let ui = Ui::new().await;
    let provider = ui.provider.as_ref().unwrap();
    let start = ui.get("/ui/sign-in/start", &[]).await;
    let sent = reqwest::Url::parse(start.location.as_deref().unwrap()).unwrap();
    let query: std::collections::HashMap<String, String> =
        sent.query_pairs().into_owned().collect();
    let claims = provider.claims("ann", "some-other-nonce", START / 1000 + 600);
    provider.answer_code("c-1", &provider.es256(&claims)).await;

    let back = ui
        .get(
            &format!("/ui/callback?code=c-1&state={}", query["state"]),
            &[&format!("iof_sign_in={}", query["state"])],
        )
        .await;

    assert_eq!(back.status, StatusCode::BAD_REQUEST);
    assert!(
        back.cookies
            .iter()
            .all(|cookie| !cookie.starts_with("iof_session="))
    );
    let listed = ui.api(Method::GET, "/v1/people", None).await;
    assert_eq!(listed["people"], json!([]));
}

#[tokio::test]
async fn the_providers_refusal_is_shown() {
    let ui = Ui::new().await;

    let back = ui
        .get(
            "/ui/callback?error=access_denied&state=s",
            &["iof_sign_in=s"],
        )
        .await;
    let bare = ui.get("/ui/callback", &[]).await;

    assert_eq!(back.status, StatusCode::BAD_REQUEST);
    assert!(
        back.body
            .contains("the identity provider refused the sign-in: access_denied")
    );
    assert_eq!(bare.status, StatusCode::BAD_REQUEST);
    assert!(bare.body.contains("without its code and state"));
}

#[tokio::test]
async fn without_an_oidc_table_sign_in_is_off() {
    let ui = Ui::without_sign_in().await;

    let page = ui.get("/ui/sign-in", &[]).await;
    let start = ui.get("/ui/sign-in/start", &[]).await;
    let callback = ui
        .get("/ui/callback?code=c&state=s", &["iof_sign_in=s"])
        .await;

    assert_eq!(page.status, StatusCode::OK);
    assert!(
        page.body
            .contains("Sign-in to the web UI is off on this server")
    );
    assert_eq!(start.location.as_deref(), Some("/ui/sign-in"));
    assert_eq!(callback.location.as_deref(), Some("/ui/sign-in"));
}

#[tokio::test]
async fn signing_out_ends_the_session() {
    let ui = Ui::new().await;
    let (_, cookie) = ui.signed_in("Ann", "iof-viewers").await;
    let csrf = ui.csrf(&cookie).await;

    let forged = ui
        .browse(
            Method::POST,
            "/ui/sign-out",
            &[&cookie],
            Some("csrf=forged"),
        )
        .await;
    let out = ui
        .browse(
            Method::POST,
            "/ui/sign-out",
            &[&cookie],
            Some(&format!("csrf={csrf}")),
        )
        .await;
    let after = ui.get("/ui/flags", &[&cookie]).await;

    assert_eq!(forged.status, StatusCode::FORBIDDEN);
    assert_eq!(out.location.as_deref(), Some("/ui/sign-in"));
    assert_eq!(set_cookie(&out, "iof_session"), "iof_session=");
    assert_eq!(after.location.as_deref(), Some("/ui/sign-in"));
}

#[tokio::test]
async fn a_session_ends_when_it_expires() {
    let ui = Ui::new().await;
    let (_, cookie) = ui.signed_in("Ann", "iof-viewers").await;
    assert_eq!(ui.get("/ui/flags", &[&cookie]).await.status, StatusCode::OK);

    ui.clock.fetch_add(1000 * 3600, Ordering::SeqCst);

    assert_eq!(
        ui.get("/ui/flags", &[&cookie]).await.location.as_deref(),
        Some("/ui/sign-in")
    );
}

#[tokio::test]
async fn a_person_with_no_role_is_told_what_they_need() {
    let ui = Ui::new().await;
    let (_, cookie) = ui.signed_in("Nobody", "unmapped").await;

    let page = ui.get("/ui/flags", &[&cookie]).await;

    assert_eq!(page.status, StatusCode::FORBIDDEN);
    assert!(
        page.body.contains(
            "this needs a role, and the person &quot;Nobody&quot; has no role: an admin gives it one"
        ),
        "{}",
        page.body
    );
}

// The pages: IOF-59.

#[tokio::test]
async fn every_page_carries_the_headers_that_keep_it_safe() {
    let ui = Ui::new().await;
    let (_, cookie) = ui.signed_in("Ann", "iof-viewers").await;

    for path in [
        "/ui/flags",
        "/ui/groups",
        "/ui/devices",
        "/ui/change-log",
        "/ui/sign-in",
    ] {
        let page = ui.get(path, &[&cookie]).await;
        assert_eq!(page.status, StatusCode::OK, "{path}");
        assert_eq!(
            page.headers[header::CONTENT_SECURITY_POLICY],
            "default-src 'none'; style-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'",
            "{path}"
        );
        assert_eq!(page.headers[header::CACHE_CONTROL], "no-store", "{path}");
        assert_eq!(
            page.headers[header::X_CONTENT_TYPE_OPTIONS],
            "nosniff",
            "{path}"
        );
        assert!(!page.body.contains("<script"), "{path}");
    }
}

#[tokio::test]
async fn the_stylesheet_is_served_from_the_binary() {
    let ui = Ui::without_sign_in().await;

    let style = ui.get("/ui/style.css", &[]).await;

    assert_eq!(style.status, StatusCode::OK);
    assert_eq!(
        style.headers[header::CONTENT_TYPE],
        "text/css; charset=utf-8"
    );
    assert!(style.body.contains("--accent"));
}

#[tokio::test]
async fn the_flags_page_shows_each_flags_kill_settings_and_limits() {
    let ui = Ui::new().await;
    ui.fleet().await;
    ui.api(
        Method::PUT,
        "/v1/flags/new-radio/settings/all",
        Some(json!({"value": "off"})),
    )
    .await;
    ui.api(
        Method::PUT,
        "/v1/flags/new-radio/settings/groups/lab",
        Some(json!({"value": "on"})),
    )
    .await;
    ui.api(
        Method::PUT,
        "/v1/flags/new-radio/settings/devices/d2",
        Some(json!({"value": "on"})),
    )
    .await;
    ui.api(
        Method::PUT,
        "/v1/flags/new-radio/limits",
        Some(json!({"firmware": [{"min": "1.0.0"}], "hardware": ["B"]})),
    )
    .await;
    ui.api(Method::PUT, "/v1/flags/dark-mode/kill", None).await;
    let (_, cookie) = ui.signed_in("Ann", "iof-viewers").await;

    let page = ui.get("/ui/flags", &[&cookie]).await;

    assert_eq!(page.status, StatusCode::OK);
    for shown in [
        "<strong>dark-mode</strong>",
        "<strong class=\"killed\">killed</strong> by alice at 2025-12-02 00:00:00 UTC",
        "<strong>new-radio</strong><br><small>The &lt;b&gt;new&lt;/b&gt; radio</small>",
        "<td>off</td><td>lab: on</td><td>d2: on</td><td>firmware 1.0.0 to any<br>hardware B</td>",
    ] {
        assert!(page.body.contains(shown), "{shown} not in {}", page.body);
    }
    // A viewer gets no forms to change anything.
    assert!(!page.body.contains("/change\""), "{}", page.body);
}

#[tokio::test]
async fn a_limited_person_sees_only_what_their_groups_reach() {
    let ui = Ui::new().await;
    ui.fleet().await;
    ui.api(Method::POST, "/v1/groups", Some(json!({"name": "beta"})))
        .await;
    ui.api(
        Method::PUT,
        "/v1/flags/new-radio/settings/devices/d2",
        Some(json!({"value": "on"})),
    )
    .await;
    let (_, cookie) = ui.signed_in("Lee", "lab-team").await;

    let flags = ui.get("/ui/flags", &[&cookie]).await;
    let groups = ui.get("/ui/groups", &[&cookie]).await;
    let devices = ui.get("/ui/devices", &[&cookie]).await;
    let log = ui.get("/ui/change-log", &[&cookie]).await;

    assert!(!flags.body.contains("d2: on"), "{}", flags.body);
    assert!(groups.body.contains("<td>lab</td>") && !groups.body.contains("beta"));
    assert!(devices.body.contains("<td>d1</td>") && !devices.body.contains("<td>d2</td>"));
    assert_eq!(log.status, StatusCode::FORBIDDEN);
    assert!(log.body.contains("this needs a role not limited to groups"));
}

#[tokio::test]
async fn the_groups_page_lists_each_groups_devices() {
    let ui = Ui::new().await;
    ui.fleet().await;
    let (_, cookie) = ui.signed_in("Ann", "iof-viewers").await;

    let page = ui.get("/ui/groups", &[&cookie]).await;

    assert!(
        page.body
            .contains("<tr><td>lab</td><td>1</td><td>d1</td></tr>"),
        "{}",
        page.body
    );
}

#[tokio::test]
async fn the_devices_page_shows_held_sets_refusals_and_reverts() {
    let ui = Ui::new().await;
    ui.fleet().await;
    let reverted = State {
        name: "new-radio".to_owned(),
        state: FlagState::Reverted,
        waiting_for_restart: false,
        revert_reason: Some(RevertReason::LostContact),
        revert_number: Some(1),
    };
    let on_trial = State {
        name: "dark-mode".to_owned(),
        state: FlagState::OnTrial,
        waiting_for_restart: false,
        revert_reason: None,
        revert_number: None,
    };
    ui.device("d1", vec![reverted, on_trial], Some(4)).await;
    // A set IoF stored for d2, which d2 refused as too large to store.
    sqlx::query(
        "INSERT INTO device_sets (device_id, number, content_hash, bytes, key_id, refusal_reason)
         VALUES ('d2', 7, x'00', x'00', 1, 'too_large')",
    )
    .execute(&ui.pool)
    .await
    .unwrap();
    let (_, cookie) = ui.signed_in("Ann", "iof-viewers").await;

    let page = ui.get("/ui/devices", &[&cookie]).await;

    for shown in [
        "<tr><td>d1</td><td>1.2.0</td><td>B</td><td>2025-12-02 00:00:00 UTC</td><td>set 4</td><td>—</td>\
         <td>dark-mode (on trial)</td><td>new-radio (lost_contact)</td><td>dark-mode</td></tr>",
        "<td>none</td><td><strong class=\"refused\">set 7 refused</strong>: too_large</td>",
    ] {
        assert!(page.body.contains(shown), "{shown} not in {}", page.body);
    }
}

#[tokio::test]
async fn the_change_log_page_shows_the_newest_change_first() {
    let ui = Ui::new().await;
    ui.fleet().await;
    let (_, cookie) = ui.signed_in("Ann", "iof-viewers").await;

    let page = ui.get("/ui/change-log", &[&cookie]).await;

    let newest = page.body.find("set_group_devices").unwrap();
    let oldest = page.body.find("create_flag").unwrap();
    assert!(newest < oldest, "{}", page.body);
    assert!(page.body.contains("<td>alice <small>(key)</small></td>"));
    assert!(
        page.body
            .contains("{&quot;devices&quot;:[&quot;d1&quot;],&quot;group&quot;:&quot;lab&quot;}")
    );
}

// Changing a flag: confirmed first, with the devices it reaches.

#[tokio::test]
async fn a_change_is_shown_with_its_reach_and_made_only_once_confirmed() {
    let ui = Ui::new().await;
    ui.fleet().await;
    let (ann, cookie) = ui.signed_in("Ann", "iof-ops").await;
    let csrf = ui.csrf(&cookie).await;
    let form = format!("csrf={csrf}&change=on&scope=all&target=");

    let review = ui
        .browse(
            Method::POST,
            "/ui/flags/new-radio/change",
            &[&cookie],
            Some(&form),
        )
        .await;

    assert_eq!(review.status, StatusCode::OK);
    assert!(
        review.body.contains("Set new-radio on for all devices."),
        "{}",
        review.body
    );
    assert!(
        review
            .body
            .contains("It reaches 2 devices: every device that has checked in.")
    );
    assert!(review.body.contains("name=\"confirmed\" value=\"yes\""));
    assert_eq!(
        ui.flag("new-radio").await["settings"]["all_devices"],
        Value::Null
    );

    let done = ui
        .browse(
            Method::POST,
            "/ui/flags/new-radio/change",
            &[&cookie],
            Some(&format!("{form}&confirmed=yes")),
        )
        .await;

    assert_eq!(done.location.as_deref(), Some("/ui/flags"));
    assert_eq!(ui.flag("new-radio").await["settings"]["all_devices"], "on");
    let log = ui.api(Method::GET, "/v1/change-log", None).await;
    let last = log["entries"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(
        (
            &last["by"],
            &last["by_kind"],
            &last["by_id"],
            &last["action"]
        ),
        (
            &json!("Ann"),
            &json!("person"),
            &json!(ann),
            &json!("set_setting")
        )
    );
}

#[tokio::test]
async fn each_kind_of_change_says_what_it_does_and_whom_it_reaches() {
    let ui = Ui::new().await;
    ui.fleet().await;
    ui.api(Method::PUT, "/v1/flags/dark-mode/kill", None).await;
    let (_, cookie) = ui.signed_in("Ann", "iof-ops").await;
    let csrf = ui.csrf(&cookie).await;
    let cases = [
        (
            "new-radio",
            "change=off&scope=group&target=lab",
            "Set new-radio off for the group lab.",
            "It reaches 1 device: those in the group.",
        ),
        (
            "new-radio",
            "change=unset&scope=device&target=d2",
            "Remove the setting of new-radio for the device d2.",
            "It reaches 1 device.",
        ),
        (
            "new-radio",
            "change=kill",
            "Kill new-radio: off on every device, whatever its settings say.",
            "It reaches 2 devices: every device that has checked in.",
        ),
        (
            "dark-mode",
            "change=lift",
            "Lift the kill on dark-mode.",
            "It reaches 2 devices: every device that has checked in.",
        ),
    ];

    for (flag, change, words, reach) in cases {
        let review = ui
            .browse(
                Method::POST,
                &format!("/ui/flags/{flag}/change"),
                &[&cookie],
                Some(&format!("csrf={csrf}&{change}")),
            )
            .await;
        assert!(review.body.contains(words), "{change}: {}", review.body);
        assert!(review.body.contains(reach), "{change}: {}", review.body);
    }
}

#[tokio::test]
async fn a_change_without_its_group_or_device_is_refused() {
    let ui = Ui::new().await;
    ui.fleet().await;
    let (_, cookie) = ui.signed_in("Ann", "iof-ops").await;
    let csrf = ui.csrf(&cookie).await;

    let review = ui
        .browse(
            Method::POST,
            "/ui/flags/new-radio/change",
            &[&cookie],
            Some(&format!("csrf={csrf}&change=on&scope=group&target=+")),
        )
        .await;
    let unknown = ui
        .browse(
            Method::POST,
            "/ui/flags/new-radio/change",
            &[&cookie],
            Some(&format!("csrf={csrf}&change=maybe")),
        )
        .await;

    assert_eq!(review.status, StatusCode::BAD_REQUEST);
    assert!(review.body.contains("name the group the setting is for"));
    assert_eq!(unknown.status, StatusCode::BAD_REQUEST);
    assert!(unknown.body.contains("choose on, off, unset, kill or lift"));
}

#[tokio::test]
async fn a_change_from_another_sites_form_is_refused() {
    let ui = Ui::new().await;
    ui.fleet().await;
    let (_, cookie) = ui.signed_in("Ann", "iof-ops").await;

    let forged = ui
        .browse(
            Method::POST,
            "/ui/flags/new-radio/change",
            &[&cookie],
            Some("csrf=0000&change=kill&confirmed=yes"),
        )
        .await;

    assert_eq!(forged.status, StatusCode::FORBIDDEN);
    assert_eq!(ui.flag("new-radio").await["killed"], Value::Null);
}

#[tokio::test]
async fn the_api_refuses_a_change_the_persons_role_does_not_allow() {
    let ui = Ui::new().await;
    ui.fleet().await;
    let (_, cookie) = ui.signed_in("Vic", "iof-viewers").await;
    let csrf = ui.csrf(&cookie).await;

    let refused = ui
        .browse(
            Method::POST,
            "/ui/flags/new-radio/change",
            &[&cookie],
            Some(&format!("csrf={csrf}&change=kill&confirmed=yes")),
        )
        .await;

    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    assert!(
        refused.body.contains(
            "this needs the permission flags.kill, and the person &quot;Vic&quot; has the role \
             &quot;viewer&quot;"
        ),
        "{}",
        refused.body
    );
    assert_eq!(ui.flag("new-radio").await["killed"], Value::Null);
}

#[tokio::test]
async fn a_name_with_markup_or_a_slash_is_escaped_and_reaches_its_own_flag() {
    let ui = Ui::new().await;
    ui.api(Method::POST, "/v1/flags", Some(json!({"name": "a/<b>"})))
        .await;
    let (_, cookie) = ui.signed_in("Ann", "iof-ops").await;
    let csrf = ui.csrf(&cookie).await;

    let page = ui.get("/ui/flags", &[&cookie]).await;
    let done = ui
        .browse(
            Method::POST,
            "/ui/flags/a%2F%3Cb%3E/change",
            &[&cookie],
            Some(&format!("csrf={csrf}&change=kill&confirmed=yes")),
        )
        .await;

    assert!(
        page.body.contains("<strong>a/&lt;b&gt;</strong>"),
        "{}",
        page.body
    );
    assert!(
        page.body
            .contains("action=\"/ui/flags/a%2F%3Cb%3E/change\"")
    );
    assert_eq!(done.location.as_deref(), Some("/ui/flags"), "{}", done.body);
    assert_eq!(ui.flag("a/<b>").await["killed"]["by"], "Ann");
}

// Roles, teams, owners and access: IOF-171 to IOF-179. See design/roles/v1.1.md.

impl Ui {
    /// Posts `fields` to `/ui/change` as the person with `cookie`.
    async fn post_change(&self, cookie: &str, fields: &str) -> Page {
        let csrf = self.csrf(cookie).await;
        self.browse(
            Method::POST,
            "/ui/change",
            &[cookie],
            Some(&format!("csrf={csrf}&{fields}")),
        )
        .await
    }

    /// Reviews the change, which says `words`, then confirms it and returns where the
    /// browser is sent.
    async fn confirm(&self, cookie: &str, fields: &str, words: &str) -> String {
        let review = self.post_change(cookie, fields).await;
        assert_eq!(review.status, StatusCode::OK, "{}", review.body);
        assert!(
            review.body.contains(words),
            "{words} not in {}",
            review.body
        );
        let done = self
            .post_change(cookie, &format!("{fields}&confirmed=yes"))
            .await;
        done.location.unwrap_or_else(|| panic!("{}", done.body))
    }
}

fn contains(page: &Page, shown: &str) {
    assert!(page.body.contains(shown), "{shown} not in {}", page.body);
}

#[tokio::test]
async fn a_person_limited_to_their_own_flags_is_offered_changes_only_on_those() {
    let ui = Ui::new().await;
    ui.fleet().await;
    let (dev, cookie) = ui.signed_in("Dee", "devs").await;
    ui.api(
        Method::PUT,
        &format!("/v1/flags/new-radio/owners/person/{dev}"),
        None,
    )
    .await;

    let page = ui.get("/ui/flags", &[&cookie]).await;

    contains(&page, "(operator, own flags only)</span><form");
    contains(&page, "person Dee <small>(1)</small>");
    contains(&page, "action=\"/ui/flags/new-radio/change\"");
    assert!(
        !page.body.contains("action=\"/ui/flags/dark-mode/change\""),
        "{}",
        page.body
    );
}

#[tokio::test]
async fn owners_are_added_and_removed_from_the_flags_page_once_confirmed() {
    let ui = Ui::new().await;
    ui.fleet().await;
    ui.api(Method::POST, "/v1/teams", Some(json!({"name": "radio"})))
        .await;
    let (_, cookie) = ui.signed_in("Ann", "iof-ops").await;

    let added = ui
        .confirm(
            &cookie,
            "action=owner-add&flag=new-radio&kind=team&id=1",
            "Make the team 1 an owner of the flag new-radio.",
        )
        .await;
    let page = ui.get("/ui/flags", &[&cookie]).await;
    contains(&page, "team radio <small>(1)</small>");
    let removed = ui
        .confirm(
            &cookie,
            "action=owner-remove&flag=new-radio&kind=team&id=1",
            "Take the team 1 off the owners of the flag new-radio.",
        )
        .await;

    assert_eq!(
        (added.as_str(), removed.as_str()),
        ("/ui/flags", "/ui/flags")
    );
    assert_eq!(
        ui.flag("new-radio").await["owners"],
        json!([{"kind": "key", "id": 1, "name": "alice"}])
    );
}

#[tokio::test]
async fn the_roles_page_makes_edits_and_deletes_custom_roles() {
    let ui = Ui::new().await;
    let (_, cookie) = ui.signed_in("Ada", "iof-admins").await;

    let back = ui
        .confirm(
            &cookie,
            "action=role-new&name=rollout&permission=flags.set&permission=flags.kill",
            "Make the role rollout with flags.set, flags.kill.",
        )
        .await;
    assert_eq!(back, "/ui/roles");
    let page = ui.get("/ui/roles", &[&cookie]).await;
    contains(&page, "<td>rollout</td><td>flags.set, flags.kill</td>");
    contains(&page, "value=\"flags.kill\" checked");
    ui.confirm(
        &cookie,
        "action=role-set&name=rollout",
        "Give the role rollout exactly no permissions",
    )
    .await;
    let edited = ui.api(Method::GET, "/v1/roles", None).await;
    assert_eq!(edited["roles"][3]["permissions"], json!([]));
    ui.confirm(
        &cookie,
        "action=role-remove&name=rollout",
        "Delete the role rollout.",
    )
    .await;

    let left = ui.api(Method::GET, "/v1/roles", None).await;
    assert_eq!(left["roles"].as_array().unwrap().len(), 3);
    // A role an `[[oidc.map]]` entry names can't be deleted from the UI either.
    ui.api(
        Method::POST,
        "/v1/roles",
        Some(json!({"name": "killer", "permissions": []})),
    )
    .await;
    let refused = ui
        .post_change(&cookie, "action=role-remove&name=killer&confirmed=yes")
        .await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    contains(&refused, "and 1 OIDC mapping entry");
    let (_, viewer) = ui.signed_in("Vic", "iof-viewers").await;
    let read = ui.get("/ui/roles", &[&viewer]).await;
    assert!(!read.body.contains("/ui/change\""), "{}", read.body);
}

#[tokio::test]
async fn the_teams_page_makes_links_fills_and_deletes_teams() {
    let ui = Ui::new().await;
    let (_, cookie) = ui.signed_in("Ada", "iof-admins").await;

    ui.confirm(
        &cookie,
        "action=team-new&name=radio&provider_group=",
        "Make the team radio.",
    )
    .await;
    ui.confirm(
        &cookie,
        "action=team-edit&id=1&name=modem&provider_group=modem-devs",
        "Name the team 1 modem, linked to the provider group modem-devs.",
    )
    .await;
    ui.confirm(
        &cookie,
        "action=team-members&id=1&members=key%3A1+person%3A1",
        "Set the members added by hand to the team 1: key:1 person:1.",
    )
    .await;
    let page = ui.get("/ui/teams", &[&cookie]).await;
    for shown in [
        "<td>1</td><td>modem</td><td>modem-devs</td>",
        "key alice <small>(1)</small><br>person Ada <small>(1)</small>",
        "value=\"key:1 person:1\"",
    ] {
        contains(&page, shown);
    }
    ui.confirm(
        &cookie,
        "action=team-edit&id=1&name=modem&provider_group=",
        "linked to no provider group",
    )
    .await;
    ui.confirm(
        &cookie,
        "action=team-members&id=1&members=",
        "to the team 1: nobody.",
    )
    .await;
    ui.confirm(&cookie, "action=team-remove&id=1", "Delete the team 1.")
        .await;

    assert_eq!(
        ui.api(Method::GET, "/v1/teams", None).await,
        json!({"teams": []})
    );
}

#[tokio::test]
async fn the_access_page_sets_a_keys_and_a_persons_role_and_limits() {
    let ui = Ui::new().await;
    ui.fleet().await;
    ui.api(
        Method::POST,
        "/v1/keys",
        Some(json!({"name": "bob", "kind": "operator", "role": "viewer", "groups": ["lab"]})),
    )
    .await;
    let (_, cookie) = ui.signed_in("Ada", "iof-admins").await;

    let page = ui.get("/ui/access", &[&cookie]).await;
    for shown in [
        "viewer, for the groups lab and every flag",
        "<option value=\"viewer\" selected>viewer</option>",
        "\nlab</textarea>",
        "admin, for every device and every flag",
    ] {
        contains(&page, shown);
    }
    let back = ui
        .confirm(
            &cookie,
            "action=access&kind=key&id=2&role=operator&groups=lab%0D%0A&own_flags=yes",
            "Give the key 2 the role operator, for the groups lab and only the flags it owns.",
        )
        .await;
    assert_eq!(back, "/ui/access");
    ui.confirm(
        &cookie,
        "action=access&kind=person&id=1&role=admin&groups=",
        "Give the person 1 the role admin, for every device and every flag.",
    )
    .await;

    let keys = ui.api(Method::GET, "/v1/keys", None).await;
    assert_eq!(
        (
            &keys["keys"][1]["role"],
            &keys["keys"][1]["groups"],
            &keys["keys"][1]["own_flags"]
        ),
        (&json!("operator"), &json!(["lab"]), &json!(true))
    );
    let people = ui.api(Method::GET, "/v1/people", None).await;
    assert_eq!(people["people"][0]["access_from"], "iof");
    let page = ui.get("/ui/access", &[&cookie]).await;
    contains(&page, "operator, for the groups lab and its own flags");
    contains(&page, "value=\"yes\" checked");
    let (_, viewer) = ui.signed_in("Vic", "iof-viewers").await;
    let refused = ui.get("/ui/access", &[&viewer]).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    contains(&refused, "this needs the permission people.manage");
}

#[tokio::test]
async fn a_kill_by_a_role_that_cannot_count_devices_is_still_confirmed() {
    let ui = Ui::new().await;
    ui.fleet().await;
    ui.api(
        Method::POST,
        "/v1/roles",
        Some(json!({"name": "killer", "permissions": ["flags.kill", "flags.set"]})),
    )
    .await;
    let (_, cookie) = ui.signed_in("Kim", "killers").await;
    let csrf = ui.csrf(&cookie).await;
    let mut reaches = Vec::new();
    for form in ["change=kill", "change=on&scope=group&target=lab"] {
        let review = ui
            .browse(
                Method::POST,
                "/ui/flags/new-radio/change",
                &[&cookie],
                Some(&format!("csrf={csrf}&{form}")),
            )
            .await;
        reaches.push(review);
    }

    contains(&reaches[0], "It reaches every device that has checked in.");
    contains(&reaches[1], "It reaches the devices in the group.");
}

#[tokio::test]
async fn a_malformed_or_forged_change_is_refused() {
    let ui = Ui::new().await;
    ui.fleet().await;
    let (_, cookie) = ui.signed_in("Ada", "iof-admins").await;

    for (fields, why) in [
        ("action=paint", "this form asks for no change IoF knows"),
        ("action=team-remove&id=x", "&quot;x&quot; is not an ID"),
        (
            "action=team-members&id=1&members=alice",
            "&quot;alice&quot; is not key:ID or person:ID",
        ),
        ("action=access&kind=robot&id=1", "choose a key or a person"),
    ] {
        let page = ui.post_change(&cookie, fields).await;
        assert_eq!(page.status, StatusCode::BAD_REQUEST, "{fields}");
        contains(&page, why);
    }

    let forged = ui
        .browse(
            Method::POST,
            "/ui/change",
            &[&cookie],
            Some("csrf=0&action=team-new&name=x&confirmed=yes"),
        )
        .await;
    assert_eq!(forged.status, StatusCode::FORBIDDEN);
    assert_eq!(
        ui.api(Method::GET, "/v1/teams", None).await,
        json!({"teams": []})
    );
}
