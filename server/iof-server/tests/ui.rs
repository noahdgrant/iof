//! The web UI (IOF-59, IOF-163, IOF-164, IOF-166), driven as a browser drives it: pages,
//! forms and cookies, with sign-in through a test OIDC provider. Each test has its own
//! database, clock and provider. See design/ui.md.

#[allow(dead_code)]
#[path = "support/forge.rs"]
mod forge;
#[path = "support/provider.rs"]
mod provider;
use iof_server_test_support::component as support;
use iof_server_test_support::source;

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
use iof_protocol::report::{Declared, FlagState, Full, Report, RevertReason, State};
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
    /// The pages are those of a server whose configuration has no `[webhooks]` table.
    webhooks_off: bool,
    /// The certificate root of a local source the pages' server downloads from.
    root: Option<Vec<u8>>,
    /// The forge releases are listed from, in place of GitHub.
    forge: Option<Arc<forge::FakeForge>>,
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
            root: None,
            forge: None,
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
            let sign_in = match &self.root {
                Some(root) => {
                    let mut options = iof_server::plugins::Options::default();
                    options.sources.roots = vec![root.clone()];
                    if let Some(forge) = &self.forge {
                        options.sources.forge = forge.clone();
                    }
                    let clock = self.clock.clone();
                    sign_in.plugins(iof_server::plugins::Plugins::new(
                        self.pool.clone(),
                        Arc::new(move || clock.load(Ordering::SeqCst)),
                        options,
                    ))
                }
                None => sign_in,
            };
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

    assert_eq!(back.status, StatusCode::BAD_REQUEST);
    assert!(back.body.contains("has expired or was used"));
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
        .get("/callback?error=access_denied&state=s", &["iof_sign_in=s"])
        .await;
    let bare = ui.get("/callback", &[]).await;

    assert_eq!(back.status, StatusCode::BAD_REQUEST);
    assert!(
        back.body
            .contains("the identity provider refused the sign-in: access_denied")
    );
    assert_eq!(bare.status, StatusCode::BAD_REQUEST);
    assert!(bare.body.contains("without its code and state"));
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
        "/ui/flags",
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

    // Begun on the server's own page, after a sign-in of the application that never ended.
    let back = signed_in_from(&ui, "", &["iof_return=%2Fflags"]).await;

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
async fn signing_out_from_the_application_returns_to_its_sign_in_page_and_no_other_site() {
    for (next, sent_to) in [
        ("%2Fsign-in", "/sign-in"),
        ("https%3A%2F%2Fevil.example", "/ui/sign-in"),
    ] {
        let ui = Ui::new().await;
        let (_, cookie) = ui.signed_in("Ann", "iof-viewers").await;
        let csrf = ui.csrf(&cookie).await;

        let left = ui
            .browse(
                Method::POST,
                "/sign-out",
                &[&cookie],
                Some(&format!("csrf={csrf}&next={next}")),
            )
            .await;

        assert_eq!(left.status, StatusCode::SEE_OTHER, "{}", left.body);
        assert_eq!(left.location.as_deref(), Some(sent_to), "{next}");
        let after = ui.get("/ui/flags", &[&cookie]).await;
        assert_eq!(after.location.as_deref(), Some("/ui/sign-in"));
    }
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
async fn without_an_oidc_table_sign_in_is_off() {
    let ui = Ui::without_sign_in().await;

    let page = ui.get("/ui/sign-in", &[]).await;
    let start = ui.get("/sign-in/start", &[]).await;
    let callback = ui.get("/callback?code=c&state=s", &["iof_sign_in=s"]).await;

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
        .browse(Method::POST, "/sign-out", &[&cookie], Some("csrf=forged"))
        .await;
    let out = ui
        .browse(
            Method::POST,
            "/sign-out",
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
            "default-src 'none'; style-src 'self'; img-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'",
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
    assert!(style.body.contains("--primary"));
}

#[tokio::test]
async fn the_logo_is_served_from_the_binary_in_both_themes() {
    let ui = Ui::without_sign_in().await;

    for (path, io_colour) in [
        ("/ui/logo-light.svg", "#1c1d20"),
        ("/ui/logo-dark.svg", "#d6d9de"),
    ] {
        let logo = ui.get(path, &[]).await;

        assert_eq!(logo.status, StatusCode::OK, "{path}");
        assert_eq!(
            logo.headers[header::CONTENT_TYPE],
            "image/svg+xml",
            "{path}"
        );
        assert!(logo.body.contains(io_colour), "{path}");
    }
}

#[tokio::test]
async fn the_theme_switch_sets_a_cookie_and_returns_to_the_page() {
    let ui = Ui::without_sign_in().await;

    let dark = ui
        .browse(
            Method::POST,
            "/ui/theme",
            &[],
            Some("theme=dark&back=%2Fui%2Fdevices%3Fproject%3Dnorth"),
        )
        .await;

    assert_eq!(dark.status, StatusCode::SEE_OTHER);
    assert_eq!(dark.location.as_deref(), Some("/ui/devices?project=north"));
    assert_eq!(
        dark.cookies,
        ["iof_theme=dark; Path=/; Max-Age=31536000; HttpOnly; Secure; SameSite=Lax"]
    );
}

#[tokio::test]
async fn the_theme_switch_returns_only_to_a_page_of_the_ui_and_takes_only_a_known_theme() {
    let ui = Ui::without_sign_in().await;
    for back in [
        "https%3A%2F%2Fevil.example%2F",
        "%2F%2Fevil.example",
        "%2Fapi%2Fflags",
        "%2Fui%0D%0ASet-Cookie%3A%20x%3D1",
        "",
    ] {
        let page = ui
            .browse(
                Method::POST,
                "/ui/theme",
                &[],
                Some(&format!("theme=neon&back={back}")),
            )
            .await;

        assert_eq!(page.location.as_deref(), Some("/ui/flags"), "{back}");
        assert!(page.cookies[0].starts_with("iof_theme=auto;"), "{back}");
    }
}

#[tokio::test]
async fn a_page_that_answers_a_post_offers_no_theme_switch_to_return_to() {
    let ui = Ui::new().await;
    let (_, cookie) = ui.signed_in("Ada", "iof-admins").await;

    // The page that shows a new secret once, and the page that asks to confirm a change.
    let secret = ui
        .post_change(
            &cookie,
            "action=webhook-new&url=https%3A%2F%2Fhooks.example%2Fa&event=flag.killed&confirmed=yes",
        )
        .await;
    let confirming = ui
        .post_change(
            &cookie,
            "action=webhook-new&url=https%3A%2F%2Fhooks.example%2Fb&event=flag.killed",
        )
        .await;

    for page in [&secret, &confirming] {
        assert_eq!(page.status, StatusCode::OK, "{}", page.body);
        assert!(!page.body.contains("action=\"/ui/theme\""), "{}", page.body);
        contains(page, "action=\"/sign-out\"");
    }
    contains(&secret, "<code>whsec_");
}

#[tokio::test]
async fn the_plugin_install_confirmation_offers_no_theme_switch() {
    let ui = Ui::new().await;
    let (ada, cookie) = ui.signed_in("Ada", "iof-admins").await;
    ui.install_admin(ada).await;
    let csrf = ui.csrf(&cookie).await;
    let fields = [
        ("csrf", csrf.as_str()),
        ("name", "watch"),
        ("memory_bytes", "33554432"),
        ("call_timeout_ms", "60000"),
    ];

    let confirming = ui
        .upload(&cookie, &fields, &support::component("example"))
        .await;

    assert_eq!(confirming.status, StatusCode::OK, "{}", confirming.body);
    contains(&confirming, "name=\"confirmed\" value=\"yes\"");
    assert!(
        !confirming.body.contains("action=\"/ui/theme\""),
        "{}",
        confirming.body
    );
    let list = ui.get("/ui/plugins", &[&cookie]).await;
    contains(&list, "action=\"/ui/theme\"");
}

#[tokio::test]
async fn a_page_carries_the_theme_the_person_chose_and_marks_where_they_are() {
    let ui = Ui::new().await;
    let (_, cookie) = ui.signed_in("Ann", "iof-viewers").await;
    let dark = "iof_theme=dark";

    let chosen = ui.get("/ui/devices", &[&cookie, dark]).await;
    let light = ui.get("/ui/devices", &[&cookie, "iof_theme=light"]).await;
    let unchosen = ui.get("/ui/devices", &[&cookie]).await;

    assert!(chosen.body.contains("<html lang=\"en\" class=\"dark\">"));
    assert!(light.body.contains("<html lang=\"en\" class=\"light\">"));
    assert!(unchosen.body.contains("<html lang=\"en\">"));
    assert!(
        chosen
            .body
            .contains("<button name=\"theme\" value=\"dark\" aria-pressed=\"true\">Dark</button>")
    );
    assert!(
        chosen
            .body
            .contains("<a href=\"/ui/devices\" aria-current=\"page\">Devices</a>")
    );
    assert!(chosen.body.contains("<a href=\"/ui/flags\">Flags</a>"));
    assert!(
        chosen
            .body
            .contains("<input type=\"hidden\" name=\"back\" value=\"/ui/devices\">")
    );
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
        "<span class=\"badge crit\">killed</span> by alice at 2025-12-02 00:00:00 UTC",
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
    assert!(devices.body.contains(">d1</a>") && !devices.body.contains(">d2</a>"));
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
        confirmed_by_condition: false,
    };
    let on_trial = State {
        name: "dark-mode".to_owned(),
        state: FlagState::OnTrial,
        waiting_for_restart: false,
        revert_reason: None,
        revert_number: None,
        confirmed_by_condition: false,
    };
    ui.device("d1", vec![reverted, on_trial], Some(4)).await;
    // A set IoF stored for d2, which d2 refused as too large to store.
    sqlx::query(
        "INSERT INTO device_sets (device_id, number, content_hash, bytes, key_id, refusal_reason)
         VALUES ('d2', 7, $1, $1, 1, 'too_large')",
    )
    .bind(vec![0u8])
    .execute(&ui.pool)
    .await
    .unwrap();
    let (_, cookie) = ui.signed_in("Ann", "iof-viewers").await;

    let page = ui.get("/ui/devices", &[&cookie]).await;

    for shown in [
        "<tr><td><a href=\"/ui/devices/d1\">d1</a></td><td><span class=\"badge crit\">reverted</span></td><td>1.2.0</td><td>B</td><td>2025-12-02 00:00:00 UTC</td><td>set 4</td><td>—</td>\
         <td>dark-mode (on trial)</td><td>new-radio (lost_contact)</td><td>dark-mode</td></tr>",
        "<td>none</td><td><span class=\"badge crit\">refused</span> set 7: too_large</td>",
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
async fn a_change_the_api_would_refuse_is_refused_before_it_is_confirmed() {
    let ui = Ui::new().await;
    ui.fleet().await;
    let (_, cookie) = ui.signed_in("Ann", "iof-ops").await;
    let csrf = ui.csrf(&cookie).await;

    let review = ui
        .browse(
            Method::POST,
            "/ui/flags/new-radio/change",
            &[&cookie],
            Some(&format!("csrf={csrf}&change=lift")),
        )
        .await;

    assert_eq!(review.status, StatusCode::CONFLICT);
    assert!(
        review
            .body
            .contains("the flag &quot;new-radio&quot; is not killed"),
        "{}",
        review.body
    );
    assert!(!review.body.contains("name=\"confirmed\""));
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

// Roles, teams, owners and access: IOF-171 to IOF-179. See design/roles.md.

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
        Some(json!({"name": "killer", "permissions": ["flags.kill", "flags.set", "flags.retry"]})),
    )
    .await;
    let (_, cookie) = ui.signed_in("Kim", "killers").await;
    let csrf = ui.csrf(&cookie).await;
    let mut reaches = Vec::new();
    for form in [
        "change=kill",
        "change=on&scope=group&target=lab",
        "change=retry&target=",
        "change=retry&target=d2",
        "change=on&scope=device&target=d2",
    ] {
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
    contains(&reaches[2], "It reaches the devices that reverted it.");
    contains(
        &reaches[3],
        "It reaches that device, if it reverted the flag.",
    );
    contains(&reaches[4], "It reaches 1 device.");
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

// Every API action that changes something has a UI action: IOF-59. A form is read off the
// real page and submitted as a browser submits it, so the table below can't name a form
// that isn't there.

/// A form on a page: where it posts, and each control's name, value and whether it is
/// hidden. An unchecked box has no value.
#[derive(Debug)]
struct Form {
    action: String,
    controls: Vec<(String, Option<String>, bool)>,
}

/// `text` with the entities the UI writes turned back.
fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let start = tag.find(&format!(" {name}=\""))? + name.len() + 3;
    let length = tag[start..].find('"')?;
    Some(unescape(&tag[start..start + length]))
}

fn forms(body: &str) -> Vec<Form> {
    body.split("<form ")
        .skip(1)
        .map(|rest| {
            let inner = &rest[..rest.find("</form>").unwrap()];
            let (opening, inner) = inner.split_once('>').unwrap();
            let action = attribute(&format!(" {opening}"), "action").unwrap();
            let mut controls = Vec::new();
            for piece in inner.split('<').skip(1) {
                let (tag, after) = piece.split_once('>').unwrap();
                let Some(name) = attribute(tag, "name") else {
                    continue;
                };
                let hidden = tag.contains("type=\"hidden\"");
                let value = if tag.starts_with("textarea") {
                    Some(unescape(after.strip_prefix('\n').unwrap_or(after)))
                } else if tag.starts_with("select") {
                    let options = inner.split_once(tag).unwrap().1;
                    let options = &options[..options.find("</select>").unwrap()];
                    let chosen = options
                        .split("<option")
                        .skip(1)
                        .find(|option| option.split('>').next().unwrap().contains(" selected"))
                        .or_else(|| options.split("<option").nth(1))
                        .unwrap();
                    attribute(chosen, "value")
                } else if tag.contains("type=\"checkbox\"") {
                    tag.contains(" checked")
                        .then(|| attribute(tag, "value").unwrap())
                } else {
                    Some(attribute(tag, "value").unwrap_or_default())
                };
                controls.push((name, value, hidden));
            }
            Form { action, controls }
        })
        .collect()
}

fn urlencoded(pairs: &[(String, String)]) -> String {
    let encode = |text: &str| -> String {
        text.bytes()
            .map(|byte| {
                if byte.is_ascii_alphanumeric() {
                    (byte as char).to_string()
                } else {
                    format!("%{byte:02X}")
                }
            })
            .collect()
    };
    pairs
        .iter()
        .map(|(name, value)| format!("{}={}", encode(name), encode(value)))
        .collect::<Vec<_>>()
        .join("&")
}

/// The UI action for one API route: the page that offers the form, where the form posts,
/// the hidden fields that pick it out, what the person fills in, and the change log entry
/// it makes.
struct UiAction {
    page: &'static str,
    posts: &'static str,
    marks: &'static [(&'static str, &'static str)],
    typed: &'static [(&'static str, &'static str)],
    logs: &'static str,
    detail: Value,
}

impl UiAction {
    /// The fields a browser sends: the form's own, with what the person fills in.
    fn fill(&self, page: &Page) -> Vec<(String, String)> {
        let form = forms(&page.body)
            .into_iter()
            .find(|form| {
                let has = |name: &str, hidden: bool| {
                    form.controls
                        .iter()
                        .find(|control| control.0 == name && control.2 == hidden)
                };
                form.action == self.posts
                    && self.marks.iter().all(|(name, value)| {
                        has(name, true).is_some_and(|control| control.1.as_deref() == Some(value))
                    })
                    && self
                        .typed
                        .iter()
                        .all(|(name, _)| has(name, false).is_some())
            })
            .unwrap_or_else(|| panic!("no form for {} on {}", self.logs, page.body));
        let mut fields: Vec<(String, String)> = form
            .controls
            .iter()
            .filter(|(name, ..)| !self.typed.iter().any(|(typed, _)| typed == name))
            .filter_map(|(name, value, _)| Some((name.clone(), value.clone()?)))
            .collect();
        fields.extend(
            self.typed
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned())),
        );
        fields
    }
}

/// Publishers' keys, and the SHA-256 of the 32 key bytes of each.
const ACME_KEY: &str = "RWQBAgMEBQYHCAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8g";
const ACME_FINGERPRINT: &str = "ae216c2ef5247a3782c135efa279a3e4cdc61094270f5d2be58c6204b7a612c9";
const OTHER_KEY: &str = "RWQIBwYFBAMCASAfHh0cGxoZGBcWFRQTEhEQDw4NDAsKCQgHBgUEAwIB";
const OTHER_FINGERPRINT: &str = "4d9dd9451ec30afdac127017bab76d26d74f06efcfa8f27755b8b31aa3bfe4a8";

/// Whether the route changes the install and not a project, so only an install admin may
/// call it and it is logged in the install's change log.
fn of_the_install(route: &str) -> bool {
    route == "POST /v1/projects"
        || route.ends_with("/install-admin")
        // A plugin's action is a project's, which its operators call.
        || (route.contains("/v1/plugins") && !route.contains("/actions/"))
        || route.contains("/v1/publishers")
}

/// Every API route that changes something, with its UI action, or why it has none.
fn ui_actions() -> Vec<(&'static str, Result<UiAction, &'static str>)> {
    let to = |page, posts, marks, typed, logs, detail| {
        Ok(UiAction {
            page,
            posts,
            marks,
            typed,
            logs,
            detail,
        })
    };
    const CHANGE: &str = "/ui/change";
    const RADIO: &str = "/ui/flags/new-radio/change";
    const DARK: &str = "/ui/flags/dark-mode/change";
    const PLUGIN: &str = "/ui/plugins/watch";
    const RELEASED: &str = "/ui/plugins/released";
    vec![
        (
            "POST /v1/plugins/{name}/actions/{action}",
            to(
                "/ui/schedules",
                CHANGE,
                &[("action", "schedule-pause")],
                &[],
                "plugin_action",
                json!({"plugin": "rollout-schedules", "action": "pause", "flag": "new-radio"}),
            ),
        ),
        (
            "POST /v1/plugins",
            Err("its form sends the file as multipart/form-data: see \
                 a_plugin_is_installed_from_its_file_after_a_review"),
        ),
        (
            "POST /v1/import",
            Err("the React application imports, and the server-rendered pages are going"),
        ),
        ("POST /v1/import/preview", Err("it changes nothing")),
        (
            "POST /v1/publishers",
            to(
                "/ui/plugins",
                CHANGE,
                &[("action", "publisher-add")],
                &[("name", "other"), ("key", OTHER_KEY)],
                "add_publisher",
                json!({"name": "other", "fingerprint": OTHER_FINGERPRINT}),
            ),
        ),
        (
            "DELETE /v1/publishers/{name}",
            to(
                "/ui/plugins",
                CHANGE,
                &[("action", "publisher-remove"), ("name", "acme")],
                &[],
                "remove_publisher",
                json!({"name": "acme", "fingerprint": ACME_FINGERPRINT}),
            ),
        ),
        (
            "DELETE /v1/plugins/{name}",
            to(
                PLUGIN,
                CHANGE,
                &[("action", "plugin-remove")],
                &[],
                "remove_plugin",
                json!({"name": "watch"}),
            ),
        ),
        (
            "POST /v1/plugins/{name}/update",
            to(
                RELEASED,
                CHANGE,
                &[("action", "plugin-update")],
                &[("publisher", "")],
                "update_plugin",
                json!({"name": "released", "version": "1.1.0"}),
            ),
        ),
        (
            "PUT /v1/plugins/{name}/enabled",
            to(
                PLUGIN,
                CHANGE,
                &[("action", "plugin-enable"), ("enabled", "yes")],
                &[],
                "set_plugin_enabled",
                json!({"name": "watch", "enabled": true}),
            ),
        ),
        (
            "PUT /v1/plugins/{name}/grant",
            to(
                PLUGIN,
                CHANGE,
                &[("action", "plugin-grant")],
                &[
                    ("projects", "default"),
                    ("role", "viewer"),
                    ("hook", "deny"),
                ],
                "set_plugin_grant",
                json!({"name": "watch", "grant": {
                    "projects": ["default"], "role": "viewer", "groups": null,
                    "own_flags": false, "events": [], "storage_bytes": null, "clock": false,
                    "hosts": [], "decision_hook": {"on_no_answer": "deny"},
                }}),
            ),
        ),
        (
            "PUT /v1/plugins/{name}/limits",
            to(
                PLUGIN,
                CHANGE,
                &[("action", "plugin-limits")],
                &[("memory_bytes", "2097152"), ("call_timeout_ms", "250")],
                "set_plugin_limits",
                json!({"name": "watch", "memory_bytes": 2_097_152, "call_timeout_ms": 250}),
            ),
        ),
        (
            "PUT /v1/plugins/{name}/settings",
            to(
                PLUGIN,
                CHANGE,
                &[("action", "plugin-settings")],
                &[("setting:group", "beta"), ("setting:freeze", "true")],
                "set_plugin_settings",
                json!({"name": "watch", "settings": ["freeze", "group"]}),
            ),
        ),
        (
            "POST /v1/projects",
            to(
                "/ui/projects",
                CHANGE,
                &[("action", "project-new")],
                &[("name", "lab-two")],
                "create_project",
                json!({"name": "lab-two"}),
            ),
        ),
        (
            "PUT /v1/people/{id}/install-admin",
            to(
                "/ui/access",
                CHANGE,
                &[("action", "install-admin"), ("install_admin", "yes")],
                &[],
                "set_install_admin",
                json!({"install_admin": true}),
            ),
        ),
        (
            "POST /v1/flags",
            to(
                "/ui/flags",
                CHANGE,
                &[("action", "flag-new")],
                &[("name", "new-led"), ("description", "A LED")],
                "create_flag",
                json!({"name": "new-led", "description": "A LED"}),
            ),
        ),
        (
            "DELETE /v1/flags/{name}",
            to(
                "/ui/flags",
                DARK,
                &[("change", "delete")],
                &[],
                "delete_flag",
                json!({"flag": "dark-mode"}),
            ),
        ),
        (
            "PUT /v1/flags/{name}/state",
            to(
                "/ui/flags",
                RADIO,
                &[("change", "state")],
                &[("state", "deprecated")],
                "set_state",
                json!({"flag": "new-radio", "state": "deprecated"}),
            ),
        ),
        (
            "PUT /v1/flags/{name}/limits",
            to(
                "/ui/flags",
                RADIO,
                &[("change", "limits")],
                &[
                    ("firmware_exact", "nightly 7\r\n"),
                    ("firmware_ranges", "1.0.0..2.0.0\r\n3.0.0.."),
                    ("hardware", "B\r\nC"),
                ],
                "set_limits",
                json!({
                    "firmware": [{"exact": "nightly 7"}, {"min": "1.0.0", "max": "2.0.0"}, {"min": "3.0.0"}],
                    "hardware": ["B", "C"],
                }),
            ),
        ),
        (
            "PUT /v1/flags/{name}/settings/all",
            to(
                "/ui/flags",
                RADIO,
                &[],
                &[("change", "on"), ("scope", "all"), ("target", "")],
                "set_setting",
                json!({"scope": "all", "value": "on"}),
            ),
        ),
        (
            "PUT /v1/flags/{name}/settings/groups/{group}",
            to(
                "/ui/flags",
                RADIO,
                &[],
                &[("change", "on"), ("scope", "group"), ("target", "lab")],
                "set_setting",
                json!({"scope": "group", "group": "lab"}),
            ),
        ),
        (
            "PUT /v1/flags/{name}/settings/devices/{device}",
            to(
                "/ui/flags",
                RADIO,
                &[],
                &[("change", "off"), ("scope", "device"), ("target", "d1")],
                "set_setting",
                json!({"scope": "device", "device": "d1", "value": "off"}),
            ),
        ),
        (
            "PUT /v1/flags/{name}/kill",
            to(
                "/ui/flags",
                RADIO,
                &[("change", "kill")],
                &[],
                "kill",
                json!({"flag": "new-radio"}),
            ),
        ),
        (
            "DELETE /v1/flags/{name}/kill",
            to(
                "/ui/flags",
                DARK,
                &[("change", "lift")],
                &[],
                "lift_kill",
                json!({"flag": "dark-mode"}),
            ),
        ),
        (
            "POST /v1/flags/{name}/preview",
            Err("it changes nothing: the confirmation of each change to a flag reads it"),
        ),
        (
            "POST /v1/flags/{name}/retries",
            to(
                "/ui/flags",
                RADIO,
                &[("change", "retry")],
                &[("target", "")],
                "retry",
                json!({"flag": "new-radio", "device": null, "retried": 1}),
            ),
        ),
        (
            "PUT /v1/flags/{name}/owners/{kind}/{id}",
            to(
                "/ui/flags",
                CHANGE,
                &[("action", "owner-add"), ("flag", "new-radio")],
                &[("kind", "team"), ("id", "1")],
                "add_owner",
                json!({"flag": "new-radio", "kind": "team", "id": 1}),
            ),
        ),
        (
            "DELETE /v1/flags/{name}/owners/{kind}/{id}",
            to(
                "/ui/flags",
                CHANGE,
                &[("action", "owner-remove"), ("flag", "dark-mode")],
                &[],
                "remove_owner",
                json!({"flag": "dark-mode", "kind": "key", "id": 1}),
            ),
        ),
        (
            "POST /v1/fields",
            to(
                "/ui/fields",
                CHANGE,
                &[("action", "field-new")],
                &[("on", "device"), ("name", "tier")],
                "create_field",
                json!({"on": "device", "name": "tier"}),
            ),
        ),
        (
            "DELETE /v1/fields/{on}/{name}",
            to(
                "/ui/fields",
                CHANGE,
                &[("action", "field-remove"), ("on", "flag")],
                &[],
                "delete_field",
                json!({"on": "flag", "name": "ticket"}),
            ),
        ),
        (
            "PUT /v1/devices/{id}/fields",
            to(
                "/ui/devices/d1",
                CHANGE,
                &[("action", "device-fields")],
                &[("fields", "site=oslo\r\n")],
                "set_device_fields",
                json!({"device": "d1", "fields": {"site": "oslo"}}),
            ),
        ),
        (
            "PUT /v1/flags/{name}/fields",
            to(
                "/ui/flags",
                CHANGE,
                &[("action", "flag-fields"), ("flag", "new-radio")],
                &[("fields", "ticket=a=b")],
                "set_flag_fields",
                json!({"flag": "new-radio", "fields": {"ticket": "a=b"}}),
            ),
        ),
        (
            "PUT /v1/groups/{group}/match",
            to(
                "/ui/groups",
                CHANGE,
                &[("action", "group-match"), ("group", "north")],
                &[("match", "site=oslo")],
                "set_group_match",
                json!({"group": "north", "match": {"site": "oslo"}}),
            ),
        ),
        (
            "POST /v1/groups",
            to(
                "/ui/groups",
                CHANGE,
                &[("action", "group-new")],
                &[("name", "beta")],
                "create_group",
                json!({"name": "beta"}),
            ),
        ),
        (
            "PUT /v1/groups/{group}/devices",
            to(
                "/ui/groups",
                CHANGE,
                &[("action", "group-devices"), ("group", "lab")],
                &[("devices", "d1\r\nd2\r\n")],
                "set_group_devices",
                json!({"group": "lab", "devices": ["d1", "d2"]}),
            ),
        ),
        (
            "DELETE /v1/devices/{id}",
            to(
                "/ui/devices/d2",
                CHANGE,
                &[("action", "device-remove"), ("device", "d2")],
                &[],
                "remove_device",
                json!({"device": "d2"}),
            ),
        ),
        (
            "POST /v1/devices/{id}/report-requests",
            to(
                "/ui/devices/d1",
                CHANGE,
                &[("action", "report-request"), ("device", "d1")],
                &[],
                "request_full_report",
                json!({"device": "d1"}),
            ),
        ),
        (
            "POST /v1/keys",
            to(
                "/ui/access",
                CHANGE,
                &[("action", "key-new")],
                &[("name", "gateway"), ("kind", "connector"), ("role", "")],
                "create_key",
                json!({"name": "gateway", "kind": "connector"}),
            ),
        ),
        (
            "DELETE /v1/keys/{id}",
            to(
                "/ui/access",
                CHANGE,
                &[("action", "key-revoke"), ("id", "2")],
                &[],
                "revoke_key",
                json!({"id": 2}),
            ),
        ),
        (
            "PUT /v1/keys/{id}/access",
            to(
                "/ui/access",
                CHANGE,
                &[("action", "access"), ("kind", "key"), ("id", "2")],
                &[("role", "operator")],
                "set_key_access",
                json!({"id": 2, "role": "operator"}),
            ),
        ),
        (
            "PUT /v1/people/{id}/access",
            to(
                "/ui/access",
                CHANGE,
                &[("action", "access"), ("kind", "person"), ("id", "1")],
                &[("role", "admin")],
                "set_person_access",
                json!({"id": 1, "role": "admin"}),
            ),
        ),
        (
            "POST /v1/roles",
            to(
                "/ui/roles",
                CHANGE,
                &[("action", "role-new")],
                &[("name", "rollout")],
                "create_role",
                json!({"name": "rollout"}),
            ),
        ),
        (
            "PUT /v1/roles/{name}",
            to(
                "/ui/roles",
                CHANGE,
                &[("action", "role-set"), ("name", "spare")],
                &[],
                "set_role",
                json!({"name": "spare"}),
            ),
        ),
        (
            "DELETE /v1/roles/{name}",
            to(
                "/ui/roles",
                CHANGE,
                &[("action", "role-remove"), ("name", "spare")],
                &[],
                "delete_role",
                json!({"name": "spare"}),
            ),
        ),
        (
            "POST /v1/teams",
            to(
                "/ui/teams",
                CHANGE,
                &[("action", "team-new")],
                &[("name", "modem")],
                "create_team",
                json!({"name": "modem"}),
            ),
        ),
        (
            "PUT /v1/teams/{id}",
            to(
                "/ui/teams",
                CHANGE,
                &[("action", "team-edit"), ("id", "1")],
                &[("name", "modem")],
                "update_team",
                json!({"id": 1, "name": "modem"}),
            ),
        ),
        (
            "PUT /v1/teams/{id}/members",
            to(
                "/ui/teams",
                CHANGE,
                &[("action", "team-members"), ("id", "1")],
                &[("members", "key:1")],
                "set_team_members",
                json!({"id": 1}),
            ),
        ),
        (
            "DELETE /v1/teams/{id}",
            to(
                "/ui/teams",
                CHANGE,
                &[("action", "team-remove"), ("id", "1")],
                &[],
                "delete_team",
                json!({"id": 1}),
            ),
        ),
        (
            "POST /v1/webhooks",
            to(
                "/ui/webhooks",
                CHANGE,
                &[("action", "webhook-new")],
                &[
                    ("url", "https://hooks.example/new"),
                    ("event", "flag.killed"),
                    ("event", "device.flag_reverted"),
                ],
                "create_webhook",
                json!({
                    "url": "https://hooks.example",
                    "events": ["flag.killed", "device.flag_reverted"],
                }),
            ),
        ),
        (
            "PUT /v1/webhooks/{id}",
            to(
                "/ui/webhooks",
                CHANGE,
                &[("action", "webhook-set"), ("id", "1")],
                &[
                    ("url", "https://hooks.example/b"),
                    ("event", "flag.created"),
                ],
                "set_webhook",
                json!({"id": 1, "events": ["flag.created"]}),
            ),
        ),
        (
            "DELETE /v1/webhooks/{id}",
            to(
                "/ui/webhooks",
                CHANGE,
                &[("action", "webhook-remove"), ("id", "1")],
                &[],
                "delete_webhook",
                json!({"id": 1}),
            ),
        ),
        (
            "POST /v1/decision-hooks",
            to(
                "/ui/decision-hooks",
                CHANGE,
                &[("action", "hook-new")],
                &[
                    ("url", "https://decide.example/new"),
                    ("timeout_ms", "2000"),
                    ("on_no_answer", "deny"),
                ],
                "create_decision_hook",
                json!({
                    "url": "https://decide.example",
                    "timeout_ms": 2000,
                    "on_no_answer": "deny",
                }),
            ),
        ),
        (
            "PUT /v1/decision-hooks/{id}",
            to(
                "/ui/decision-hooks",
                CHANGE,
                &[("action", "hook-set"), ("id", "1")],
                &[
                    ("url", "https://decide.example/b"),
                    ("timeout_ms", "500"),
                    ("on_no_answer", "allow"),
                ],
                "set_decision_hook",
                json!({"id": 1, "timeout_ms": 500, "on_no_answer": "allow"}),
            ),
        ),
        (
            "DELETE /v1/decision-hooks/{id}",
            to(
                "/ui/decision-hooks",
                CHANGE,
                &[("action", "hook-remove"), ("id", "1")],
                &[],
                "delete_decision_hook",
                json!({"id": 1}),
            ),
        ),
    ]
}

impl Ui {
    /// The fleet, with what each UI action needs to act on: `dark-mode` killed, `new-radio`
    /// reverted on "d1", the key "bob" (2), the role "spare", the team "radio" (1), a
    /// webhook (1), the device field "site", the flag field "ticket" and the empty group
    /// "north".
    async fn everything() -> Self {
        let ui = Self::new().await;
        ui.fleet().await;
        ui.revert("d1", "new-radio").await;
        ui.api(Method::PUT, "/v1/flags/dark-mode/kill", None).await;
        ui.api(
            Method::POST,
            "/v1/keys",
            Some(json!({"name": "bob", "kind": "operator", "role": "viewer"})),
        )
        .await;
        ui.api(
            Method::POST,
            "/v1/roles",
            Some(json!({"name": "spare", "permissions": []})),
        )
        .await;
        ui.api(Method::POST, "/v1/teams", Some(json!({"name": "radio"})))
            .await;
        ui.webhook("https://hooks.example/a").await;
        ui.publisher("acme", ACME_KEY, ACME_FINGERPRINT).await;
        for (on, name) in [("device", "site"), ("flag", "ticket")] {
            ui.api(
                Method::POST,
                "/v1/fields",
                Some(json!({"on": on, "name": name})),
            )
            .await;
        }
        ui.api(Method::POST, "/v1/groups", Some(json!({"name": "north"})))
            .await;
        ui
    }

    /// For the route that updates a plugin, installs one from a release as "released" and
    /// releases a newer version. The source serves it while it is held.
    async fn released_for(&mut self, route: &str) -> Option<source::Source> {
        if !route.ends_with("/update") {
            return None;
        }
        let published = source::Source::start();
        let releases = forge::FakeForge::new();
        let signer = source::Publisher::new();
        let probe = support::component("probe");
        let release = |version: &str| {
            releases.release(
                &published,
                "acme/watch",
                version,
                &[forge::Published {
                    plugin: "probe",
                    component: &probe,
                    signature: signer.sign(&probe, "probe", version),
                }],
            );
        };
        release("1.0.0");
        self.publisher("signer", &signer.key, &signer.fingerprint)
            .await;
        let mut options = iof_server::plugins::Options::default();
        options.sources.roots = vec![published.root.clone()];
        options.sources.forge = releases.clone();
        let entry = iof_server::plugins::Configured {
            name: Some("released".to_owned()),
            source: Some("github:acme/watch@1.0.0".to_owned()),
            ..Default::default()
        };
        iof_server::plugins::Plugins::new(self.pool.clone(), Arc::new(|| START), options)
            .configure(&[entry])
            .await
            .unwrap();
        release("1.1.0");
        self.root = Some(published.root.clone());
        self.forge = Some(releases.clone());
        Some(published)
    }

    /// Registers the hook that `route` changes or removes. Only for those routes, or it
    /// would be asked about the other routes' changes.
    async fn hook_for(&self, route: &str) {
        if route.contains("/actions/") {
            self.schedules().await;
        } else if route.contains("/v1/plugins/") && !route.ends_with("/update") {
            self.plugin("watch").await;
        }
        if route.contains("/v1/decision-hooks/") {
            let hook = json!({
                "url": "https://decide.example/a", "timeout_ms": 5000, "on_no_answer": "deny",
            });
            self.api(Method::POST, "/v1/decision-hooks", Some(hook))
                .await;
        }
    }

    /// Installs the example plugin as `name`, as an install admin's key would.
    async fn plugin(&self, name: &str) {
        self.install_plugin(name, "example").await;
    }

    /// Installs the rollout schedules plugin, grants it the default project and turns it
    /// on, and starts a schedule of `new-radio`.
    async fn schedules(&self) {
        self.schedules_on().await;
        let steps = json!([{"percent": 10, "wait_seconds": 3600}]);
        let body = json!({"flag": "new-radio", "steps": steps, "confirmed_percent": 90});
        self.api(
            Method::POST,
            "/v1/plugins/rollout-schedules/actions/start",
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
            "clock": true, "events": ["flag.setting_set", "flag.limits_set", "flag.killed"],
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

    /// Trusts a publisher, as an install admin's key would.
    async fn publisher(&self, name: &str, key: &str, fingerprint: &str) {
        let mut connection = self.pool.acquire().await.unwrap();
        let (_, installer) =
            keys::create_install_admin(&mut connection, &format!("truster-{name}"), "test", START)
                .await
                .unwrap();
        drop(connection);
        let body = json!({"name": name, "key": key, "fingerprint": fingerprint});
        let request = Request::post("/v1/publishers")
            .header(header::AUTHORIZATION, format!("Bearer {installer}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let router = api::router(self.pool.clone(), false, Arc::new(|| START), Vec::new());
        let response = router.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);
    }

    /// Registers a webhook for new flags.
    async fn webhook(&self, url: &str) {
        let body = json!({"url": url, "events": ["flag.created"]});
        self.api(Method::POST, "/v1/webhooks", Some(body)).await;
    }

    async fn install_admin(&self, person: i64) {
        let mut connection = self.pool.acquire().await.unwrap();
        people::set_install_admin(&mut connection, person, true)
            .await
            .unwrap();
    }

    /// The entries of the change log that records what `route` does.
    async fn log_of(&self, route: &str) -> Vec<Value> {
        if !of_the_install(route) {
            return self.log().await;
        }
        let mut connection = self.pool.acquire().await.unwrap();
        let (_, root) =
            match keys::create_install_admin(&mut connection, "root", "test", START).await {
                Ok(created) => created,
                // Made by an earlier read: replace it, since a token is shown once.
                Err(_) => {
                    sqlx::query("UPDATE api_keys SET revoked_at = 1 WHERE name = 'root'")
                        .execute(&mut *connection)
                        .await
                        .unwrap();
                    keys::create_install_admin(&mut connection, "root", "test", START)
                        .await
                        .unwrap()
                }
            };
        drop(connection);
        let request = Request::get("/v1/install/change-log")
            .header(header::AUTHORIZATION, format!("Bearer {root}"))
            .body(Body::empty())
            .unwrap();
        let router = api::router(self.pool.clone(), false, Arc::new(|| START), Vec::new());
        let response = router.oneshot(request).await.unwrap();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let log: Value = serde_json::from_slice(&bytes).unwrap();
        log["entries"].as_array().unwrap().clone()
    }

    async fn revert(&self, device: &str, flag: &str) {
        let reverted = State {
            name: flag.to_owned(),
            state: FlagState::Reverted,
            waiting_for_restart: false,
            revert_reason: Some(RevertReason::Reset),
            revert_number: Some(1),
            confirmed_by_condition: false,
        };
        self.device(device, vec![reverted], None).await;
    }

    async fn log(&self) -> Vec<Value> {
        let log = self.api(Method::GET, "/v1/change-log", None).await;
        log["entries"].as_array().unwrap().clone()
    }

    async fn post(&self, cookie: &str, path: &str, fields: &[(String, String)]) -> Page {
        self.browse(Method::POST, path, &[cookie], Some(&urlencoded(fields)))
            .await
    }
}

/// Every operation of the OpenAPI document but the reads, as `METHOD /path`.
fn changing_routes() -> Vec<String> {
    let document: Value = serde_json::from_str(api::OPENAPI).unwrap();
    document["paths"]
        .as_object()
        .unwrap()
        .iter()
        .flat_map(|(path, item)| {
            item.as_object()
                .unwrap()
                .keys()
                .filter(|method| *method != "get")
                .map(move |method| format!("{} {path}", method.to_uppercase()))
        })
        .collect()
}

#[test]
fn every_api_route_that_changes_something_has_a_ui_action_or_a_reason() {
    let mut documented = changing_routes();
    let mut listed: Vec<String> = ui_actions()
        .iter()
        .map(|(route, _)| (*route).to_owned())
        .collect();
    documented.sort();
    listed.sort();

    assert_eq!(listed, documented);
}

/// The table above follows the OpenAPI document, so the document must leave no route out:
/// neither a path the API's source routes, nor a method one of its paths answers.
#[tokio::test]
async fn the_openapi_document_leaves_out_no_route_that_changes_something() {
    let document: Value = serde_json::from_str(api::OPENAPI).unwrap();
    let paths = document["paths"].as_object().unwrap();
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = vec![source.join("api.rs")];
    files.extend(
        std::fs::read_dir(source.join("api"))
            .unwrap()
            .map(|entry| entry.unwrap().path()),
    );
    let mut routed = 0;
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        for call in text.split(".route(").skip(1) {
            let path = call.split('"').nth(1).unwrap();
            assert!(paths.contains_key(path), "{path} is not in openapi.json");
            routed += 1;
        }
    }
    assert!(routed >= paths.len(), "{routed} routes found in the source");

    let ui = Ui::without_sign_in().await;
    let router = api::router(ui.pool.clone(), false, Arc::new(|| START), Vec::new());
    for (path, item) in paths {
        for method in [Method::POST, Method::PUT, Method::PATCH, Method::DELETE] {
            if item.get(method.as_str().to_lowercase()).is_some() {
                continue;
            }
            let request = Request::builder()
                .method(method.clone())
                .uri(path.replace(['{', '}'], ""))
                .header(header::AUTHORIZATION, format!("Bearer {}", ui.alice))
                .body(Body::empty())
                .unwrap();
            let status = router.clone().oneshot(request).await.unwrap().status();
            assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "{method} {path}");
        }
    }
}

#[tokio::test]
async fn each_ui_action_is_reviewed_then_confirmed_and_logged_as_the_persons() {
    for (route, action) in ui_actions() {
        let Ok(action) = action else { continue };
        let mut ui = Ui::everything().await;
        ui.hook_for(route).await;
        let _published = ui.released_for(route).await;
        let (ada, cookie) = ui.signed_in("Ada", "iof-admins").await;
        if of_the_install(route) {
            ui.install_admin(ada).await;
            ui.signed_in("Pat", "iof-viewers").await;
        }
        let before = ui.log_of(route).await.len();

        let page = ui.get(action.page, &[&cookie]).await;
        let review = ui.post(&cookie, action.posts, &action.fill(&page)).await;
        assert_eq!(review.status, StatusCode::OK, "{route}: {}", review.body);
        assert_eq!(
            ui.log_of(route).await.len(),
            before,
            "{route} changed unconfirmed"
        );
        let confirm = forms(&review.body)
            .into_iter()
            .find(|form| form.action == action.posts)
            .unwrap();
        let fields: Vec<(String, String)> = confirm
            .controls
            .into_iter()
            .filter_map(|(name, value, _)| Some((name, value?)))
            .collect();
        let done = ui.post(&cookie, action.posts, &fields).await;
        assert!(
            matches!(done.status, StatusCode::OK | StatusCode::SEE_OTHER),
            "{route}: {}",
            done.body
        );

        let log = ui.log_of(route).await;
        assert_eq!(log.len(), before + 1, "{route}");
        let entry = &log[before];
        assert_eq!(
            (&entry["action"], &entry["by"]),
            (&json!(action.logs), &json!("Ada")),
            "{route}"
        );
        for (key, value) in action.detail.as_object().unwrap() {
            assert_eq!(&entry["detail"][key], value, "{route}: {}", entry["detail"]);
        }
    }
}

#[tokio::test]
async fn each_ui_action_is_refused_for_a_role_without_the_permission() {
    for (route, action) in ui_actions() {
        let Ok(action) = action else { continue };
        let mut ui = Ui::everything().await;
        ui.hook_for(route).await;
        let _published = ui.released_for(route).await;
        let (ada, admin) = ui.signed_in("Ada", "iof-admins").await;
        if of_the_install(route) {
            ui.install_admin(ada).await;
        }
        let (_, viewer) = ui.signed_in("Vic", "iof-viewers").await;
        let before = ui.log_of(route).await.len();
        // The viewer sends what the admin's form would, with the viewer's own form token.
        let mut fields = action.fill(&ui.get(action.page, &[&admin]).await);
        let csrf = ui.csrf(&viewer).await;
        for field in &mut fields {
            if field.0 == "csrf" {
                field.1.clone_from(&csrf);
            }
        }
        fields.push(("confirmed".to_owned(), "yes".to_owned()));

        let offered = ui.get(action.page, &[&viewer]).await;
        let refused = ui.post(&viewer, action.posts, &fields).await;

        for form in forms(&offered.body) {
            // Only the shell's own forms: the theme switch and sign-out.
            assert!(
                ["/sign-out", "/ui/theme"].contains(&form.action.as_str()),
                "{route}"
            );
        }
        assert_eq!(refused.status, StatusCode::FORBIDDEN, "{route}");
        let needed = if of_the_install(route) {
            "this needs an install admin"
        } else if route.contains("/v1/webhooks")
            || route.contains("/v1/decision-hooks")
            || route.contains("/v1/fields")
        {
            "this needs the admin role"
        } else {
            "this needs the permission"
        };
        contains(&refused, needed);
        assert_eq!(ui.log_of(route).await.len(), before, "{route}");
    }
}

#[tokio::test]
async fn a_new_key_is_shown_once_on_the_page_that_makes_it() {
    let ui = Ui::new().await;
    ui.fleet().await;
    let (_, cookie) = ui.signed_in("Ada", "iof-admins").await;

    let made = ui
        .post_change(
            &cookie,
            "action=key-new&name=ci&kind=operator&role=operator&groups=lab&own_flags=yes&confirmed=yes",
        )
        .await;

    assert_eq!(made.status, StatusCode::OK, "{}", made.body);
    assert_eq!(made.headers[header::CACHE_CONTROL], "no-store");
    let token = made.body.split("<code>").nth(1).unwrap();
    let token = &token[..token.find("</code>").unwrap()];
    let mut connection = ui.pool.acquire().await.unwrap();
    let caller = keys::authenticate(&mut connection, token, keys::Kind::Operator)
        .await
        .unwrap();
    assert_eq!(
        (caller.name.as_str(), caller.groups, caller.own_flags),
        ("ci", Some(vec!["lab".to_owned()]), true)
    );
    drop(connection);
    let access = ui.get("/ui/access", &[&cookie]).await;
    assert!(!access.body.contains(token));
    // The API's own refusals are shown.
    let again = ui
        .post_change(
            &cookie,
            "action=key-new&name=ci&kind=connector&role=&confirmed=yes",
        )
        .await;
    assert_eq!(again.status, StatusCode::CONFLICT);
    let roleless = ui
        .post_change(
            &cookie,
            "action=key-new&name=x&kind=operator&role=&confirmed=yes",
        )
        .await;
    assert_eq!(roleless.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn the_access_page_lists_connector_keys_so_they_can_be_revoked() {
    let ui = Ui::new().await;
    ui.api(
        Method::POST,
        "/v1/keys",
        Some(json!({"name": "gateway", "kind": "connector"})),
    )
    .await;
    let (_, cookie) = ui.signed_in("Ada", "iof-admins").await;

    let page = ui.get("/ui/access", &[&cookie]).await;
    contains(
        &page,
        "<td>gateway</td><td>connector: the check-in call only</td>",
    );
    assert!(!page.body.contains(
        "name=\"kind\" value=\"key\"><input type=\"hidden\" name=\"id\" value=\"2\"><select"
    ));
    let back = ui
        .confirm(
            &cookie,
            "action=key-revoke&id=2",
            "Revoke the key 2. Every request that uses it is refused from then on",
        )
        .await;

    assert_eq!(back, "/ui/access");
    let after = ui.get("/ui/access", &[&cookie]).await;
    assert!(!after.body.contains("<td>gateway</td>"), "{}", after.body);
}

#[tokio::test]
async fn deleting_limiting_and_retrying_a_flag_say_what_they_do_and_whom_they_reach() {
    let ui = Ui::everything().await;
    let (_, cookie) = ui.signed_in("Ann", "iof-ops").await;
    let csrf = ui.csrf(&cookie).await;

    for (form, words, reach) in [
        (
            "change=delete",
            "Delete new-radio, with its settings, limits, kill and owners.",
            "It reaches 2 devices: every device that has checked in.",
        ),
        (
            "change=limits&firmware_exact=%3Cb%3E&firmware_ranges=..2.0.0&hardware=B",
            "Replace the limits of new-radio with: firmware &lt;b&gt;; firmware any to 2.0.0; hardware B.",
            "It reaches 2 devices: every device that has checked in.",
        ),
        (
            "change=limits&firmware_exact=&firmware_ranges=&hardware=",
            "Remove every limit of new-radio.",
            "It reaches 2 devices",
        ),
        (
            "change=retry&target=",
            "Retry new-radio on every device that reverted it.",
            "It reaches 1 device: those that reverted it.",
        ),
        (
            "change=retry&target=d2",
            "Retry new-radio on the device d2.",
            "It reaches 0 devices.",
        ),
        (
            "change=retry&target=d1",
            "Retry new-radio on the device d1.",
            "It reaches 1 device.",
        ),
    ] {
        let review = ui
            .browse(
                Method::POST,
                "/ui/flags/new-radio/change",
                &[&cookie],
                Some(&format!("csrf={csrf}&{form}")),
            )
            .await;
        contains(&review, words);
        contains(&review, reach);
    }
    let retried = ui
        .browse(
            Method::POST,
            "/ui/flags/new-radio/change",
            &[&cookie],
            Some(&format!("csrf={csrf}&change=retry&target=d2&confirmed=yes")),
        )
        .await;
    contains(&retried, "Retried on 0 devices.");
    let bad = ui
        .browse(
            Method::POST,
            "/ui/flags/new-radio/change",
            &[&cookie],
            Some(&format!("csrf={csrf}&change=limits&firmware_ranges=1.0.0")),
        )
        .await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
    contains(&bad, "&quot;1.0.0&quot; is not a range: write min..max");
}

#[tokio::test]
async fn the_limits_and_members_forms_start_with_what_is_there() {
    let ui = Ui::new().await;
    ui.fleet().await;
    ui.api(
        Method::PUT,
        "/v1/flags/new-radio/limits",
        Some(json!({
            "firmware": [{"exact": "nightly"}, {"min": "1.0.0"}, {"max": "2.0.0"}],
            "hardware": ["B", "C"],
        })),
    )
    .await;
    let (_, cookie) = ui.signed_in("Ann", "iof-ops").await;

    let flags = ui.get("/ui/flags", &[&cookie]).await;
    let groups = ui.get("/ui/groups", &[&cookie]).await;

    contains(&flags, ">\nnightly</textarea>");
    contains(&flags, ">\n1.0.0..\n..2.0.0</textarea>");
    contains(&flags, ">\nB\nC</textarea>");
    contains(&groups, ">\nd1</textarea>");
}

#[tokio::test]
async fn a_person_limited_to_groups_is_offered_only_what_their_groups_allow() {
    let ui = Ui::everything().await;
    ui.api(
        Method::POST,
        "/v1/roles",
        Some(json!({"name": "killer", "permissions": [
            "devices.read", "flags.create", "flags.delete", "flags.limits", "flags.retry",
            "groups.manage", "devices.remove", "devices.request-report",
        ]})),
    )
    .await;
    let (person, cookie) = ui.signed_in("Lee", "killers").await;
    ui.api(
        Method::PUT,
        &format!("/v1/people/{person}/access"),
        Some(json!({"role": "killer", "groups": ["lab"]})),
    )
    .await;

    let flags = ui.get("/ui/flags", &[&cookie]).await;
    let groups = ui.get("/ui/groups", &[&cookie]).await;
    let refused = ui
        .post_change(&cookie, "action=device-remove&device=d2&confirmed=yes")
        .await;

    contains(&flags, "value=\"flag-new\"");
    contains(&flags, "value=\"retry\"");
    assert!(!flags.body.contains("value=\"delete\""), "{}", flags.body);
    assert!(!flags.body.contains("value=\"limits\""), "{}", flags.body);
    assert!(!groups.body.contains("value=\"group-"), "{}", groups.body);
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    contains(
        &refused,
        "this needs a group that holds the device &quot;d2&quot;",
    );
}

#[tokio::test]
async fn a_role_that_cannot_read_devices_still_acts_on_them_by_name() {
    let ui = Ui::new().await;
    ui.fleet().await;
    ui.api(
        Method::POST,
        "/v1/roles",
        Some(json!({"name": "killer", "permissions": [
            "groups.manage", "devices.remove", "devices.request-report",
        ]})),
    )
    .await;
    let (_, cookie) = ui.signed_in("Kim", "killers").await;

    let groups = ui.get("/ui/groups", &[&cookie]).await;
    let devices = ui.get("/ui/devices", &[&cookie]).await;

    assert_eq!(
        (groups.status, devices.status),
        (StatusCode::OK, StatusCode::OK)
    );
    for action in ["group-new", "group-devices"] {
        contains(&groups, &format!("value=\"{action}\""));
    }
    for action in ["device-remove", "report-request"] {
        contains(&devices, &format!("value=\"{action}\""));
    }
    // Nothing it may not read is shown.
    assert!(!groups.body.contains("<table"), "{}", groups.body);
    assert!(!devices.body.contains("<table"), "{}", devices.body);
    ui.confirm(
        &cookie,
        "action=report-request&device=d1",
        "Ask the device d1 for a full report",
    )
    .await;
}

#[tokio::test]
async fn a_device_has_a_page_with_what_it_reported_and_how_each_flag_resolves() {
    let ui = Ui::everything().await;
    let (_, cookie) = ui.signed_in("Vic", "iof-viewers").await;

    let list = ui.get("/ui/devices", &[&cookie]).await;
    let page = ui.get("/ui/devices/d1", &[&cookie]).await;
    let missing = ui.get("/ui/devices/nobody", &[&cookie]).await;

    contains(&list, "<a href=\"/ui/devices/d1\">d1</a>");
    for shown in [
        "<dt>Firmware</dt><dd>1.2.0</dd>",
        "<dt>Protocol</dt><dd>1.0</dd>",
        "<dt>Signing key IDs</dt><dd>1</dd>",
        "<dt>Full report asked for</dt><dd>no</dd>",
        "<td>dark-mode</td><td><span class=\"badge crit\">killed</span></td>",
        "<td>new-radio</td><td><span class=\"badge crit\">reverted</span></td><td><span class=\"badge crit\">reverted</span> (reset)</td>",
    ] {
        contains(&page, shown);
    }
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    // A set d2 refused, a flag it is yet to turn on, and one IoF no longer has.
    ui.api(
        Method::PUT,
        "/v1/flags/new-radio/settings/devices/d2",
        Some(json!({"value": "on"})),
    )
    .await;
    ui.api(Method::DELETE, "/v1/flags/dark-mode", None).await;
    sqlx::query(
        "INSERT INTO device_sets (device_id, number, content_hash, bytes, key_id, refusal_reason)
         VALUES ('d2', 7, $1, $1, 1, 'too_large')",
    )
    .bind(vec![0u8])
    .execute(&ui.pool)
    .await
    .unwrap();
    let other = ui.get("/ui/devices/d2", &[&cookie]).await;
    for shown in [
        "<dt>Refusal</dt><dd>set 7 refused: too_large</dd>",
        "<dt>Declared flags IoF lacks</dt><dd>dark-mode</dd>",
        "<td>new-radio</td><td><span class=\"badge good\">on</span> <small>(device)</small></td><td>—</td><td>pending</td>",
    ] {
        contains(&other, shown);
    }
    // A viewer may neither remove a device by its ID nor ask it for a report.
    assert!(!list.body.contains("device-remove"), "{}", list.body);
}

#[tokio::test]
async fn a_form_that_names_nothing_to_act_on_is_refused() {
    let ui = Ui::new().await;
    let (_, cookie) = ui.signed_in("Ada", "iof-admins").await;

    for (fields, why) in [
        ("action=device-remove&device=", "name the device"),
        ("action=report-request", "name the device"),
        ("action=group-devices&group=&devices=d1", "name the group"),
    ] {
        let page = ui.post_change(&cookie, fields).await;
        assert_eq!(page.status, StatusCode::BAD_REQUEST, "{fields}");
        contains(&page, why);
    }
}

#[tokio::test]
async fn each_new_confirmation_says_what_the_change_does() {
    let ui = Ui::new().await;
    ui.fleet().await;
    let (_, cookie) = ui.signed_in("Ada", "iof-admins").await;

    for (fields, words) in [
        (
            "action=flag-new&name=new-led&description=",
            "<p>Create the flag new-led. It is off on every device until someone sets it.</p>",
        ),
        (
            "action=group-new&name=bench",
            "<p>Make the group bench, with no devices yet.</p>",
        ),
        (
            "action=group-devices&group=lab&devices=d1%0D%0Ad2",
            "<p>Set the devices of the group lab to: d1, d2. The group",
        ),
        (
            "action=group-devices&group=lab&devices=",
            "<p>Set the devices of the group lab to: none. The group",
        ),
        (
            "action=device-remove&device=d2",
            "<p>Remove the device d2: its record, its own settings and its group membership. \
             If it checks in again it appears as a new device.</p>",
        ),
        (
            "action=key-new&name=ci&kind=operator&role=operator&groups=lab%0D%0Abench&own_flags=yes",
            "<p>Make the operator key ci with the role operator, for the groups lab, bench, \
             for only the flags it owns. The next page shows the key, this once.</p>",
        ),
        (
            "action=key-new&name=gw&kind=connector&role=&groups=",
            "<p>Make the connector key gw. The next page shows the key, this once.</p>",
        ),
    ] {
        let review = ui.post_change(&cookie, fields).await;
        assert_eq!(review.status, StatusCode::OK, "{fields}: {}", review.body);
        contains(&review, words);
    }
}

#[tokio::test]
async fn a_device_that_never_checked_in_is_removed_by_its_id() {
    let ui = Ui::new().await;
    ui.fleet().await;
    ui.api(
        Method::PUT,
        "/v1/groups/lab/devices",
        Some(json!({"devices": ["d1", "ghost"]})),
    )
    .await;
    let (_, cookie) = ui.signed_in("Ann", "iof-ops").await;

    let list = ui.get("/ui/devices", &[&cookie]).await;
    contains(&list, "<h2>Remove a device</h2>");
    contains(
        &list,
        "name=\"action\" value=\"device-remove\"><input name=\"device\" placeholder=\"device ID\"",
    );
    let back = ui
        .confirm(
            &cookie,
            "action=device-remove&device=ghost",
            "Remove the device ghost",
        )
        .await;

    assert_eq!(back, "/ui/devices");
    let groups = ui.api(Method::GET, "/v1/groups", None).await;
    assert_eq!(groups["groups"][0]["devices"], json!(["d1"]));
}

#[tokio::test]
async fn a_change_waiting_for_a_restart_is_shown_on_the_device_and_in_the_list() {
    let ui = Ui::new().await;
    ui.fleet().await;
    let waiting = State {
        name: "new-radio".to_owned(),
        state: FlagState::OnTrial,
        waiting_for_restart: true,
        revert_reason: None,
        revert_number: None,
        confirmed_by_condition: false,
    };
    ui.device("d3", vec![waiting], None).await;
    let (_, cookie) = ui.signed_in("Vic", "iof-viewers").await;

    let page = ui.get("/ui/devices/d3", &[&cookie]).await;
    let list = ui.get("/ui/devices", &[&cookie]).await;

    contains(
        &page,
        "<td><span class=\"badge warn\">on trial</span></td><td>waiting for a restart</td>",
    );
    contains(&list, "new-radio (waiting for a restart)");
}

#[tokio::test]
async fn a_flag_its_condition_confirmed_says_so_on_the_device() {
    let ui = Ui::new().await;
    ui.fleet().await;
    let soaked = State {
        name: "new-radio".to_owned(),
        state: FlagState::Confirmed,
        waiting_for_restart: false,
        revert_reason: None,
        revert_number: None,
        confirmed_by_condition: true,
    };
    ui.device("d3", vec![soaked], None).await;
    let (_, cookie) = ui.signed_in("Vic", "iof-viewers").await;

    let page = ui.get("/ui/devices/d3", &[&cookie]).await;

    contains(
        &page,
        "confirmed</span> <small>(by its condition)</small></td>",
    );
}

#[tokio::test]
async fn a_person_limited_to_groups_cannot_open_a_device_outside_them() {
    let ui = Ui::new().await;
    ui.fleet().await;
    let (_, cookie) = ui.signed_in("Lee", "lab-team").await;

    let inside = ui.get("/ui/devices/d1", &[&cookie]).await;
    let outside = ui.get("/ui/devices/d2", &[&cookie]).await;

    assert_eq!(inside.status, StatusCode::OK, "{}", inside.body);
    assert_eq!(outside.status, StatusCode::FORBIDDEN, "{}", outside.body);
    contains(
        &outside,
        "this needs a group that holds the device &quot;d2&quot;",
    );
    assert!(
        !outside.body.contains("<dt>Firmware</dt>"),
        "{}",
        outside.body
    );
}

#[tokio::test]
async fn the_stale_page_s_form_stays_in_the_project_it_reports_on() {
    let ui = Ui::new().await;
    ui.fleet().await;
    ui.lab().await;
    let (ann, cookie) = ui.signed_in("Ann", "iof-ops").await;
    ui.give("lab", ann, Role::Viewer).await;

    let lab = ui.get("/ui/stale?project=lab", &[&cookie]).await;
    let default = ui.get("/ui/stale", &[&cookie]).await;

    let hidden = "<input type=\"hidden\" name=\"project\" value=\"lab\">";
    assert!(lab.body.contains(hidden), "{}", lab.body);
    assert!(!default.body.contains("name=\"project\" value="));
}

// Projects: IOF-193, IOF-194, IOF-239. See "In the web UI" in design/projects.md.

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

    /// Whether `new-radio` of `project` is killed.
    async fn killed(&self, project: &str) -> bool {
        let kills: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM kills WHERE project = $1 AND flag = 'new-radio'",
        )
        .bind(project)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        kills == 1
    }
}

#[tokio::test]
async fn a_person_of_one_project_can_neither_read_nor_change_another() {
    let ui = Ui::new().await;
    ui.fleet().await;
    ui.lab().await;
    let (_, cookie) = ui.signed_in("Ann", "iof-ops").await;

    for path in [
        "/ui/flags",
        "/ui/groups",
        "/ui/devices",
        "/ui/devices/lab-1",
        "/ui/change-log",
        "/ui/roles",
        "/ui/teams",
        "/ui/access",
    ] {
        let page = ui.get(&format!("{path}?project=lab"), &[&cookie]).await;
        assert_eq!(page.status, StatusCode::FORBIDDEN, "{path}");
        assert!(!page.body.contains("Lab only"), "{path}");
        assert!(!page.body.contains("<td>lab-1"), "{path}");
    }
    let csrf = ui.csrf(&cookie).await;
    let kill = format!("csrf={csrf}&change=kill&confirmed=yes");
    let flag = "/ui/flags/new-radio/change?project=lab";
    let refused = ui.browse(Method::POST, flag, &[&cookie], Some(&kill)).await;
    let create = format!("csrf={csrf}&action=flag-new&name=sneaky&confirmed=yes");
    let made = ui
        .browse(
            Method::POST,
            "/ui/change?project=lab",
            &[&cookie],
            Some(&create),
        )
        .await;
    let projects = ui.get("/ui/projects", &[&cookie]).await;

    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.body);
    assert_eq!(made.status, StatusCode::FORBIDDEN, "{}", made.body);
    assert!(!ui.killed("lab").await && !ui.killed("default").await);
    assert_eq!(projects.status, StatusCode::FORBIDDEN);
    contains(&projects, "this needs an install admin");
    // With one project there is nothing to choose.
    let page = ui.get("/ui/flags", &[&cookie]).await;
    assert!(!page.body.contains("Project:"), "{}", page.body);
    assert!(!page.body.contains("/ui/projects"), "{}", page.body);
}

#[tokio::test]
async fn a_person_whose_role_is_in_another_project_works_there() {
    let ui = Ui::new().await;
    ui.fleet().await;
    ui.lab().await;
    let (nia, cookie) = ui.signed_in("Nia", "nobody").await;
    ui.give("lab", nia, Role::Operator).await;

    let sent = ui.get("/ui/devices", &[&cookie]).await;
    assert_eq!(sent.status, StatusCode::SEE_OTHER);
    assert_eq!(sent.location.as_deref(), Some("/ui/devices?project=lab"));
    let flags = ui.get("/ui/flags?project=lab", &[&cookie]).await;
    contains(&flags, "Lab only");
    contains(&flags, "<strong aria-current=\"true\">lab</strong>");
    contains(&flags, "href=\"/ui/devices?project=lab\"");
    contains(&flags, "action=\"/ui/flags/new-radio/change?project=lab\"");
    contains(&flags, "action=\"/ui/change?project=lab\"");
    assert!(!flags.body.contains("dark-mode"), "{}", flags.body);
    let devices = ui.get("/ui/devices?project=lab", &[&cookie]).await;
    contains(
        &devices,
        "<a href=\"/ui/devices/lab-1?project=lab\">lab-1</a>",
    );

    let token = flags.body.split("name=\"csrf\" value=\"").nth(1).unwrap();
    let kill = format!("csrf={}&change=kill", &token[..64]);
    let path = "/ui/flags/new-radio/change?project=lab";
    let review = ui.browse(Method::POST, path, &[&cookie], Some(&kill)).await;
    contains(&review, "In the project <strong>lab</strong>.");
    contains(
        &review,
        "It reaches 1 device: every device that has checked in.",
    );
    let done = ui
        .browse(
            Method::POST,
            path,
            &[&cookie],
            Some(&format!("{kill}&confirmed=yes")),
        )
        .await;

    assert_eq!(done.location.as_deref(), Some("/ui/flags?project=lab"));
    assert!(ui.killed("lab").await);
    assert!(!ui.killed("default").await);
}

#[tokio::test]
async fn an_install_admin_creates_projects_and_makes_install_admins() {
    let ui = Ui::new().await;
    let (ada, cookie) = ui.signed_in("Ada", "iof-admins").await;
    let (vic, _) = ui.signed_in("Vic", "iof-viewers").await;
    ui.install_admin(ada).await;

    let to = ui
        .confirm(
            &cookie,
            "action=project-new&name=lab",
            "Create the project lab, with no flags, devices or keys.",
        )
        .await;
    assert_eq!(to, "/ui/projects");
    let projects = ui.get("/ui/projects", &[&cookie]).await;
    contains(&projects, "<a href=\"/ui/flags?project=lab\">lab</a>");
    contains(&projects, "create_project");
    contains(
        &projects,
        "<strong aria-current=\"true\">default</strong><a href=\"/ui/flags?project=lab\">lab</a>",
    );
    let there = ui.get("/ui/flags?project=lab", &[&cookie]).await;
    contains(&there, "No flags yet.");
    let nowhere = ui.get("/ui/flags?project=nowhere", &[&cookie]).await;
    assert_eq!(nowhere.status, StatusCode::NOT_FOUND);
    contains(&nowhere, "no project is named &quot;nowhere&quot;");

    let access = ui.get("/ui/access", &[&cookie]).await;
    contains(&access, "install admin: admin in every project");
    contains(
        &access,
        "name=\"install_admin\" value=\"yes\"> install admin",
    );
    ui.confirm(
        &cookie,
        &format!("action=install-admin&id={vic}&install_admin=yes"),
        &format!("Make the person {vic} an install admin"),
    )
    .await;
    let access = ui.get("/ui/access", &[&cookie]).await;
    assert!(
        !access.body.contains("Make install admin"),
        "{}",
        access.body
    );
    ui.confirm(
        &cookie,
        &format!("action=install-admin&id={vic}&install_admin=no"),
        &format!("Stop the person {vic} being an install admin."),
    )
    .await;
    let key = ui
        .post_change(
            &cookie,
            "action=key-new&name=ops&kind=operator&role=&install_admin=yes&confirmed=yes",
        )
        .await;
    contains(&key, "<code>iof_operator_");
    let access = ui.get("/ui/access", &[&cookie]).await;
    contains(
        &access,
        "<td>ops</td><td>install admin: admin in every project</td>",
    );
}

impl Ui {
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

    let here = ui.get("/ui/devices", &[&cookie]).await;
    let there = ui.get("/ui/devices?project=lab", &[&cookie]).await;

    assert!(here.body.contains(">d1</a>") && !here.body.contains(">d2</a>"));
    assert!(!here.body.contains(">lab-1</a>"), "{}", here.body);
    assert!(there.body.contains(">lab-1</a>") && !there.body.contains(">lab-2</a>"));
    assert!(!there.body.contains(">d1</a>"), "{}", there.body);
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
    let csrf = ui.csrf(&cookie).await;
    let kill = format!("csrf={csrf}&change=kill&confirmed=yes");

    let there = "/ui/flags/new-radio/change?project=lab";
    let refused = ui
        .browse(Method::POST, there, &[&cookie], Some(&kill))
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.body);
    assert!(!ui.killed("lab").await);

    let here = "/ui/flags/new-radio/change";
    let done = ui.browse(Method::POST, here, &[&cookie], Some(&kill)).await;
    assert_eq!(done.status, StatusCode::SEE_OTHER, "{}", done.body);
    assert!(ui.killed("default").await);
}

