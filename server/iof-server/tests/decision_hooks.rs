//! Decision hooks: the services IoF asks before a change that can turn a flag on takes
//! effect (IOF-221 to IOF-224, IOF-240). See `design/decision-hooks.md`. The services
//! listen on a local port.

use iof_server_test_support::database as test_database;

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tower::ServiceExt;
use wiremock::{Mock, MockServer, ResponseTemplate, matchers};

use iof_server::decision_hooks::Settings;
use iof_server::keys;
use iof_server::webhooks::delivery::sign;
use iof_server::{api, database, projects};

/// The clock's reading in every test, in Unix milliseconds.
const NOW: i64 = 1_764_633_600_000;

/// A server whose hooks may be `http`, with no wait between attempts.
struct Install {
    dir: Arc<tempfile::TempDir>,
    router: Router,
    root: String,
}

fn settings() -> Settings {
    Settings {
        allow_http: true,
        request_timeout: None,
        first_wait: Duration::ZERO,
    }
}

impl Install {
    async fn new() -> Self {
        Self::with(settings()).await
    }

    async fn with(settings: Settings) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = test_database::database(dir.path());
        database::migrate(&path).await.unwrap();
        let pool = database::pool(&path).await.unwrap();
        let mut connection = pool.acquire().await.unwrap();
        let (_, root) = keys::create_install_admin(&mut connection, "root", "test", 1)
            .await
            .unwrap();
        projects::create(&mut connection, "lab", 1).await.unwrap();
        drop(connection);
        let clock: api::Clock = Arc::new(|| NOW);
        let router = api::router_deciding(pool, false, clock, Vec::new(), settings);
        Self {
            dir: Arc::new(dir),
            router,
            root,
        }
    }

    /// The same data served with other settings, as after a restart.
    async fn again(&self, settings: Settings) -> Self {
        let pool = database::pool(test_database::database(self.dir.path()))
            .await
            .unwrap();
        let clock: api::Clock = Arc::new(|| NOW);
        Self {
            dir: self.dir.clone(),
            router: api::router_deciding(pool, false, clock, Vec::new(), settings),
            root: self.root.clone(),
        }
    }

    /// Calls the operator API with `token` in `project`.
    async fn call(
        &self,
        token: &str,
        project: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {token}"))
            .header("IoF-Project", project)
            .header("content-type", "application/json");
        let body = body.map_or(Body::empty(), |body| Body::from(body.to_string()));
        let response = self
            .router
            .clone()
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    /// As the install admin in the default project.
    async fn send(&self, method: Method, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        self.call(&self.root, "default", method, path, body).await
    }

    async fn ok(&self, method: Method, path: &str, body: Option<Value>) -> Value {
        let (status, answer) = self.send(method.clone(), path, body).await;
        assert!(status.is_success(), "{method} {path}: {status} {answer}");
        answer
    }

    /// Registers a hook and returns its ID and secret.
    async fn hook(&self, url: &str, timeout_ms: u64, on_no_answer: &str) -> (i64, String) {
        let body = json!({"url": url, "timeout_ms": timeout_ms, "on_no_answer": on_no_answer});
        let made = self
            .ok(Method::POST, "/v1/decision-hooks", Some(body))
            .await;
        (
            made["id"].as_i64().unwrap(),
            made["secret"].as_str().unwrap().to_owned(),
        )
    }

    async fn flag(&self, name: &str) {
        self.ok(Method::POST, "/v1/flags", Some(json!({"name": name})))
            .await;
    }

    /// Sets `radio` at `target`, such as `all` or `groups/beta`.
    async fn set(&self, target: &str, value: &str) -> (StatusCode, Value) {
        let path = format!("/v1/flags/radio/settings/{target}");
        self.send(Method::PUT, &path, Some(json!({"value": value})))
            .await
    }

    async fn radio(&self) -> Value {
        self.ok(Method::GET, "/v1/flags", None).await["flags"][0].clone()
    }

    /// The change log's entries as action and detail.
    async fn log(&self) -> Vec<(String, Value)> {
        self.ok(Method::GET, "/v1/change-log", None).await["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| {
                (
                    entry["action"].as_str().unwrap().to_owned(),
                    entry["detail"].clone(),
                )
            })
            .collect()
    }
}

/// A service that answers every question with `status` and `body`.
async fn service(status: u16, body: Value) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(matchers::method("POST"))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(&server)
        .await;
    server
}

async fn allowing() -> MockServer {
    service(200, json!({"allow": true})).await
}

async fn denying() -> MockServer {
    service(200, json!({"allow": false, "reason": "release freeze"})).await
}

/// The bodies a service was sent.
async fn asked(server: &MockServer) -> Vec<Value> {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|request| serde_json::from_slice(&request.body).unwrap())
        .collect()
}

/// A URL whose connections are accepted and never answered.
async fn silent() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let mut held = Vec::new();
        loop {
            held.push(listener.accept().await.unwrap());
        }
    });
    url
}

/// A URL nothing listens on.
fn unreachable() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    format!("http://{}", listener.local_addr().unwrap())
}

#[tokio::test]
async fn a_hook_that_allows_lets_the_change_take_effect() {
    let install = Install::new().await;
    install.flag("radio").await;
    let server = allowing().await;
    install.hook(&server.uri(), 5000, "deny").await;

    let (status, _) = install.set("all", "on").await;

    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(install.radio().await["settings"]["all_devices"], "on");
    let asked = asked(&server).await;
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0]["type"], "flag.setting_set");
    assert_eq!(asked[0]["project"], "default");
    assert_eq!(asked[0]["created_at"], NOW);
    assert_eq!(
        asked[0]["data"],
        json!({"flag": "radio", "scope": "all", "value": "on", "by": "root", "by_kind": "key"})
    );
}

#[tokio::test]
async fn a_denial_refuses_the_change_and_shows_and_records_the_reason() {
    let install = Install::new().await;
    install.flag("radio").await;
    let server = denying().await;
    let (id, _) = install
        .hook(
            &format!("{}/decide?token=s3cret", server.uri()),
            5000,
            "allow",
        )
        .await;

    let (status, answer) = install.set("all", "on").await;

    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(
        answer["error"],
        format!(
            "the decision hook {id} ({}) denied the change: release freeze",
            server.uri()
        )
    );
    assert_eq!(
        install.radio().await["settings"]["all_devices"],
        Value::Null
    );
    let (action, detail) = install.log().await.pop().unwrap();
    assert_eq!(action, "deny_change");
    assert_eq!(
        detail,
        json!({
            "flag": "radio",
            "change": {"type": "flag.setting_set", "scope": "all", "value": "on"},
            "hooks": [{"id": id, "url": server.uri(), "reason": "release freeze"}],
        })
    );
}