// Percentage rollout: IOF-57, IOF-181, IOF-182, IOF-184, IOF-230. The buckets of
// `new-radio` are 5 for d1 and 17 for d2 (the hash is in design/percentage.md).

/// Reviews a change to `new-radio`, and confirms it when `confirm` is set.
async fn change_radio(ui: &Ui, cookie: &str, fields: &str, confirm: bool) -> Page {
    let csrf = ui.csrf(cookie).await;
    let confirmed = if confirm { "&confirmed=yes" } else { "" };
    ui.browse(
        Method::POST,
        "/ui/flags/new-radio/change",
        &[cookie],
        Some(&format!("csrf={csrf}&{fields}{confirmed}")),
    )
    .await
}

#[tokio::test]
async fn a_percentage_is_set_raised_and_lowered_and_shows_how_many_devices_are_in() {
    let ui = Ui::new().await;
    ui.fleet().await;
    let (_, cookie) = ui.signed_in("Ann", "iof-ops").await;
    let form = ui.get("/ui/flags", &[&cookie]).await;
    contains(&form, "<option value=\"percentage\">a percentage</option>");
    contains(&form, "name=\"percentage\"");

    for (share, taken) in [(6, 1), (30, 2), (5, 0)] {
        let fields = format!("change=percentage&percentage={share}&scope=all&target=");
        let review = change_radio(&ui, &cookie, &fields, false).await;
        contains(
            &review,
            &format!("Set new-radio to {share}% for all devices."),
        );
        contains(
            &review,
            &format!(
                "It reaches 2 devices: every device that has checked in. \
                 In at {share}%: {taken} of them."
            ),
        );
        contains(&review, &format!("name=\"percentage\" value=\"{share}\""));

        let done = change_radio(&ui, &cookie, &fields, true).await;

        assert_eq!(done.location.as_deref(), Some("/ui/flags"), "{}", done.body);
        let page = ui.get("/ui/flags", &[&cookie]).await;
        contains(
            &page,
            &format!("{share}% <small>({taken} of 2 devices in)</small>"),
        );
    }
    let log = ui.log().await;
    let last = log.last().unwrap();
    assert_eq!(
        (&last["by"], &last["action"], &last["detail"]),
        (
            &json!("Ann"),
            &json!("set_setting"),
            &json!({"flag": "new-radio", "scope": "all", "value": "5%"})
        )
    );
}