#[tokio::test]
async fn every_change_that_can_turn_a_flag_on_is_asked_about_before_it_takes_effect() {
    let install = Install::new().await;
    install.flag("radio").await;
    install
        .ok(Method::POST, "/v1/groups", Some(json!({"name": "beta"})))
        .await;
    install
        .ok(
            Method::PUT,
            "/v1/groups/beta/devices",
            Some(json!({"devices": ["d2"]})),
        )
        .await;
    install.set("all", "on").await;
    install.set("groups/beta", "10%").await;
    install.set("devices/d1", "off").await;
    install
        .ok(
            Method::PUT,
            "/v1/flags/radio/limits",
            Some(json!({"hardware": ["A"]})),
        )
        .await;
    install
        .ok(Method::PUT, "/v1/flags/radio/disable", None)
        .await;
    let before = install.radio().await;
    let server = denying().await;
    install.hook(&server.uri(), 5000, "allow").await;

    let setting = |value: &str| Some(json!({"value": value}));
    let changes = [
        (Method::PUT, "settings/devices/d1", setting("on")),
        (Method::PUT, "settings/devices/d1", setting("unset")),
        (Method::PUT, "settings/groups/beta", setting("11%")),
        (Method::PUT, "settings/groups/beta", setting("on")),
        // d2 falls back to all devices, which are on.
        (Method::PUT, "settings/groups/beta", setting("unset")),
        (Method::PUT, "limits", Some(json!({"hardware": ["A", "B"]}))),
        (Method::PUT, "limits", Some(json!({}))),
        (Method::DELETE, "disable", None),
        (Method::POST, "retries", Some(json!({}))),
        (Method::POST, "retries", Some(json!({"device": "d1"}))),
    ];
    for (method, route, body) in changes {
        let path = format!("/v1/flags/radio/{route}");
        let (status, answer) = install.send(method.clone(), &path, body.clone()).await;
        assert_eq!(
            status,
            StatusCode::FORBIDDEN,
            "{method} {path} {body:?}: {answer}"
        );
    }

    assert_eq!(install.radio().await, before);
    let types: Vec<Value> = asked(&server)
        .await
        .iter()
        .map(|question| question["type"].clone())
        .collect();
    assert_eq!(
        types,
        [
            "flag.setting_set",
            "flag.setting_set",
            "flag.setting_set",
            "flag.setting_set",
            "flag.setting_set",
            "flag.limits_set",
            "flag.limits_set",
            "flag.enabled",
            "flag.retried",
            "flag.retried",
        ]
    );
}

/// With a hook that denies everything, and one that never answers: IOF-224.
#[tokio::test]
async fn a_change_that_only_moves_devices_toward_off_never_reaches_a_hook() {
    for rule in ["deny everything", "never answers"] {
        let install = Install::new().await;
        install.flag("radio").await;
        install.flag("spare").await;
        install
            .ok(Method::POST, "/v1/groups", Some(json!({"name": "beta"})))
            .await;
        install
            .ok(Method::POST, "/v1/groups", Some(json!({"name": "gamma"})))
            .await;
        install.set("all", "on").await;
        install.set("groups/beta", "50%").await;
        install.set("groups/gamma", "on").await;
        let server = denying().await;
        let url = if rule == "deny everything" {
            server.uri()
        } else {
            silent().await
        };
        install.hook(&url, 100, "deny").await;

        for (target, value) in [
            ("all", "on"),
            ("devices/d2", "on"),
            // Removing what is on.
            ("devices/d2", "unset"),
            ("groups/gamma", "unset"),
            // A first setting that takes in no device that all devices leaves out.
            ("groups/gamma", "50%"),
            ("groups/gamma", "off"),
            ("all", "unset"),
            ("all", "off"),
            ("all", "unset"),
            ("devices/d2", "unset"),
            ("groups/beta", "0%"),
            ("groups/beta", "off"),
            ("devices/d1", "off"),
            // Removing an off with nothing on beneath it.
            ("devices/d1", "unset"),
            ("groups/beta", "unset"),
        ] {
            let (status, answer) = install.set(target, value).await;
            assert_eq!(
                status,
                StatusCode::NO_CONTENT,
                "{rule}: {target} {value} {answer}"
            );
        }
        // Limits that narrow, from none and then from some.
        for limits in [
            json!({"hardware": ["A", "B"], "firmware": [{"min": "1.0.0", "max": "3.0.0"}]}),
            json!({"hardware": ["A"], "firmware": [{"exact": "2.0.0"}]}),
        ] {
            install
                .ok(Method::PUT, "/v1/flags/radio/limits", Some(limits))
                .await;
        }
        install
            .ok(Method::PUT, "/v1/flags/radio/disable", None)
            .await;
        install.ok(Method::DELETE, "/v1/flags/radio", None).await;
        install.flag("new").await;

        assert_eq!(asked(&server).await, Vec::<Value>::new(), "{rule}");
        let actions: Vec<String> = install.log().await.into_iter().map(|(a, _)| a).collect();
        assert!(
            !actions
                .iter()
                .any(|a| a == "deny_change" || a == "hook_unanswered"),
            "{rule}: {actions:?}"
        );
    }
}

#[tokio::test]
async fn a_silent_or_unreachable_service_follows_its_rule() {
    let cases = [
        (silent().await, "no answer within 100 ms"),
        (unreachable(), "cannot reach it"),
    ];
    for (url, why) in cases {
        for rule in ["allow", "deny"] {
            let install = Install::new().await;
            install.flag("radio").await;
            let (id, _) = install.hook(&url, 100, rule).await;

            let (status, answer) = install.set("all", "on").await;

            // A change that goes through is logged after the note about its hook.
            let named = if rule == "allow" {
                "hook_unanswered"
            } else {
                "deny_change"
            };
            let (_, detail) = install
                .log()
                .await
                .into_iter()
                .find(|(action, _)| action == named)
                .unwrap();
            let reason = detail["hooks"][0]["reason"].as_str().unwrap();
            assert!(reason.starts_with(why), "{rule}: {reason}");
            assert_eq!(detail["hooks"][0]["id"], id);
            let setting = install.radio().await["settings"]["all_devices"].clone();
            if rule == "allow" {
                assert_eq!(status, StatusCode::NO_CONTENT, "{answer}");
                assert_eq!(setting, "on");
            } else {
                assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
                assert_eq!(setting, Value::Null);
                let error = answer["error"].as_str().unwrap();
                assert!(
                    error.contains(why) && error.ends_with("its rule for that is to deny"),
                    "{error}"
                );
            }
        }
    }
}

#[tokio::test]
async fn an_answer_that_is_not_a_decision_is_no_answer() {
    let cases = [
        (403, json!({"allow": false}), "it answered 403 Forbidden"),
        (302, json!({"allow": true}), "it answered 302 Found"),
        (200, json!({"ok": true}), "its answer is not a decision"),
        (200, json!({"allow": "yes"}), "its answer is not a decision"),
        (
            200,
            json!({"allow": true, "reason": "x".repeat(70_000)}),
            "its answer is longer than 65536 bytes",
        ),
    ];
    for (status, body, why) in cases {
        let install = Install::new().await;
        install.flag("radio").await;
        let server = service(status, body).await;
        install.hook(&server.uri(), 5000, "deny").await;

        let (_, answer) = install.set("all", "on").await;

        let error = answer["error"].as_str().unwrap();
        assert!(error.contains(why), "{error}");
        assert_eq!(
            asked(&server).await.len(),
            1,
            "{why}: not worth asking again"
        );
    }
}

#[tokio::test]
async fn a_failure_that_can_pass_is_asked_again_with_the_same_id() {
    let install = Install::new().await;
    install.flag("radio").await;
    let server = MockServer::start().await;
    Mock::given(matchers::method("POST"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(2)
        .mount(&server)
        .await;
    Mock::given(matchers::method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"allow": true})))
        .mount(&server)
        .await;
    install.hook(&server.uri(), 5000, "deny").await;

    let (status, _) = install.set("all", "on").await;

    assert_eq!(status, StatusCode::NO_CONTENT);
    let ids: Vec<Value> = asked(&server)
        .await
        .iter()
        .map(|question| question["id"].clone())
        .collect();
    assert_eq!(ids, [ids[0].clone(), ids[0].clone(), ids[0].clone()]);
}

#[tokio::test]
async fn each_question_is_signed_with_its_hooks_secret_as_a_webhook_is() {
    let install = Install::new().await;
    install.flag("radio").await;
    let (one, other) = (allowing().await, allowing().await);
    let (_, secret) = install.hook(&one.uri(), 5000, "deny").await;
    let (_, others) = install.hook(&other.uri(), 5000, "deny").await;

    install.set("all", "on").await;

    for (server, secret, wrong) in [(&one, &secret, &others), (&other, &others, &secret)] {
        let request = server.received_requests().await.unwrap().remove(0);
        let header = |name: &str| request.headers[name].to_str().unwrap().to_owned();
        let key = |secret: &str| {
            BASE64
                .decode(secret.strip_prefix("whsec_").unwrap())
                .unwrap()
        };
        let body = String::from_utf8(request.body.clone()).unwrap();
        let id = header("webhook-id");
        assert!(id.starts_with("dec_"), "{id}");
        let timestamp = header("webhook-timestamp").parse().unwrap();
        assert_eq!(timestamp, NOW / 1000);
        assert_eq!(
            header("webhook-signature"),
            sign(&key(secret), &id, timestamp, &body)
        );
        assert_ne!(
            header("webhook-signature"),
            sign(&key(wrong), &id, timestamp, &body)
        );
    }
}

#[tokio::test]
async fn one_denial_among_several_hooks_refuses_the_change() {
    let install = Install::new().await;
    install.flag("radio").await;
    let (yes, no) = (allowing().await, denying().await);
    install.hook(&yes.uri(), 5000, "allow").await;
    install.hook(&no.uri(), 5000, "allow").await;

    let (status, _) = install.set("all", "on").await;

    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(asked(&yes).await.len(), 1);
}

#[tokio::test]
async fn a_project_s_hooks_are_asked_only_about_its_own_changes() {
    let install = Install::new().await;
    install.flag("radio").await;
    let server = denying().await;
    let body = json!({"url": server.uri(), "timeout_ms": 5000, "on_no_answer": "deny"});
    let (status, _) = install
        .call(
            &install.root,
            "lab",
            Method::POST,
            "/v1/decision-hooks",
            Some(body),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, _) = install.set("all", "on").await;

    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(asked(&server).await, Vec::<Value>::new());
    let listed = install.ok(Method::GET, "/v1/decision-hooks", None).await;
    assert_eq!(listed, json!({"hooks": [], "plugins": []}));
    // The other project's hook can't be changed or removed by its ID from here (IOF-231).
    let changed = json!({"url": server.uri(), "timeout_ms": 1, "on_no_answer": "allow"});
    for (method, body) in [(Method::PUT, Some(changed)), (Method::DELETE, None)] {
        let (status, answer) = install.send(method, "/v1/decision-hooks/1", body).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(answer["error"], "no decision hook has the ID 1");
    }
    let (_, lab) = install
        .call(
            &install.root,
            "lab",
            Method::GET,
            "/v1/decision-hooks",
            None,
        )
        .await;
    assert_eq!(lab["hooks"][0]["timeout_ms"], 5000);
}

/// A change made while the hooks decide is not undone by the one they were asked about.
#[tokio::test]
async fn a_flag_changed_while_a_hook_decides_refuses_the_change_that_waited() {
    let install = Arc::new(Install::new().await);
    install.flag("radio").await;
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
        let body = r#"{"allow":true}"#;
        let answer = format!(
            "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(answer.as_bytes()).await.unwrap();
    });
    install.hook(&url, 600_000, "deny").await;
    let waiting = tokio::spawn({
        let install = install.clone();
        async move { install.set("all", "on").await }
    });
    was_reached.await.unwrap();

    // The database is free while the hook decides.
    let (off, _) = install.set("all", "off").await;
    release.send(()).unwrap();
    let (status, answer) = waiting.await.unwrap();

    assert_eq!(off, StatusCode::NO_CONTENT);
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        answer["error"],
        "the flag \"radio\" changed while its decision hooks were deciding; try again"
    );
    assert_eq!(install.radio().await["settings"]["all_devices"], "off");
}