#[tokio::test]
async fn a_group_is_set_to_a_percentage() {
    let ui = Ui::new().await;
    ui.fleet().await;
    let (_, cookie) = ui.signed_in("Ann", "iof-ops").await;
    // A percent sign typed in the box is taken as read.
    let fields = "change=percentage&percentage=+6%25&scope=group&target=lab";

    let review = change_radio(&ui, &cookie, fields, false).await;
    contains(&review, "Set new-radio to 6% for the group lab.");
    contains(
        &review,
        "It reaches 1 device: those in the group. In at 6%: 1 of them.",
    );
    change_radio(&ui, &cookie, fields, true).await;

    assert_eq!(
        ui.flag("new-radio").await["settings"]["groups"],
        json!({"lab": "6%"})
    );
    let page = ui.get("/ui/flags", &[&cookie]).await;
    contains(&page, "lab: 6% <small>(1 of 1 device in)</small>");
}

#[tokio::test]
async fn a_percentage_that_cannot_be_set_is_refused() {
    let ui = Ui::new().await;
    ui.fleet().await;
    let (_, cookie) = ui.signed_in("Ann", "iof-ops").await;

    for (fields, why) in [
        (
            "change=percentage&percentage=&scope=all",
            "give a percentage, a whole number from 0 to 100",
        ),
        (
            "change=percentage&percentage=101&scope=all",
            "give a percentage, a whole number from 0 to 100",
        ),
        (
            "change=percentage&percentage=2.5&scope=all",
            "give a percentage, a whole number from 0 to 100",
        ),
        (
            "change=percentage&percentage=5&scope=device&target=d1",
            "a percentage is for all devices or a group, not for one device",
        ),
    ] {
        let page = change_radio(&ui, &cookie, fields, true).await;
        assert_eq!(page.status, StatusCode::BAD_REQUEST, "{fields}");
        contains(&page, why);
    }

    // IOF-184: a person limited to groups can't set the percentage of all devices.
    let (_, viewer) = ui.signed_in("Val", "lab-team").await;
    let page = ui.get("/ui/flags", &[&viewer]).await;
    assert!(!page.body.contains("value=\"percentage\""), "{}", page.body);
    let (_, reader) = ui.signed_in("Vic", "iof-viewers").await;
    let page = ui.get("/ui/flags", &[&reader]).await;
    assert!(!page.body.contains("value=\"percentage\""), "{}", page.body);
    assert_eq!(
        ui.flag("new-radio").await["settings"]["all_devices"],
        Value::Null
    );
}