#[tokio::test]
async fn hooks_are_listed_changed_and_removed_and_the_hooks_are_never_asked_about_it() {
    let install = Install::new().await;
    let server = denying().await;
    let (id, _) = install.hook(&server.uri(), 5000, "deny").await;

    let path = format!("/v1/decision-hooks/{id}");
    let changed = json!({
        "url": format!("{}/b", server.uri()), "timeout_ms": 250, "on_no_answer": "allow",
    });
    install.ok(Method::PUT, &path, Some(changed)).await;
    let listed = install.ok(Method::GET, "/v1/decision-hooks", None).await;
    assert_eq!(
        listed,
        json!({"hooks": [{
            "id": id, "url": format!("{}/b", server.uri()), "timeout_ms": 250,
            "on_no_answer": "allow", "created_at": NOW,
        }], "plugins": []})
    );
    // Changes to access are never asked about either (IOF-221).
    install
        .ok(Method::POST, "/v1/groups", Some(json!({"name": "beta"})))
        .await;
    install
        .ok(
            Method::PUT,
            "/v1/groups/beta/devices",
            Some(json!({"devices": ["d1"]})),
        )
        .await;
    install
        .ok(
            Method::POST,
            "/v1/keys",
            Some(json!({"name": "ci", "kind": "operator", "role": "operator"})),
        )
        .await;
    install.ok(Method::DELETE, &path, None).await;

    assert_eq!(asked(&server).await, Vec::<Value>::new());
    assert_eq!(
        install.ok(Method::GET, "/v1/decision-hooks", None).await,
        json!({"hooks": [], "plugins": []})
    );
    let hooks: Vec<(String, Value)> = install
        .log()
        .await
        .into_iter()
        .filter(|(action, _)| action.ends_with("decision_hook"))
        .collect();
    assert_eq!(
        hooks,
        [
            (
                "create_decision_hook".to_owned(),
                json!({"id": id, "url": server.uri(), "timeout_ms": 5000, "on_no_answer": "deny"})
            ),
            (
                "edit_decision_hook".to_owned(),
                json!({"id": id, "url": server.uri(), "timeout_ms": 250, "on_no_answer": "allow"})
            ),
            (
                "delete_decision_hook".to_owned(),
                json!({"id": id, "url": server.uri()})
            ),
        ]
    );
}

/// Field values and matches decide who is in a group, so they are changes to access too
/// (IOF-221), though they turn a flag on or off for the device that joins or leaves.
#[tokio::test]
async fn field_values_and_group_matches_take_effect_without_asking_a_hook() {
    let install = Install::new().await;
    install.flag("radio").await;
    let pool = database::pool(test_database::database(install.dir.path()))
        .await
        .unwrap();
    iof_server::sets::check_in(&pool, None, "default", "d1", None, NOW)
        .await
        .unwrap();
    let field = json!({"on": "device", "name": "site"});
    install.ok(Method::POST, "/v1/fields", Some(field)).await;
    install
        .ok(Method::POST, "/v1/groups", Some(json!({"name": "oslo"})))
        .await;
    install.set("groups/oslo", "on").await;
    let server = denying().await;
    install.hook(&server.uri(), 5000, "deny").await;
    let site = |value: &str| Some(json!({"fields": {"site": value}}));
    let members =
        async || install.ok(Method::GET, "/v1/groups", None).await["groups"][0]["devices"].clone();

    let terms = Some(json!({"match": {"site": "oslo"}}));
    install
        .ok(Method::PUT, "/v1/groups/oslo/match", terms)
        .await;
    install
        .ok(Method::PUT, "/v1/devices/d1/fields", site("oslo"))
        .await;
    assert_eq!(members().await, json!(["d1"]));
    install
        .ok(Method::PUT, "/v1/devices/d1/fields", site("bergen"))
        .await;
    assert_eq!(members().await, json!([]));
    let terms = Some(json!({"match": {"site": "bergen"}}));
    install
        .ok(Method::PUT, "/v1/groups/oslo/match", terms)
        .await;
    assert_eq!(members().await, json!(["d1"]));

    assert_eq!(asked(&server).await, Vec::<Value>::new());
}

#[tokio::test]
async fn a_registration_that_lacks_or_misstates_something_is_refused() {
    let install = Install::with(Settings {
        allow_http: false,
        request_timeout: Some(Duration::from_secs(30)),
        first_wait: Duration::ZERO,
    })
    .await;
    let good = json!({"url": "https://a.example/d", "timeout_ms": 2000, "on_no_answer": "deny"});
    let with = |name: &str, value: Value| {
        let mut body = good.clone();
        body[name] = value;
        body
    };
    let without = |name: &str| {
        let mut body = good.clone();
        body.as_object_mut().unwrap().remove(name);
        body
    };
    for (body, why) in [
        (without("timeout_ms"), "missing field `timeout_ms`"),
        (without("on_no_answer"), "missing field `on_no_answer`"),
        (with("on_no_answer", json!("ask")), "unknown variant `ask`"),
        (with("timeout_ms", json!(0)), "a timeout is above 0 ms"),
        (
            with("timeout_ms", json!(30_000)),
            "a hook's timeout is under the server's request timeout of 30000 ms",
        ),
        (
            with("url", json!("http://a.example/d")),
            "this server takes only https decision hooks",
        ),
        (
            with("url", json!("ftp://a.example")),
            "is an https URL with a host",
        ),
        (
            with("url", json!("https://u:p@a.example")),
            "can't hold a user name or a password",
        ),
    ] {
        let (status, answer) = install
            .send(Method::POST, "/v1/decision-hooks", Some(body))
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{why}: {answer}");
        let error = answer["error"].as_str().unwrap();
        assert!(error.contains(why), "{why}: {error}");
    }

    install
        .ok(Method::POST, "/v1/decision-hooks", Some(good.clone()))
        .await;
    let (status, answer) = install
        .send(Method::POST, "/v1/decision-hooks", Some(good.clone()))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        answer["error"],
        "a decision hook of this project already has the URL https://a.example/d"
    );
    let (status, answer) = install
        .send(Method::PUT, "/v1/decision-hooks/99", Some(good))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(answer["error"], "no decision hook has the ID 99");
    let (status, _) = install
        .send(Method::DELETE, "/v1/decision-hooks/99", None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// IOF-221, IOF-240: admins of the project, not limited to groups.
#[tokio::test]
async fn only_a_project_s_unlimited_admins_manage_its_hooks() {
    let install = Install::new().await;
    install
        .ok(Method::POST, "/v1/groups", Some(json!({"name": "beta"})))
        .await;
    let (id, _) = install.hook("http://127.0.0.1:9/d", 100, "deny").await;
    let body = json!({"url": "https://b.example/d", "timeout_ms": 100, "on_no_answer": "deny"});
    for (name, access) in [
        ("operator", json!({"role": "operator"})),
        ("viewer", json!({"role": "viewer"})),
        ("limited", json!({"role": "admin", "groups": ["beta"]})),
    ] {
        let mut key = access;
        key["name"] = json!(name);
        key["kind"] = json!("operator");
        let token = install.ok(Method::POST, "/v1/keys", Some(key)).await["key"]
            .as_str()
            .unwrap()
            .to_owned();
        for (method, path, body) in [
            (Method::GET, "/v1/decision-hooks".to_owned(), None),
            (
                Method::POST,
                "/v1/decision-hooks".to_owned(),
                Some(body.clone()),
            ),
            (
                Method::PUT,
                format!("/v1/decision-hooks/{id}"),
                Some(body.clone()),
            ),
            (Method::DELETE, format!("/v1/decision-hooks/{id}"), None),
        ] {
            let (status, answer) = install
                .call(&token, "default", method.clone(), &path, body)
                .await;
            assert_eq!(
                status,
                StatusCode::FORBIDDEN,
                "{name} {method} {path}: {answer}"
            );
        }
    }
}

/// A service that holds the first question it gets: it says when it has it, and answers
/// `{"allow": true}` once released.
async fn held() -> (
    String,
    tokio::sync::oneshot::Receiver<()>,
    tokio::sync::oneshot::Sender<()>,
) {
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
        answer_allow(&mut stream).await;
    });
    (url, was_reached, release)
}