#[tokio::test]
async fn a_percentage_by_a_role_that_cannot_read_devices_is_confirmed_without_a_count() {
    let ui = Ui::new().await;
    ui.fleet().await;
    ui.api(
        Method::POST,
        "/v1/roles",
        Some(json!({"name": "killer", "permissions": ["flags.set-all"]})),
    )
    .await;
    let (_, cookie) = ui.signed_in("Kim", "killers").await;
    let page = ui.get("/ui/flags", &[&cookie]).await;
    let csrf = {
        let at = page.body.find("name=\"csrf\" value=\"").unwrap() + 19;
        page.body[at..at + 64].to_owned()
    };
    let fields = format!("csrf={csrf}&change=percentage&percentage=30&scope=all");

    let review = ui
        .browse(
            Method::POST,
            "/ui/flags/new-radio/change",
            &[&cookie],
            Some(&fields),
        )
        .await;
    contains(&review, "It reaches every device that has checked in.");
    assert!(!review.body.contains("In at"), "{}", review.body);
    ui.browse(
        Method::POST,
        "/ui/flags/new-radio/change",
        &[&cookie],
        Some(&format!("{fields}&confirmed=yes")),
    )
    .await;

    let page = ui.get("/ui/flags", &[&cookie]).await;
    contains(&page, "30%");
    assert!(!page.body.contains("devices in)"), "{}", page.body);
}