async fn answer_allow(stream: &mut tokio::net::TcpStream) {
    let body = r#"{"allow":true}"#;
    let answer = format!(
        "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(answer.as_bytes()).await.unwrap();
}

/// What the caller was allowed when the hooks were asked is checked again when they have
/// answered: IOF-73, IOF-161, IOF-172, IOF-173.
#[tokio::test]
async fn access_removed_while_a_hook_decides_refuses_the_change_that_waited() {
    let all = "settings/all";
    let device = "settings/devices/d1";
    // The waiting change, what an admin does meanwhile, and the refusal.
    let cases = [
        (
            "revoked",
            all,
            StatusCode::UNAUTHORIZED,
            "the key is missing, unknown or revoked",
        ),
        (
            "role reduced",
            all,
            StatusCode::FORBIDDEN,
            "this needs the permission flags.set-all",
        ),
        (
            "narrowed",
            all,
            StatusCode::FORBIDDEN,
            "this needs a role not limited to groups",
        ),
        (
            "device moved",
            device,
            StatusCode::FORBIDDEN,
            "this needs a group that holds the device \"d1\"",
        ),
        (
            "no longer an owner",
            all,
            StatusCode::FORBIDDEN,
            "this needs ownership of the flag \"radio\"",
        ),
    ];
    for (case, target, status, why) in cases {
        let install = Arc::new(Install::new().await);
        install.flag("radio").await;
        for group in ["beta", "gamma"] {
            install
                .ok(Method::POST, "/v1/groups", Some(json!({"name": group})))
                .await;
        }
        let members = "/v1/groups/beta/devices";
        install
            .ok(Method::PUT, members, Some(json!({"devices": ["d1"]})))
            .await;
        let role = json!({"name": "roller", "permissions": ["flags.set", "flags.set-all"]});
        install.ok(Method::POST, "/v1/roles", Some(role)).await;
        let mut key = json!({"name": "ci", "kind": "operator", "role": "roller"});
        if case == "device moved" {
            key["groups"] = json!(["beta"]);
        }
        if case == "no longer an owner" {
            key["own_flags"] = json!(true);
        }
        let made = install.ok(Method::POST, "/v1/keys", Some(key)).await;
        let (key, token) = (
            made["id"].as_i64().unwrap(),
            made["key"].as_str().unwrap().to_owned(),
        );
        let owner = format!("/v1/flags/radio/owners/key/{key}");
        install.ok(Method::PUT, &owner, None).await;
        let (url, was_reached, release) = held().await;
        install.hook(&url, 600_000, "deny").await;
        let waiting = tokio::spawn({
            let install = install.clone();
            let path = format!("/v1/flags/radio/{target}");
            async move {
                let body = Some(json!({"value": "on"}));
                install
                    .call(&token, "default", Method::PUT, &path, body)
                    .await
            }
        });
        was_reached.await.unwrap();

        let access = format!("/v1/keys/{key}/access");
        match case {
            "revoked" => {
                let path = format!("/v1/keys/{key}");
                install.ok(Method::DELETE, &path, None).await;
            }
            "role reduced" => {
                let fewer = json!({"permissions": ["flags.set"]});
                install
                    .ok(Method::PUT, "/v1/roles/roller", Some(fewer))
                    .await;
            }
            "narrowed" => {
                let narrowed = json!({"role": "roller", "groups": ["gamma"]});
                install.ok(Method::PUT, &access, Some(narrowed)).await;
            }
            "device moved" => {
                install
                    .ok(Method::PUT, members, Some(json!({"devices": []})))
                    .await;
            }
            _ => {
                install.ok(Method::DELETE, &owner, None).await;
            }
        }
        release.send(()).unwrap();
        let (got, answer) = waiting.await.unwrap();

        assert_eq!(got, status, "{case}: {answer}");
        let error = answer["error"].as_str().unwrap();
        assert!(error.starts_with(why), "{case}: {error}");
        assert_eq!(
            install.radio().await["settings"],
            json!({"all_devices": null, "groups": {}, "devices": {}}),
            "{case}"
        );
    }
}

/// A device with its own `off` for `radio`, in a project where all devices are on.
async fn held_off(install: &Install) {
    install.flag("radio").await;
    install
        .ok(Method::POST, "/v1/groups", Some(json!({"name": "beta"})))
        .await;
    install
        .ok(
            Method::PUT,
            "/v1/groups/beta/devices",
            Some(json!({"devices": ["d1"]})),
        )
        .await;
    install.set("all", "on").await;
    install.set("devices/d1", "off").await;
}

/// Removing a device removes its own settings, which a hook is asked about: IOF-221.
#[tokio::test]
async fn removing_a_device_that_would_turn_a_flag_on_is_asked_about() {
    let install = Install::new().await;
    held_off(&install).await;
    let server = denying().await;
    let (id, _) = install.hook(&server.uri(), 5000, "allow").await;

    let (status, answer) = install.send(Method::DELETE, "/v1/devices/d1", None).await;

    assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
    assert_eq!(
        answer["error"],
        format!(
            "the decision hook {id} ({}) denied the change: release freeze",
            server.uri()
        )
    );
    assert_eq!(install.radio().await["settings"]["devices"]["d1"], "off");
    let asked = asked(&server).await;
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0]["type"], "flag.setting_set");
    assert_eq!(
        asked[0]["data"],
        json!({"flag": "radio", "scope": "device", "device": "d1", "value": "unset",
               "by": "root", "by_kind": "key"})
    );
    let (action, detail) = install.log().await.pop().unwrap();
    assert_eq!(action, "deny_change");
    assert_eq!(detail["flag"], "radio");
}

#[tokio::test]
async fn removing_a_device_that_turns_nothing_on_is_not_asked_about() {
    for all in ["off", "0%", "unset"] {
        let install = Install::new().await;
        held_off(&install).await;
        install.set("all", all).await;
        let server = denying().await;
        install.hook(&server.uri(), 5000, "deny").await;

        install.ok(Method::DELETE, "/v1/devices/d1", None).await;

        assert_eq!(asked(&server).await, Vec::<Value>::new(), "{all}");
    }
}

#[tokio::test]
async fn a_device_removed_or_unmasked_while_a_hook_decides_refuses_what_waited() {
    // The waiting call, and what happens meanwhile.
    let remove = (Method::DELETE, "/v1/devices/d1", None);
    let on = (
        Method::PUT,
        "/v1/flags/radio/settings/devices/d1",
        Some(json!({"value": "on"})),
    );
    let cases = [
        (
            on,
            "removed",
            "the device \"d1\" was removed while its decision hooks were deciding",
        ),
        (
            remove,
            "unmasked",
            "the settings of the device \"d1\" changed while its decision hooks were deciding; \
             try again",
        ),
    ];
    for ((method, path, body), meanwhile, why) in cases {
        let install = Arc::new(Install::new().await);
        held_off(&install).await;
        // A second flag, whose `off` on the device is made while the hook decides.
        install.flag("spare").await;
        let spare = "/v1/flags/spare/settings";
        let value = |value: &str| Some(json!({"value": value}));
        install
            .ok(Method::PUT, &format!("{spare}/all"), value("on"))
            .await;
        let (url, was_reached, release) = held().await;
        install.hook(&url, 600_000, "deny").await;
        let waiting = tokio::spawn({
            let install = install.clone();
            async move { install.send(method, path, body).await }
        });
        was_reached.await.unwrap();

        if meanwhile == "removed" {
            // Nothing is asked about a removal once the device's own off is gone.
            install.set("all", "off").await;
            install.ok(Method::DELETE, "/v1/devices/d1", None).await;
        } else {
            let path = format!("{spare}/devices/d1");
            install.ok(Method::PUT, &path, value("off")).await;
        }
        release.send(()).unwrap();
        let (status, answer) = waiting.await.unwrap();

        assert_eq!(status, StatusCode::CONFLICT, "{meanwhile}: {answer}");
        assert_eq!(answer["error"], why);
    }
}

/// Each failure that can pass is asked again, three times in all: a request timeout, too
/// early, too many requests, a server error and a dropped connection.
#[tokio::test]
async fn each_kind_of_passing_failure_is_tried_three_times() {
    let ok = r#"{"allow":true}"#;
    for status in [
        "408 Request Timeout",
        "425 Too Early",
        "429 Too Many Requests",
        "500 Internal Server Error",
        "dropped",
    ] {
        // Whether the third attempt succeeds.
        for recovers in [true, false] {
            let install = Install::new().await;
            install.flag("radio").await;
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let attempts = Arc::new(std::sync::atomic::AtomicU32::new(0));
            let counted = attempts.clone();
            tokio::spawn(async move {
                loop {
                    let (mut stream, _) = listener.accept().await.unwrap();
                    let mut read = [0u8; 4096];
                    let _ = stream.read(&mut read).await.unwrap();
                    let attempt = counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                    if recovers && attempt == 3 {
                        answer_allow(&mut stream).await;
                    } else if status != "dropped" {
                        let answer = format!(
                            "HTTP/1.1 {status}\r\ncontent-length: {}\r\n\
                             connection: close\r\n\r\n{ok}",
                            ok.len()
                        );
                        stream.write_all(answer.as_bytes()).await.unwrap();
                    }
                }
            });
            install.hook(&url, 60_000, "deny").await;

            let (got, answer) = install.set("all", "on").await;

            assert_eq!(
                attempts.load(std::sync::atomic::Ordering::SeqCst),
                3,
                "{status} {recovers}"
            );
            let expected = if recovers {
                StatusCode::NO_CONTENT
            } else {
                StatusCode::FORBIDDEN
            };
            assert_eq!(got, expected, "{status} {recovers}: {answer}");
        }
    }
}

#[tokio::test]
async fn an_http_hook_is_not_sent_to_once_the_server_stops_allowing_http() {
    let install = Install::new().await;
    install.flag("radio").await;
    let server = allowing().await;
    install.hook(&server.uri(), 5000, "deny").await;
    let strict = install
        .again(Settings {
            allow_http: false,
            ..settings()
        })
        .await;

    let (status, answer) = strict.set("all", "on").await;

    assert_eq!(status, StatusCode::FORBIDDEN);
    let error = answer["error"].as_str().unwrap();
    assert!(
        error.contains("this server's configuration does not allow http"),
        "{error}"
    );
    assert_eq!(asked(&server).await, Vec::<Value>::new());
}

/// With all devices off, only a group's setting says that removing `off` turns a device on,
/// whether the `off` is the device's own or another group's: IOF-221.
/// Puts the checked-in device "d1" in each of `groups` by a match on its custom field.
async fn match_groups(install: &Install, groups: &[&str]) {
    let pool = database::pool(test_database::database(install.dir.path()))
        .await
        .unwrap();
    iof_server::sets::check_in(&pool, None, "default", "d1", None, NOW)
        .await
        .unwrap();
    let field = json!({"on": "device", "name": "site"});
    install.ok(Method::POST, "/v1/fields", Some(field)).await;
    let values = json!({"fields": {"site": "oslo"}});
    install
        .ok(Method::PUT, "/v1/devices/d1/fields", Some(values))
        .await;
    for group in groups {
        let path = format!("/v1/groups/{group}/match");
        let terms = json!({"match": {"site": "oslo"}});
        install.ok(Method::PUT, &path, Some(terms)).await;
    }
}