// Webhooks: IOF-216, IOF-220, IOF-240. See design/webhooks.md.

#[tokio::test]
async fn a_new_webhooks_secret_is_shown_once_on_the_page_that_registers_it() {
    let ui = Ui::new().await;
    let (_, cookie) = ui.signed_in("Ada", "iof-admins").await;

    let made = ui
        .post_change(
            &cookie,
            "action=webhook-new&url=https%3A%2F%2Fhooks.example%2Fa&event=flag.killed&confirmed=yes",
        )
        .await;
    let listed = ui.get("/ui/webhooks", &[&cookie]).await;

    assert_eq!(made.status, StatusCode::OK, "{}", made.body);
    assert_eq!(made.headers[header::CACHE_CONTROL], "no-store");
    contains(&made, "<code>whsec_");
    contains(&listed, "https://hooks.example/a");
    contains(&listed, "href=\"/ui/webhooks/1\"");
    assert!(!listed.body.contains("whsec_"), "{}", listed.body);
}

#[tokio::test]
async fn an_endpoints_page_shows_what_was_delivered_and_why_one_failed() {
    let ui = Ui::new().await;
    let (_, cookie) = ui.signed_in("Ada", "iof-admins").await;
    // Nothing listens on port 1.
    ui.webhook("https://127.0.0.1:1/hook").await;
    // A receiver that takes it. It is local, so http, as a server that allows it registers.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let receiver = format!("http://{}/up", listener.local_addr().unwrap());
    let routes = Router::new().route("/up", axum::routing::post(|| async {}));
    tokio::spawn(async move { axum::serve(listener, routes).await });
    let mut connection = ui.pool.acquire().await.unwrap();
    iof_server::webhooks::create(
        &mut connection,
        "default",
        &receiver,
        &["flag.created".to_owned()],
        iof_server::webhooks::Registration { allow_http: true },
        START,
    )
    .await
    .unwrap();
    drop(connection);
    ui.api(Method::POST, "/v1/flags", Some(json!({"name": "new-led"})))
        .await;
    let waiting = ui.get("/ui/webhooks/1", &[&cookie]).await;
    let config = iof_server::config::Webhooks {
        timeout: Duration::from_secs(5),
        attempts: 1,
        first_retry: Duration::from_secs(1),
        keep: Duration::from_secs(3600),
        allow_http: true,
    };
    let clock = ui.clock.clone();
    let dispatcher = iof_server::webhooks::delivery::Dispatcher::new(
        ui.pool.clone(),
        config,
        Arc::new(move || clock.load(Ordering::SeqCst)),
    )
    .unwrap();
    Arc::new(dispatcher).deliver_due().await;

    let failed = ui.get("/ui/webhooks/1", &[&cookie]).await;
    let delivered = ui.get("/ui/webhooks/2", &[&cookie]).await;
    let unknown = ui.get("/ui/webhooks/9", &[&cookie]).await;

    contains(&waiting, "flag.created");
    contains(&waiting, "<td>pending</td><td>0</td>");
    contains(&failed, "<td>failed</td><td>1</td>");
    contains(&failed, "cannot reach the receiver");
    contains(&delivered, "<td>delivered</td><td>1</td>");
    contains(&delivered, "<td>200</td>");
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    contains(&unknown, "no webhook has the ID 9");
}

#[tokio::test]
async fn only_an_admin_for_every_device_is_shown_webhooks() {
    let ui = Ui::new().await;
    ui.webhook("https://hooks.example/a").await;
    let (_, admin) = ui.signed_in("Ada", "iof-admins").await;
    let (_, operator) = ui.signed_in("Ola", "iof-ops").await;

    let shown = ui.get("/ui/flags", &[&admin]).await;
    let hidden = ui.get("/ui/flags", &[&operator]).await;
    let listed = ui.get("/ui/webhooks", &[&operator]).await;
    let deliveries = ui.get("/ui/webhooks/1", &[&operator]).await;

    contains(&shown, "href=\"/ui/webhooks\"");
    assert!(!hidden.body.contains("/ui/webhooks"), "{}", hidden.body);
    for page in [listed, deliveries] {
        assert_eq!(page.status, StatusCode::FORBIDDEN);
        contains(&page, "this needs the admin role");
        assert!(!page.body.contains("hooks.example"), "{}", page.body);
    }
}

#[tokio::test]
async fn with_webhooks_off_the_page_says_so_and_offers_only_removal() {
    let mut ui = Ui::new().await;
    ui.webhook("https://hooks.example/a").await;
    ui.webhooks_off = true;
    let (_, cookie) = ui.signed_in("Ada", "iof-admins").await;

    let page = ui.get("/ui/webhooks", &[&cookie]).await;

    contains(&page, "Webhooks are off on this server");
    contains(&page, "value=\"webhook-remove\"");
    assert!(!page.body.contains("webhook-new"), "{}", page.body);
    assert!(!page.body.contains("webhook-set"), "{}", page.body);
}

/// Registers a hook that denies every change, saying "<release> freeze".
async fn denying_hook(ui: &Ui) -> wiremock::MockServer {
    let server = wiremock::MockServer::start().await;
    wiremock::Mock::given(wiremock::matchers::method("POST"))
        .respond_with(
            wiremock::ResponseTemplate::new(200)
                .set_body_json(json!({"allow": false, "reason": "<release> freeze"})),
        )
        .mount(&server)
        .await;
    register_hook(ui, &server.uri(), 5000).await;
    server
}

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
async fn a_change_a_hook_denies_shows_the_reason_where_it_was_confirmed() {
    let ui = Ui::new().await;
    let (_, cookie) = ui.signed_in("Ada", "iof-admins").await;
    ui.api(Method::POST, "/v1/flags", Some(json!({"name": "new-led"})))
        .await;
    let _server = denying_hook(&ui).await;
    let csrf = ui.csrf(&cookie).await;

    let denied = ui
        .browse(
            Method::POST,
            "/ui/flags/new-led/change",
            &[&cookie],
            Some(&format!("csrf={csrf}&change=on&scope=all&confirmed=yes")),
        )
        .await;
    let log = ui.get("/ui/change-log", &[&cookie]).await;

    assert_eq!(denied.status, StatusCode::FORBIDDEN, "{}", denied.body);
    contains(&denied, "denied the change: &lt;release&gt; freeze");
    contains(&log, "deny_change");
    contains(&log, "&lt;release&gt; freeze");
}

#[tokio::test]
async fn a_new_hooks_secret_is_shown_once_and_the_form_chooses_no_timeout_or_rule() {
    let ui = Ui::new().await;
    let (_, cookie) = ui.signed_in("Ada", "iof-admins").await;

    let empty = ui.get("/ui/decision-hooks", &[&cookie]).await;
    let missing = ui
        .post_change(
            &cookie,
            "action=hook-new&url=https%3A%2F%2Fd.example&timeout_ms=&on_no_answer=",
        )
        .await;
    let made = ui
        .post_change(
            &cookie,
            "action=hook-new&url=https%3A%2F%2Fd.example&timeout_ms=250&on_no_answer=deny\
             &confirmed=yes",
        )
        .await;
    let listed = ui.get("/ui/decision-hooks", &[&cookie]).await;

    contains(&empty, "No decision hooks yet.");
    contains(&empty, "<option value=\"\" selected>");
    let ruleless = ui
        .post_change(
            &cookie,
            "action=hook-new&url=https%3A%2F%2Fd.example&timeout_ms=250&on_no_answer=\
             &confirmed=yes",
        )
        .await;
    assert_eq!(
        ruleless.status,
        StatusCode::BAD_REQUEST,
        "{}",
        ruleless.body
    );
    contains(&ruleless, "choose what to do when the hook does not answer");
    assert_eq!(missing.status, StatusCode::BAD_REQUEST, "{}", missing.body);
    contains(&missing, "give the timeout in whole milliseconds");
    contains(&made, "<code>whsec_");
    contains(&listed, "https://d.example");
    contains(&listed, "250 ms");
    assert!(!listed.body.contains("whsec_"), "{}", listed.body);
}