#[tokio::test]
async fn removing_an_off_that_hides_a_group_s_on_is_asked_about() {
    let groups = ["alpha", "beta"];
    for (off, by_fields) in [
        ("devices/d1", false),
        ("groups/alpha", false),
        ("devices/d1", true),
        ("groups/alpha", true),
    ] {
        let case = format!("{off}, by fields: {by_fields}");
        let install = Install::new().await;
        install.flag("radio").await;
        for group in groups {
            install
                .ok(Method::POST, "/v1/groups", Some(json!({"name": group})))
                .await;
        }
        if by_fields {
            match_groups(&install, &groups).await;
        } else {
            for group in groups {
                let members = format!("/v1/groups/{group}/devices");
                install
                    .ok(Method::PUT, &members, Some(json!({"devices": ["d1"]})))
                    .await;
            }
        }
        install.set("all", "off").await;
        install.set("groups/beta", "on").await;
        install.set(off, "off").await;
        let before = install.radio().await;
        let server = denying().await;
        install.hook(&server.uri(), 5000, "allow").await;

        let (status, answer) = install.set(off, "unset").await;

        assert_eq!(status, StatusCode::FORBIDDEN, "{case}: {answer}");
        assert_eq!(install.radio().await, before, "{case}");
        assert_eq!(asked(&server).await.len(), 1, "{case}");
    }
}

/// The groups alpha and beta, each holding d1, by a list or by fields.
async fn alpha_and_beta(install: &Install, by_fields: bool) {
    let groups = ["alpha", "beta"];
    for group in groups {
        install
            .ok(Method::POST, "/v1/groups", Some(json!({"name": group})))
            .await;
    }
    if by_fields {
        match_groups(install, &groups).await;
    } else {
        for group in groups {
            let members = format!("/v1/groups/{group}/devices");
            install
                .ok(Method::PUT, &members, Some(json!({"devices": ["d1"]})))
                .await;
        }
    }
}

/// Sets alpha to `alpha` through the route, or with `import` an import of the flag's whole
/// settings with `all`, `beta` and `alpha`.
async fn set_alpha(
    install: &Install,
    import: bool,
    all: &str,
    beta: Option<&str>,
    alpha: &str,
) -> (StatusCode, Value) {
    if import {
        let mut groups = json!({"alpha": alpha});
        if let Some(beta) = beta {
            groups["beta"] = json!(beta);
        }
        let file = json!({"version": 1, "flags": [
            {"name": "radio", "settings": {"all_devices": all, "groups": groups}}
        ]});
        install.send(Method::POST, "/v1/import", Some(file)).await
    } else {
        install.set("groups/alpha", alpha).await
    }
}

/// IOF-57: a group's percentage, 0% included, leaves a member it does not take in to its
/// other groups, so replacing a group's off with one can turn on a member another group
/// turns on, through the route or an import. With no such group it turns nothing on and is
/// not asked about.
#[tokio::test]
async fn replacing_an_off_that_hides_a_group_s_on_with_a_percentage_is_asked_about() {
    for (beta, by_fields, import, is_asked) in [
        ("on", false, false, true),
        ("on", true, false, true),
        ("on", false, true, true),
        ("off", false, false, false),
        ("off", false, true, false),
    ] {
        let case = format!("beta {beta}, by fields: {by_fields}, import: {import}");
        let install = Install::new().await;
        install.flag("radio").await;
        alpha_and_beta(&install, by_fields).await;
        install.set("all", "off").await;
        install.set("groups/beta", beta).await;
        install.set("groups/alpha", "off").await;
        let before = install.radio().await;
        let server = denying().await;
        install.hook(&server.uri(), 5000, "allow").await;

        let (status, answer) = set_alpha(&install, import, "off", Some(beta), "0%").await;

        if is_asked {
            assert_eq!(status, StatusCode::FORBIDDEN, "{case}: {answer}");
            assert_eq!(install.radio().await, before, "{case}");
            assert_eq!(asked(&server).await.len(), 1, "{case}");
        } else {
            assert!(status.is_success(), "{case}: {answer}");
            assert_eq!(asked(&server).await, Vec::<Value>::new(), "{case}");
        }
    }
}

/// IOF-57, IOF-221: a member that another group's percentage leaves out is off though all
/// devices are on, so a first setting of on for a group of its own can turn it on, through
/// the route or an import. Where every other group of a member is on, all devices' on is
/// what the members get already, and nothing is asked.
#[tokio::test]
async fn a_first_group_setting_is_judged_against_the_members_other_groups() {
    for (beta, import, is_asked) in [
        ("0%", false, true),
        ("0%", true, true),
        ("off", false, true),
        ("on", false, false),
        ("on", true, false),
    ] {
        let case = format!("beta {beta}, import: {import}");
        let install = Install::new().await;
        install.flag("radio").await;
        alpha_and_beta(&install, false).await;
        install.set("all", "on").await;
        install.set("groups/beta", beta).await;
        let before = install.radio().await;
        let server = denying().await;
        install.hook(&server.uri(), 5000, "allow").await;

        let (status, answer) = set_alpha(&install, import, "on", Some(beta), "on").await;

        if is_asked {
            assert_eq!(status, StatusCode::FORBIDDEN, "{case}: {answer}");
            assert_eq!(install.radio().await, before, "{case}");
            assert_eq!(asked(&server).await.len(), 1, "{case}");
        } else {
            assert!(status.is_success(), "{case}: {answer}");
            assert_eq!(asked(&server).await, Vec::<Value>::new(), "{case}");
        }
    }
}

#[tokio::test]
async fn widening_or_clearing_a_stored_firmware_limit_is_asked_about() {
    let cases = [
        (
            json!([{"min": "1.0.0", "max": "2.0.0"}]),
            json!([{"min": "1.0.0", "max": "3.0.0"}]),
        ),
        (
            json!([{"exact": "2.0.0"}]),
            json!([{"exact": "2.0.0"}, {"exact": "3.0.0"}]),
        ),
    ];
    for (stored, wider) in cases {
        let install = Install::new().await;
        install.flag("radio").await;
        let limits = "/v1/flags/radio/limits";
        install
            .ok(Method::PUT, limits, Some(json!({"firmware": stored})))
            .await;
        let before = install.radio().await;
        let server = denying().await;
        install.hook(&server.uri(), 5000, "allow").await;

        for body in [json!({"firmware": wider}), json!({})] {
            let (status, answer) = install.send(Method::PUT, limits, Some(body.clone())).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{stored} {body}: {answer}");
        }

        assert_eq!(install.radio().await, before, "{stored}");
        assert_eq!(asked(&server).await.len(), 2, "{stored}");
    }
}