#[tokio::test]
async fn only_an_admin_for_every_device_is_shown_decision_hooks() {
    let ui = Ui::new().await;
    let _server = denying_hook(&ui).await;
    let (_, admin) = ui.signed_in("Ada", "iof-admins").await;
    let (_, operator) = ui.signed_in("Ola", "iof-ops").await;

    let shown = ui.get("/ui/flags", &[&admin]).await;
    let hidden = ui.get("/ui/flags", &[&operator]).await;
    let listed = ui.get("/ui/decision-hooks", &[&operator]).await;

    contains(&shown, "href=\"/ui/decision-hooks\"");
    assert!(!hidden.body.contains("decision-hooks"), "{}", hidden.body);
    assert_eq!(listed.status, StatusCode::FORBIDDEN);
    contains(&listed, "this needs the admin role");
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
        let csrf = ui.csrf(&cookie).await;
        let waiting = tokio::spawn({
            let (ui, cookie) = (ui.clone(), cookie.clone());
            async move {
                let form = format!("csrf={csrf}&change=on&scope=all&confirmed=yes");
                let page = "/ui/flags/new-led/change";
                ui.browse(Method::POST, page, &[&cookie], Some(&form)).await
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
            contains(&answered, "the session has ended; sign in again");
            assert_eq!(setting, &Value::Null);
        } else {
            assert_eq!(answered.status, StatusCode::SEE_OTHER, "{}", answered.body);
            assert_eq!(setting, "on");
        }
    }
}

// Custom fields: IOF-225, IOF-226, IOF-238, IOF-240. See design/fields.md.

impl Ui {
    /// The fleet, where "d1" has the device field "site" = "oslo" and `new-radio` the flag
    /// field "ticket", and the group "north" is defined by that site.
    async fn labelled(&self) {
        self.fleet().await;
        for (method, path, body) in [
            (
                Method::POST,
                "/v1/fields",
                json!({"on": "device", "name": "site"}),
            ),
            (
                Method::POST,
                "/v1/fields",
                json!({"on": "flag", "name": "ticket"}),
            ),
            (
                Method::PUT,
                "/v1/devices/d1/fields",
                json!({"fields": {"site": "<oslo>"}}),
            ),
            (
                Method::PUT,
                "/v1/flags/new-radio/fields",
                json!({"fields": {"ticket": "RF&12"}}),
            ),
            (Method::POST, "/v1/groups", json!({"name": "north"})),
            (
                Method::PUT,
                "/v1/groups/north/match",
                json!({"match": {"site": "<oslo>"}}),
            ),
        ] {
            self.api(method, path, Some(body)).await;
        }
    }
}

// Plugins (IOF-198, IOF-199, IOF-207, IOF-230). See design/ui.md.

impl Ui {
    /// Posts the install form of `/ui/plugins` with these fields and this file.
    async fn upload(&self, cookie: &str, fields: &[(&str, &str)], file: &[u8]) -> Page {
        self.upload_signed(cookie, fields, file, b"").await
    }

    /// As [`Ui::upload`], with this signature file; an input left alone sends none.
    async fn upload_signed(
        &self,
        cookie: &str,
        fields: &[(&str, &str)],
        file: &[u8],
        signature: &[u8],
    ) -> Page {
        const BOUNDARY: &str = "an-unlikely-boundary";
        let mut body = Vec::new();
        for (name, value) in fields {
            let part = format!(
                "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            );
            body.extend_from_slice(part.as_bytes());
        }
        let part = format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; \
             filename=\"plugin.wasm\"\r\n\r\n"
        );
        body.extend_from_slice(part.as_bytes());
        body.extend_from_slice(file);
        let part = format!(
            "\r\n--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"signature\"; \
             filename=\"plugin.wasm.minisig\"\r\n\r\n"
        );
        body.extend_from_slice(part.as_bytes());
        body.extend_from_slice(signature);
        body.extend_from_slice(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
        let request = Request::post("/ui/plugins")
            .header(header::COOKIE, cookie)
            .header(
                header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={BOUNDARY}"),
            )
            .body(Body::from(body))
            .unwrap();
        let response = self.router().oneshot(request).await.unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        Page {
            status,
            location: None,
            cookies: Vec::new(),
            headers,
            body: String::from_utf8(bytes.to_vec()).unwrap(),
        }
    }
}

#[tokio::test]
async fn each_page_shows_fields_and_matches_and_its_forms_start_with_them() {
    let ui = Ui::new().await;
    ui.labelled().await;
    let (_, cookie) = ui.signed_in("Ada", "iof-admins").await;

    let flags = ui.get("/ui/flags", &[&cookie]).await;
    let devices = ui.get("/ui/devices", &[&cookie]).await;
    let device = ui.get("/ui/devices/d1", &[&cookie]).await;
    let groups = ui.get("/ui/groups", &[&cookie]).await;
    let fields = ui.get("/ui/fields", &[&cookie]).await;

    contains(&flags, "ticket=RF&amp;12</small>");
    contains(&flags, ">\nticket=RF&amp;12</textarea>");
    contains(&devices, ">d1</a><br><small>site=&lt;oslo&gt;</small></td>");
    contains(
        &device,
        "<dt>Fields</dt><dd>site=&lt;oslo&gt; <small>from an operator, ",
    );
    contains(&device, ">\nsite=&lt;oslo&gt;</textarea>");
    contains(&groups, "match: site=&lt;oslo&gt;");
    contains(&groups, ">\nsite=&lt;oslo&gt;</textarea>");
    contains(&fields, "<td>device</td><td>site</td>");
    contains(&fields, "<td>flag</td><td>ticket</td>");
    // A group defined by fields is offered no list of devices, and one that lists devices
    // no match.
    let offered = |action: &str| -> Vec<String> {
        forms(&groups.body)
            .into_iter()
            .filter(|form| {
                form.controls
                    .iter()
                    .any(|(_, value, _)| value.as_deref() == Some(action))
            })
            .flat_map(|form| form.controls)
            .filter(|(name, ..)| name == "group")
            .filter_map(|(_, value, _)| value)
            .collect()
    };
    assert_eq!(offered("group-devices"), ["lab"]);
    assert_eq!(offered("group-match"), ["north"]);
}

#[tokio::test]
async fn a_reported_field_is_marked_shown_with_its_source_and_left_out_of_the_form() {
    let ui = Ui::new().await;
    ui.labelled().await;
    ui.api(
        Method::POST,
        "/v1/fields",
        Some(json!({"on": "device", "name": "channel", "reported": true})),
    )
    .await;
    let mut connection = ui.pool.acquire().await.unwrap();
    sqlx::query(
        "INSERT INTO device_fields (project, device_id, name, value, set_at) \
         VALUES ('default', 'd1', 'channel', 'beta', 0)",
    )
    .execute(&mut *connection)
    .await
    .unwrap();
    drop(connection);
    let (_, cookie) = ui.signed_in("Ada", "iof-admins").await;

    let device = ui.get("/ui/devices/d1", &[&cookie]).await;
    let fields = ui.get("/ui/fields", &[&cookie]).await;

    contains(
        &device,
        "channel=beta <small>from the device, 1970-01-01 00:00:00 UTC</small>",
    );
    contains(&device, "site=&lt;oslo&gt; <small>from an operator, ");
    contains(&device, ">\nsite=&lt;oslo&gt;</textarea>");
    contains(
        &fields,
        "<td>device</td><td>channel <small>reported by devices</small></td>",
    );
    ui.confirm(
        &cookie,
        "action=field-new&on=device&name=tier&reported=yes",
        "Define the device field tier, which devices report.",
    )
    .await;
}

#[tokio::test]
async fn a_viewer_and_a_limited_person_are_offered_no_change_to_fields() {
    let ui = Ui::new().await;
    ui.labelled().await;
    let (_, viewer) = ui.signed_in("Vic", "iof-viewers").await;
    let (_, limited) = ui.signed_in("Lee", "lab-team").await;
    let (_, operator) = ui.signed_in("Ann", "iof-ops").await;

    let seen = ui.get("/ui/fields", &[&viewer]).await;
    let refused = ui.get("/ui/fields", &[&limited]).await;
    let operated = ui.get("/ui/fields", &[&operator]).await;
    let device = ui.get("/ui/devices/d1", &[&limited]).await;

    contains(&seen, "<td>device</td><td>site</td>");
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    contains(&refused, "this needs a role not limited to groups");
    assert!(
        !operated.body.contains("value=\"field-"),
        "{}",
        operated.body
    );
    contains(&device, "<dt>Fields</dt>");
    assert!(
        !device.body.contains("value=\"device-fields\""),
        "{}",
        device.body
    );
}

#[tokio::test]
async fn a_field_change_says_what_it_does_and_a_line_that_is_not_a_field_is_refused() {
    let ui = Ui::new().await;
    ui.labelled().await;
    let (_, cookie) = ui.signed_in("Ada", "iof-admins").await;

    for (fields, words) in [
        (
            "action=field-new&on=device&name=tier",
            "Define the device field tier.",
        ),
        (
            "action=device-fields&device=d1&fields=",
            "Set the fields of the device d1 to: none.",
        ),
        (
            "action=flag-fields&flag=new-radio&fields=ticket%3D1",
            "Set the fields of the flag new-radio to: ticket=1.",
        ),
        (
            "action=group-match&group=north&match=site%3Dbergen",
            "Define the group north by: site=bergen.",
        ),
        (
            "action=group-match&group=north&match=",
            "Remove the match of the group north. It then has no devices.",
        ),
        (
            "action=field-remove&on=flag&name=ticket",
            "Remove the flag field ticket, with its value on every flag that has one.",
        ),
    ] {
        ui.confirm(&cookie, fields, words).await;
    }
    for (fields, why) in [
        (
            "action=device-fields&device=d1&fields=site",
            "&quot;site&quot; is not name=value",
        ),
        (
            "action=group-match&group=north&match=site",
            "&quot;site&quot; is not a condition",
        ),
    ] {
        let page = ui.post_change(&cookie, fields).await;
        assert_eq!(page.status, StatusCode::BAD_REQUEST, "{fields}");
        contains(&page, why);
    }
}

#[tokio::test]
async fn a_role_that_cannot_read_devices_still_sets_fields_and_matches_by_name() {
    let ui = Ui::new().await;
    ui.labelled().await;
    ui.api(
        Method::POST,
        "/v1/roles",
        Some(json!({"name": "killer", "permissions": ["groups.manage"]})),
    )
    .await;
    let (_, cookie) = ui.signed_in("Kim", "killers").await;

    let groups = ui.get("/ui/groups", &[&cookie]).await;
    let devices = ui.get("/ui/devices", &[&cookie]).await;

    contains(&groups, "value=\"group-match\"");
    contains(&devices, "value=\"device-fields\"");
    assert!(!devices.body.contains("<table"), "{}", devices.body);
}

/// IOF-256 to IOF-258: conditions are typed one a line, read back that way, and any of
/// them may be enough; a field is marked as a version when it is made.
#[tokio::test]
async fn the_pages_take_conditions_and_a_version_field_and_show_them_back() {
    let ui = Ui::new().await;
    ui.labelled().await;
    let (_, cookie) = ui.signed_in("Ada", "iof-admins").await;

    let defined = ui
        .confirm(
            &cookie,
            "action=field-new&on=device&name=modem&version=yes",
            "Define the device field modem, which holds a version.",
        )
        .await;
    assert_eq!(defined, "/ui/fields");
    let fields = ui.get("/ui/fields", &[&cookie]).await;
    contains(
        &fields,
        "<td>device</td><td>modem <small>version</small></td>",
    );
    contains(&fields, "<td>device</td><td>site</td>");
    ui.confirm(
        &cookie,
        "action=field-new&on=device&name=boot&version=yes&reported=yes",
        "Define the device field boot, which holds a version devices report.",
    )
    .await;

    ui.confirm(
        &cookie,
        "action=group-match&group=north&combine=any&match=site+not+in+oslo,bergen%0D%0Amodem%3E%3D2.0.0",
        "Define the group north by: site not in oslo,bergen; modem&gt;=2.0.0. It holds the \
         devices that meet any of these",
    )
    .await;

    let groups = ui.get("/ui/groups", &[&cookie]).await;
    contains(
        &groups,
        "match any: site not in oslo,bergen; modem&gt;=2.0.0",
    );
    contains(
        &groups,
        ">\nsite not in oslo,bergen\nmodem&gt;=2.0.0</textarea>",
    );
    contains(&groups, "<option value=\"any\" selected>");
}

/// The fields of the confirmation a review page offers.
fn confirmation(review: &Page) -> Vec<(String, String)> {
    forms(&review.body)
        .into_iter()
        .find(|form| form.action == "/ui/change")
        .unwrap_or_else(|| panic!("no confirmation on {}", review.body))
        .controls
        .into_iter()
        .filter_map(|(name, value, _)| Some((name, value?)))
        .collect()
}

#[tokio::test]
async fn a_plugin_is_installed_from_its_file_after_a_review() {
    let ui = Ui::new().await;
    let (ada, cookie) = ui.signed_in("Ada", "iof-admins").await;
    ui.install_admin(ada).await;
    let page = ui.get("/ui/plugins", &[&cookie]).await;
    contains(&page, "No plugins yet.");
    contains(&page, "enctype=\"multipart/form-data\"");
    let csrf = ui.csrf(&cookie).await;
    let fields = |csrf: &'_ str| {
        [
            ("csrf", csrf.to_owned()),
            ("name", "watch".to_owned()),
            ("memory_bytes", "33554432".to_owned()),
            ("call_timeout_ms", "60000".to_owned()),
        ]
    };
    let borrowed =
        |fields: &'_ [(&'static str, String)]| -> Vec<(&'static str, String)> { fields.to_vec() };
    let good = borrowed(&fields(&csrf));
    let good: Vec<(&str, &str)> = good.iter().map(|(n, v)| (*n, v.as_str())).collect();
    let example = support::component("example");

    let forged: Vec<(&str, &str)> = good
        .iter()
        .map(|&(name, value)| (name, if name == "csrf" { "no" } else { value }))
        .collect();
    let refused = ui.upload(&cookie, &forged, &example).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    let empty = ui.upload(&cookie, &good, b"").await;
    assert_eq!(empty.status, StatusCode::BAD_REQUEST);
    contains(&empty, "choose the plugin&#39;s file");
    let not_a_number: Vec<(&str, &str)> = good
        .iter()
        .map(|&(name, value)| {
            (
                name,
                if name == "memory_bytes" {
                    "lots"
                } else {
                    value
                },
            )
        })
        .collect();
    let refused = ui.upload(&cookie, &not_a_number, &example).await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST);
    contains(
        &refused,
        "give the memory limit in whole bytes, or leave it empty",
    );
    // With no limit given, it is held to what the plugin declares.
    let no_limits: Vec<(&str, &str)> = good
        .iter()
        .copied()
        .filter(|(name, _)| !name.ends_with("_bytes") && !name.ends_with("_ms"))
        .collect();
    let declared = ui.upload(&cookie, &no_limits, &example).await;
    assert_eq!(declared.status, StatusCode::OK, "{}", declared.body);
    contains(
        &declared,
        "Install the plugin under the name watch, held to the memory it declares and the time it declares",
    );

    let review = ui.upload(&cookie, &good, &example).await;
    assert_eq!(review.status, StatusCode::OK, "{}", review.body);
    contains(
        &review,
        "Install the plugin under the name watch, held to 33554432 bytes of memory and 60000 ms for each call",
    );
    let listed = ui.get("/ui/plugins", &[&cookie]).await;
    contains(&listed, "No plugins yet.");

    let done = ui.post(&cookie, "/ui/change", &confirmation(&review)).await;
    assert_eq!(done.status, StatusCode::SEE_OTHER, "{}", done.body);
    assert_eq!(done.location.as_deref(), Some("/ui/plugins/watch"));
    let listed = ui.get("/ui/plugins", &[&cookie]).await;
    contains(&listed, "<a href=\"/ui/plugins/watch\">watch</a>");
    contains(&listed, "<td>off</td>");
    // A file install has nothing to update from, and the limits form shows what was given,
    // a limit given as what is declared too.
    let watch = ui.get("/ui/plugins/watch", &[&cookie]).await;
    assert!(!watch.body.contains("plugin-update"), "{}", watch.body);
    contains(&watch, "value=\"33554432\"");
    let done = ui
        .post_change(
            &cookie,
            "action=plugin-limits&name=watch&memory_bytes=67108864&call_timeout_ms=&confirmed=yes",
        )
        .await;
    assert_eq!(done.status, StatusCode::SEE_OTHER, "{}", done.body);
    let watch = ui.get("/ui/plugins/watch", &[&cookie]).await;
    contains(&watch, "asks for 64 MiB");
    contains(&watch, "value=\"67108864\"");
}

#[tokio::test]
async fn publishers_are_trusted_by_fingerprint_and_a_plugin_installs_from_a_url() {
    let published = source::Source::start();
    let acme = source::Publisher::new();
    let probe = support::component("probe");
    let signature = acme.sign(&probe, "probe", "1.0.0");
    let url = published.publish("/probe.wasm", &probe, &signature);
    let mut ui = Ui::new().await;
    ui.root = Some(published.root.clone());
    let (ada, cookie) = ui.signed_in("Ada", "iof-admins").await;
    ui.install_admin(ada).await;
    let csrf = ui.csrf(&cookie).await;
    let page = ui.get("/ui/plugins", &[&cookie]).await;
    contains(&page, "No publisher is trusted yet.");

    // The confirmation shows the key's fingerprint.
    let review = ui
        .post(
            &cookie,
            "/ui/change",
            &[
                ("csrf".to_owned(), csrf.clone()),
                ("action".to_owned(), "publisher-add".to_owned()),
                ("name".to_owned(), "acme".to_owned()),
                ("key".to_owned(), acme.key.clone()),
            ],
        )
        .await;
    contains(&review, &acme.fingerprint);
    let done = ui.post(&cookie, "/ui/change", &confirmation(&review)).await;
    assert_eq!(done.status, StatusCode::SEE_OTHER, "{}", done.body);
    contains(&ui.get("/ui/plugins", &[&cookie]).await, &acme.fingerprint);

    let fields = [("csrf", csrf.as_str()), ("source", url.as_str())];
    let review = ui.upload(&cookie, &fields, b"").await;
    assert_eq!(review.status, StatusCode::OK, "{}", review.body);
    contains(
        &review,
        &format!("Install the plugin under the name it declares from {url}, with"),
    );
    assert!(
        published.asked().is_empty(),
        "nothing is asked before Confirm"
    );
    let done = ui.post(&cookie, "/ui/change", &confirmation(&review)).await;
    assert_eq!(done.status, StatusCode::SEE_OTHER, "{}", done.body);
    let shown = ui.get("/ui/plugins/probe", &[&cookie]).await;
    contains(
        &shown,
        &format!("Installed from {url}; signed by acme, version 1.0.0"),
    );
    assert!(!shown.body.contains("plugin-update"), "{}", shown.body);

    // A signature file goes with a component file, and one given is checked.
    let fields = [("csrf", csrf.as_str()), ("name", "again")];
    let review = ui
        .upload_signed(&cookie, &fields, &probe, signature.as_bytes())
        .await;
    // A browser sends a field's lines ending with two characters.
    let confirmed: Vec<(String, String)> = confirmation(&review)
        .into_iter()
        .map(|(name, value)| (name, value.replace('\n', "\r\n")))
        .collect();
    let done = ui.post(&cookie, "/ui/change", &confirmed).await;
    assert_eq!(done.status, StatusCode::SEE_OTHER, "{}", done.body);
    let listed = ui.get("/ui/plugins", &[&cookie]).await;
    contains(&listed, "<td>signed by acme, version 1.0.0</td>");

    let fields = [("csrf", csrf.as_str()), ("name", "plain")];
    let review = ui.upload(&cookie, &fields, &probe).await;
    ui.post(&cookie, "/ui/change", &confirmation(&review)).await;
    contains(
        &ui.get("/ui/plugins/plain", &[&cookie]).await,
        "Installed from a file; unsigned.",
    );

    for (fields, signature, file, words) in [
        (
            vec![("csrf", csrf.as_str()), ("source", url.as_str())],
            "",
            probe.as_slice(),
            "give the plugin&#39;s file or its URL, not both",
        ),
        (
            vec![("csrf", csrf.as_str()), ("source", url.as_str())],
            "x",
            b"".as_slice(),
            "a signature file goes with a component file",
        ),
    ] {
        let refused = ui
            .upload_signed(&cookie, &fields, file, signature.as_bytes())
            .await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST);
        contains(&refused, words);
    }
    let bad = ui
        .post_change(&cookie, "action=publisher-add&name=x&key=nonsense")
        .await;
    contains(&bad, "second line of the publisher&#39;s minisign.pub");

    let removed = ui
        .post_change(&cookie, "action=publisher-remove&name=acme&confirmed=yes")
        .await;
    assert_eq!(removed.status, StatusCode::OK, "{}", removed.body);
    contains(&removed, "still installed: again, probe.");
    contains(
        &ui.get("/ui/plugins/probe", &[&cookie]).await,
        "whose key is no longer trusted",
    );
}