/// One removal asks about every flag it would turn on, and a denial of any refuses it all.
#[tokio::test]
async fn a_denial_of_one_unmasked_flag_refuses_the_whole_device_removal() {
    let cases: [&[&str]; 2] = [&["spare"], &["radio", "spare"]];
    for denied in cases {
        let install = Install::new().await;
        held_off(&install).await;
        install.flag("spare").await;
        for (target, value) in [("all", "on"), ("devices/d1", "off")] {
            let path = format!("/v1/flags/spare/settings/{target}");
            install
                .ok(Method::PUT, &path, Some(json!({"value": value})))
                .await;
        }
        let before = install.ok(Method::GET, "/v1/flags", None).await;
        let server = MockServer::start().await;
        for flag in ["radio", "spare"] {
            let answer = if denied.contains(&flag) {
                json!({"allow": false, "reason": "release freeze"})
            } else {
                json!({"allow": true})
            };
            Mock::given(matchers::body_partial_json(json!({"data": {"flag": flag}})))
                .respond_with(ResponseTemplate::new(200).set_body_json(answer))
                .mount(&server)
                .await;
        }
        let (id, _) = install.hook(&server.uri(), 5000, "allow").await;

        let (status, answer) = install.send(Method::DELETE, "/v1/devices/d1", None).await;

        assert_eq!(status, StatusCode::FORBIDDEN, "{denied:?}: {answer}");
        // Said once, however many flags the hook gave the same reason for.
        assert_eq!(
            answer["error"],
            format!(
                "the decision hook {id} ({}) denied the change: release freeze",
                server.uri()
            )
        );
        assert_eq!(install.ok(Method::GET, "/v1/flags", None).await, before);
        assert_eq!(asked(&server).await.len(), 2, "{denied:?}");
        let recorded: Vec<Value> = install
            .log()
            .await
            .into_iter()
            .filter(|(action, _)| action == "deny_change")
            .map(|(_, detail)| detail["flag"].clone())
            .collect();
        assert_eq!(recorded, denied, "{denied:?}");
    }
}

#[tokio::test]
async fn previewing_a_change_asks_no_hook() {
    let server = denying().await;
    let install = Install::new().await;
    install.flag("radio").await;
    install.hook(&server.uri(), 1000, "deny").await;
    let before = install.log().await;

    for change in [
        json!({"change": "set", "value": "on"}),
        json!({"change": "set", "value": "25%"}),
        json!({"change": "limits", "hardware": ["A"]}),
        json!({"change": "retry"}),
        json!({"change": "close", "outcome": "kept"}),
        json!({"change": "close", "outcome": "dropped"}),
        json!({"change": "reopen"}),
        json!({"change": "delete"}),
    ] {
        let path = "/v1/flags/radio/preview";
        install.ok(Method::POST, path, Some(change)).await;
    }
    install
        .ok(Method::PUT, "/v1/flags/radio/disable", None)
        .await;
    let enable = json!({"change": "enable"});
    install
        .ok(Method::POST, "/v1/flags/radio/preview", Some(enable))
        .await;

    assert_eq!(asked(&server).await, Vec::<Value>::new());
    assert_eq!(install.log().await.len(), before.len() + 1);
}

/// `radio`, the device "d1" with no value for `tier`, which must be known, and the group
/// `vip` of `tier=vip`. "d1" is listed in the group `testers`.
async fn unknown_tier(install: &Install) {
    install.flag("radio").await;
    let pool = database::pool(test_database::database(install.dir.path()))
        .await
        .unwrap();
    iof_server::sets::check_in(&pool, None, "default", "d1", None, NOW)
        .await
        .unwrap();
    let field = json!({"on": "device", "name": "tier", "must_be_known": true});
    install.ok(Method::POST, "/v1/fields", Some(field)).await;
    for group in ["testers", "vip"] {
        install
            .ok(Method::POST, "/v1/groups", Some(json!({"name": group})))
            .await;
    }
    install
        .ok(
            Method::PUT,
            "/v1/groups/testers/devices",
            Some(json!({"devices": ["d1"]})),
        )
        .await;
    install
        .ok(
            Method::PUT,
            "/v1/groups/vip/match",
            Some(json!({"match": {"tier": "vip"}})),
        )
        .await;
}

/// Removing the off of a group of a marked field turns on a device with no value through a
/// group the two share no known member of.
#[tokio::test]
async fn removing_a_setting_that_holds_off_devices_with_no_value_is_asked_about() {
    for (vip, testers) in [("off", "on"), ("99%", "100%")] {
        let install = Install::new().await;
        unknown_tier(&install).await;
        install.set("groups/testers", testers).await;
        install.set("groups/vip", vip).await;
        let server = denying().await;
        install.hook(&server.uri(), 5000, "allow").await;

        let (status, answer) = install.set("groups/vip", "unset").await;

        assert_eq!(status, StatusCode::FORBIDDEN, "{vip}: {answer}");
        assert_eq!(asked(&server).await.len(), 1, "{vip}");
    }
}

#[tokio::test]
async fn removing_a_hold_that_turns_nothing_on_is_not_asked_about() {
    let install = Install::new().await;
    unknown_tier(&install).await;
    install.set("groups/vip", "off").await;
    let server = denying().await;
    install.hook(&server.uri(), 5000, "allow").await;

    let (status, answer) = install.set("groups/vip", "unset").await;

    assert_eq!(status, StatusCode::NO_CONTENT, "{answer}");
    assert_eq!(asked(&server).await.len(), 0);
}

/// A device's own "on" turns it on where a missing value holds it off, though all devices
/// are on.
#[tokio::test]
async fn turning_on_a_device_held_off_by_a_missing_value_is_asked_about() {
    let file = json!({"version": 1, "flags": [
        {"name": "radio", "settings": {"devices": {"d1": "on"}}}
    ]});
    for import in [false, true] {
        let install = Install::new().await;
        unknown_tier(&install).await;
        install.set("all", "on").await;
        install.set("groups/vip", "off").await;
        let server = denying().await;
        install.hook(&server.uri(), 5000, "allow").await;

        let (status, answer) = if import {
            install
                .send(Method::POST, "/v1/import", Some(file.clone()))
                .await
        } else {
            install.set("devices/d1", "on").await
        };

        assert_eq!(status, StatusCode::FORBIDDEN, "{import}: {answer}");
        assert_eq!(asked(&server).await.len(), 1, "{import}");
    }
}