#[tokio::test]
async fn a_plugin_installed_from_a_release_is_updated_with_its_button() {
    let published = source::Source::start();
    let releases = forge::FakeForge::new();
    let acme = source::Publisher::new();
    let probe = support::component("probe");
    let release = |version: &str| {
        releases.release(
            &published,
            "acme/watch",
            version,
            &[forge::Published {
                plugin: "probe",
                component: &probe,
                signature: acme.sign(&probe, "probe", version),
            }],
        );
    };
    release("1.0.0");
    let mut ui = Ui::new().await;
    ui.root = Some(published.root.clone());
    ui.forge = Some(releases.clone());
    ui.publisher("acme", &acme.key, &acme.fingerprint).await;
    let (ada, cookie) = ui.signed_in("Ada", "iof-admins").await;
    ui.install_admin(ada).await;
    let csrf = ui.csrf(&cookie).await;
    let fields = [
        ("csrf", csrf.as_str()),
        ("source", "github:acme/watch@1.0.0"),
    ];
    let review = ui.upload(&cookie, &fields, b"").await;
    ui.post(&cookie, "/ui/change", &confirmation(&review)).await;
    release("1.1.0");
    let shown = ui.get("/ui/plugins/probe", &[&cookie]).await;
    contains(&shown, "value=\"plugin-update\"");

    let review = ui
        .post_change(&cookie, "action=plugin-update&name=probe&publisher=")
        .await;
    contains(
        &review,
        "Update the plugin probe to the newest release of its repository, signed by the same \
         publisher.",
    );
    let done = ui
        .post_change(&cookie, "action=plugin-update&name=probe&confirmed=yes")
        .await;

    assert_eq!(done.status, StatusCode::SEE_OTHER, "{}", done.body);
    contains(
        &ui.get("/ui/plugins/probe", &[&cookie]).await,
        "Installed from github:acme/watch@1.1.0; signed by acme, version 1.1.0",
    );
    let named = ui
        .post_change(&cookie, "action=plugin-update&name=probe&publisher=abcd")
        .await;
    contains(&named, "signed by the publisher with the fingerprint abcd.");
}

#[tokio::test]
async fn a_plugin_page_shows_its_state_status_and_settings() {
    let ui = Ui::new().await;
    ui.plugin("watch").await;
    let (ada, cookie) = ui.signed_in("Ada", "iof-admins").await;
    ui.install_admin(ada).await;
    let page = ui.get("/ui/plugins/watch", &[&cookie]).await;
    contains(&page, "State: <strong>off</strong>");
    contains(&page, "It says nothing yet.");
    contains(&page, "<strong>freeze</strong>");
    contains(&page, "Turn on");

    for fields in [
        "action=plugin-enable&name=watch&enabled=yes&confirmed=yes",
        "action=plugin-settings&name=watch&setting%3Agroup=beta&setting%3Afreeze=&confirmed=yes",
    ] {
        let done = ui.post_change(&cookie, fields).await;
        assert_eq!(done.status, StatusCode::SEE_OTHER, "{}", done.body);
    }
    let options = iof_server::plugins::Options::default();
    iof_server::plugins::Plugins::new(ui.pool.clone(), Arc::new(|| START), options)
        .run_due()
        .await;

    let page = ui.get("/ui/plugins/watch", &[&cookie]).await;
    contains(&page, "State: <strong>running</strong>");
    contains(&page, "<th>events</th><td><pre>0</pre></td>");
    contains(&page, "beta</textarea>");
    contains(&page, "Turn off");

    // Why it failed is shown, with a way to run it again.
    sqlx::query("UPDATE plugins SET failure = 'it <trapped>', failed_at = $1")
        .bind(START)
        .execute(&ui.pool)
        .await
        .unwrap();
    let page = ui.get("/ui/plugins/watch", &[&cookie]).await;
    contains(&page, "State: <strong>failed</strong>");
    contains(&page, "it &lt;trapped&gt;");
    contains(&page, "Run it again");

    let missing = ui.get("/ui/plugins/nope", &[&cookie]).await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_plugin_pages_are_for_install_admins() {
    let ui = Ui::new().await;
    ui.plugin("watch").await;
    let (_, cookie) = ui.signed_in("Ada", "iof-admins").await;
    for path in ["/ui/plugins", "/ui/plugins/watch"] {
        let refused = ui.get(path, &[&cookie]).await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN, "{path}");
        contains(&refused, "this needs an install admin");
        assert!(!refused.body.contains("href=\"/ui/plugins\""), "{path}");
    }
}

// Rollout schedules: IOF-210, IOF-213, IOF-230, IOF-236.

#[tokio::test]
async fn nothing_of_schedules_is_offered_until_the_plugin_is_on_in_the_project() {
    let ui = Ui::new().await;
    ui.fleet().await;
    let (_, cookie) = ui.signed_in("Ada", "iof-admins").await;

    let flags = ui.get("/ui/flags", &[&cookie]).await;
    let page = ui.get("/ui/schedules", &[&cookie]).await;

    assert!(!flags.body.contains("/ui/schedules"), "{}", flags.body);
    assert_eq!(page.status, StatusCode::NOT_FOUND);
    ui.schedules_on().await;
    let flags = ui.get("/ui/flags", &[&cookie]).await;
    contains(&flags, "href=\"/ui/schedules\"");
}

#[tokio::test]
async fn a_schedule_is_started_paused_resumed_and_stopped_from_its_page() {
    let ui = Ui::new().await;
    ui.fleet().await;
    ui.schedules_on().await;
    let (_, cookie) = ui.signed_in("Ada", "iof-admins").await;
    let empty = ui.get("/ui/schedules", &[&cookie]).await;
    contains(&empty, "No schedules yet.");

    let start = "action=schedule-start&flag=new-radio&group=&steps=10+60%0A50%25%3A3600\
                 &confirmed_percent=90&revert_limit=2";
    let to = ui
        .confirm(
            &cookie,
            start,
            "Give the flag new-radio for all devices a schedule of 2 steps.",
        )
        .await;
    assert_eq!(to, "/ui/schedules");
    let started = ui.get("/ui/schedules", &[&cookie]).await;
    contains(
        &started,
        "<td>new-radio for all devices</td><td>running</td>",
    );
    contains(&started, "step 1 of 2, at 10%");
    contains(&started, "10% then 60 s; 50% then 3600 s");
    contains(&started, "90%, revert limit 2");
    let flags = ui.api(Method::GET, "/v1/flags", None).await;
    let radio = flags["flags"]
        .as_array()
        .unwrap()
        .iter()
        .find(|flag| flag["name"] == "new-radio")
        .unwrap()
        .clone();
    assert_eq!(radio["settings"]["all_devices"], "10%");

    let each = [
        (
            "pause",
            "Pause the schedule of the flag new-radio for all devices.",
            "paused by Ada",
        ),
        (
            "resume",
            "Resume the schedule of the flag new-radio for all devices",
            "resumed by Ada",
        ),
        (
            "stop",
            "Stop the schedule of the flag new-radio for all devices for good.",
            "stopped by Ada",
        ),
    ];
    for (verb, words, shown) in each {
        let fields = format!("action=schedule-{verb}&flag=new-radio&group=");
        ui.confirm(&cookie, &fields, words).await;
        let page = ui.get("/ui/schedules", &[&cookie]).await;
        if verb != "resume" {
            contains(&page, shown);
        }
    }
    let stopped = ui.get("/ui/schedules", &[&cookie]).await;
    contains(&stopped, "<td>stopped</td>");
    assert!(
        !stopped.body.contains("value=\"schedule-pause\""),
        "{}",
        stopped.body
    );
    let log = ui.log().await;
    let acted: Vec<&str> = log
        .iter()
        .filter(|entry| entry["action"] == "plugin_action")
        .map(|entry| entry["detail"]["action"].as_str().unwrap())
        .collect();
    assert_eq!(acted, ["start", "pause", "resume", "stop"]);
}

#[tokio::test]
async fn a_schedule_form_that_leaves_out_what_has_no_default_is_refused() {
    let ui = Ui::new().await;
    ui.fleet().await;
    ui.schedules_on().await;
    let (_, cookie) = ui.signed_in("Ada", "iof-admins").await;

    for (fields, why) in [
        (
            "flag=new-radio&steps=10+60&confirmed_percent=",
            "give the share",
        ),
        (
            "flag=new-radio&steps=10+60&confirmed_percent=101",
            "give the share",
        ),
        (
            "flag=new-radio&steps=ten&confirmed_percent=90",
            "is not a percent",
        ),
        (
            "flag=new-radio&steps=101+5&confirmed_percent=90",
            "0 to 100",
        ),
        (
            "flag=new-radio&steps=10+60&confirmed_percent=90&revert_limit=x",
            "revert limit",
        ),
        ("flag=&steps=10+60&confirmed_percent=90", "name the flag"),
    ] {
        let page = ui
            .post_change(&cookie, &format!("action=schedule-start&{fields}"))
            .await;
        assert_eq!(page.status, StatusCode::BAD_REQUEST, "{fields}");
        contains(&page, why);
    }
    let none = ui.get("/ui/schedules", &[&cookie]).await;
    contains(&none, "No schedules yet.");
}

#[tokio::test]
async fn a_person_who_may_not_set_flags_sees_the_schedules_and_no_form() {
    let ui = Ui::new().await;
    ui.fleet().await;
    ui.schedules().await;
    let (_, viewer) = ui.signed_in("Vic", "iof-viewers").await;

    let page = ui.get("/ui/schedules", &[&viewer]).await;

    assert_eq!(page.status, StatusCode::OK);
    contains(&page, "<td>new-radio for all devices</td><td>running</td>");
    for form in forms(&page.body) {
        assert!(["/sign-out", "/ui/theme"].contains(&form.action.as_str()));
    }
}

#[tokio::test]
async fn a_change_by_a_person_in_the_web_ui_pauses_a_schedule_until_a_resume() {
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

    let done = change_radio(&ui, &cookie, "change=off&scope=all&target=", true).await;
    assert_eq!(done.location.as_deref(), Some("/ui/flags"), "{}", done.body);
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

// Lifecycle states and the stale report: IOF-264 to IOF-267, IOF-295.

#[tokio::test]
async fn a_flag_is_moved_and_retired_from_the_flags_page_once_confirmed() {
    let ui = Ui::new().await;
    ui.fleet().await;
    let (_, cookie) = ui.signed_in("Ann", "iof-ops").await;
    let csrf = ui.csrf(&cookie).await;
    let post = async |change: &str| {
        ui.browse(
            Method::POST,
            "/ui/flags/new-radio/change",
            &[&cookie],
            Some(&format!("csrf={csrf}&{change}")),
        )
        .await
    };

    let review = post("change=state&state=made_default").await;
    assert!(
        review
            .body
            .contains("Move new-radio to made default. No device runs anything different."),
        "{}",
        review.body
    );
    assert_eq!(ui.flag("new-radio").await["state"], "active");
    post("change=state&state=made_default&confirmed=yes").await;
    assert_eq!(ui.flag("new-radio").await["state"], "made_default");
    let page = ui.get("/ui/flags", &[&cookie]).await;
    assert!(page.body.contains("made default</span>"), "{}", page.body);

    // Both devices declare it, so it takes force.
    let refused = post("change=retire&confirmed=yes").await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    assert!(
        refused.body.contains("2 devices still report declaring"),
        "{}",
        refused.body
    );
    let review = post("change=retire&force=on").await;
    assert!(
        review.body.contains(
            "Retire new-radio for good: it is off on every device and its name is never used \
             again. Devices that still declare it turn it off."
        ),
        "{}",
        review.body
    );
    post("change=retire&force=on&confirmed=yes").await;
    assert_eq!(ui.flag("new-radio").await["state"], "retired");

    // Only dark-mode still offers a change of state or a setting.
    let page = ui.get("/ui/flags", &[&cookie]).await;
    assert_eq!(
        page.body.matches("aria-label=\"Lifecycle state\"").count(),
        1
    );
    assert_eq!(page.body.matches("aria-label=\"Setting\"").count(), 1);
}

#[tokio::test]
async fn the_stale_page_reports_by_the_definition_typed_into_it() {
    let ui = Ui::new().await;
    ui.fleet().await;
    let (_, cookie) = ui.signed_in("Ann", "iof-ops").await;

    let plain = ui.get("/ui/stale", &[&cookie]).await;
    // Every box the form posts, the empty ones included.
    let defined = ui
        .get(
            "/ui/stale?active_days=0&made_default_days=&on_at_least=&not_declared_from=",
            &[&cookie],
        )
        .await;
    let bad = ui.get("/ui/stale?on_at_least=200", &[&cookie]).await;

    assert!(plain.body.contains("0% (0 of 2)"), "{}", plain.body);
    assert!(plain.body.contains("1.2.0 (2)"));
    assert!(!plain.body.contains("badge warn"));
    assert_eq!(
        defined
            .body
            .matches("<span class=\"badge warn\">days active</span>")
            .count(),
        2,
        "{}",
        defined.body
    );
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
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
        Some(json!({"name": "killer", "permissions": ["flags.kill"]})),
    )
    .await;
    let (_, cookie) = ui.signed_in("Kim", "killers").await;

    let killed = ui
        .app_change(&cookie, Method::PUT, "/api/v1/flags/new-radio/kill", None)
        .await;
    let made = ui
        .app_change(
            &cookie,
            Method::POST,
            "/api/v1/flags",
            Some(json!({"name": "new-led"})),
        )
        .await;

    assert_eq!(killed.status, StatusCode::NO_CONTENT, "{}", killed.body);
    refused_needing(&made, "flags.create");
    assert_eq!(ui.flag("new-radio").await["killed"]["by"], "Kim");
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
        .app_change(&cookie, Method::PUT, "/api/v1/flags/new-led/kill", None)
        .await;
    let other = ui
        .app_change(&cookie, Method::PUT, "/api/v1/flags/new-radio/kill", None)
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
        json!({"error": "\"nope\" is not a semantic version"})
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
