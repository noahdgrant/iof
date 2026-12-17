//! Narrowing the limits of many flags at once (IOF-370 to IOF-373). See "Narrowing limits"
//! in `design/server.md`. The decision hooks listen on a local port.

use iof_server_test_support::database as test_database;

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use serde_json::{Value, json};
use tower::ServiceExt;
use wiremock::{Mock, MockServer, ResponseTemplate, matchers};

use iof_protocol::report::{Declared, Full, Report};
use iof_server::decision_hooks::Settings;
use iof_server::keys;
use iof_server::{api, database, projects};

/// The clock's reading in every test, in Unix milliseconds.
const NOW: i64 = 1_764_633_600_000;

const NARROW: &str = "/v1/flag-limits/narrowing";
const PREVIEW: &str = "/v1/flag-limits/narrowing/preview";

struct Install {
    _dir: tempfile::TempDir,
    pool: sqlx::AnyPool,
    router: Router,
    root: String,
}

impl Install {
    async fn new() -> Self {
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
        let router = api::router_deciding(
            pool.clone(),
            false,
            Arc::new(|| NOW),
            Vec::new(),
            Settings {
                allow_http: true,
                request_timeout: None,
                first_wait: Duration::ZERO,
            },
        );
        Self {
            _dir: dir,
            pool,
            router,
            root,
        }
    }

    async fn call(
        &self,
        token: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {token}"))
            .header("IoF-Project", "default")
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

    async fn send(&self, method: Method, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        self.call(&self.root, method, path, body).await
    }

    async fn ok(&self, method: Method, path: &str, body: Option<Value>) -> Value {
        let (status, answer) = self.send(method.clone(), path, body).await;
        assert!(status.is_success(), "{method} {path}: {status} {answer}");
        answer
    }

    /// The token of a new operator key with `access`, such as `{"role": "viewer"}`.
    async fn key(&self, name: &str, access: Value) -> String {
        let mut body = json!({"name": name, "kind": "operator"});
        body.as_object_mut()
            .unwrap()
            .extend(access.as_object().unwrap().clone());
        let made = self.ok(Method::POST, "/v1/keys", Some(body)).await;
        made["key"].as_str().unwrap().to_owned()
    }

    /// Creates `flag` with `limits`.
    async fn flag(&self, flag: &str, limits: Value) {
        let body = json!({"name": flag, "limits": limits});
        self.ok(Method::POST, "/v1/flags", Some(body)).await;
    }

    /// Each flag's limits, by name.
    async fn limits(&self) -> Vec<(String, Value)> {
        let flags = self.ok(Method::GET, "/v1/flags", None).await;
        flags["flags"]
            .as_array()
            .unwrap()
            .iter()
            .map(|flag| {
                (
                    flag["name"].as_str().unwrap().to_owned(),
                    flag["limits"].clone(),
                )
            })
            .collect()
    }

    /// The names of the flags a narrowing by `select` changed.
    async fn narrowed(&self, select: Value) -> Vec<String> {
        let body = json!({"flags": select, "limits": {"firmware": [{"min": "2.1.0"}]}});
        let answer = self.ok(Method::POST, NARROW, Some(body)).await;
        answer["flags"]
            .as_array()
            .unwrap()
            .iter()
            .map(|flag| flag["flag"].as_str().unwrap().to_owned())
            .collect()
    }

    /// The change log's entries as action and detail.
    async fn log(&self, query: &str) -> Vec<(String, Value)> {
        let path = format!("/v1/change-log{query}");
        self.ok(Method::GET, &path, None).await["entries"]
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

    /// `device` checks in with firmware `version` that declares `flags`.
    async fn device(&self, device: &str, version: &str, flags: &[&str]) {
        let report = Report {
            version: (1, 0),
            device_id: device.to_owned(),
            sequence: 1,
            held_set: None,
            full: Some(Full {
                firmware_version: version.to_owned(),
                hardware_revision: "B".to_owned(),
                declared: flags
                    .iter()
                    .map(|name| Declared {
                        name: (*name).to_owned(),
                        restart: false,
                    })
                    .collect(),
            }),
            states: Vec::new(),
            refusal: None,
            key_ids: Some(vec![1]),
            fields: None,
            take: None,
        };
        iof_server::sets::check_in(&self.pool, None, "default", device, Some(&report), NOW)
            .await
            .unwrap();
    }
}

fn no_limits() -> Value {
    json!({"firmware": [], "hardware": []})
}

fn from(min: &str) -> Value {
    json!({"firmware": [{"min": min}], "hardware": []})
}

/// IOF-371: each selector chooses its flags, and several given together must all hold.
#[tokio::test]
async fn each_selector_chooses_the_flags_it_names() {
    let install = Install::new().await;
    for flag in ["radio-a", "radio-b", "screen", "kept-one", "fielded"] {
        install.flag(flag, json!({})).await;
    }
    install
        .ok(
            Method::POST,
            "/v1/flag-templates",
            Some(json!({"name": "radio"})),
        )
        .await;
    install
        .ok(
            Method::POST,
            "/v1/flags",
            Some(json!({"name": "templated", "template": "radio"})),
        )
        .await;
    install
        .ok(
            Method::PUT,
            "/v1/flags/kept-one/state",
            Some(json!({"state": "kept"})),
        )
        .await;
    install
        .ok(
            Method::POST,
            "/v1/fields",
            Some(json!({"on": "flag", "name": "ticket"})),
        )
        .await;
    install
        .ok(
            Method::PUT,
            "/v1/flags/fielded/fields",
            Some(json!({"fields": {"ticket": "UI-12"}})),
        )
        .await;
    let team = install
        .ok(Method::POST, "/v1/teams", Some(json!({"name": "radio"})))
        .await["id"]
        .as_i64()
        .unwrap();
    let path = format!("/v1/flags/screen/owners/team/{team}");
    install.ok(Method::PUT, &path, None).await;

    assert_eq!(
        install.narrowed(json!({"name": "radio-*"})).await,
        ["radio-a", "radio-b"]
    );
    assert_eq!(
        install.narrowed(json!({"state": "kept"})).await,
        ["kept-one"]
    );
    assert_eq!(
        install.narrowed(json!({"template": "radio"})).await,
        ["templated"]
    );
    assert_eq!(
        install
            .narrowed(json!({"owner": format!("team:{team}")}))
            .await,
        ["screen"]
    );
    assert_eq!(
        install.narrowed(json!({"field": "ticket=UI-12"})).await,
        ["fielded"]
    );
    assert_eq!(
        install
            .narrowed(json!({"names": ["screen", "radio-b"]}))
            .await,
        ["radio-b", "screen"]
    );
    assert_eq!(
        install
            .narrowed(json!({"name": "*e*", "state": "active"}))
            .await,
        ["fielded", "screen", "templated"]
    );
    assert_eq!(install.narrowed(json!({"all": true})).await.len(), 6);
    for (flag, limits) in install.limits().await {
        assert_eq!(limits, from("2.1.0"), "{flag}");
    }

    // A flag created afterwards has its own limits.
    install.flag("later", json!({})).await;
    let limits = install.limits().await;
    let later = limits.iter().find(|(flag, _)| flag == "later").unwrap();
    assert_eq!(later.1, no_limits());
}

/// IOF-371: a selector that is empty, chooses nothing or names a flag that is not there is
/// refused, as are limits that would narrow nothing.
#[tokio::test]
async fn a_narrowing_that_chooses_or_narrows_nothing_is_refused() {
    let install = Install::new().await;
    install.flag("radio", json!({})).await;
    let by = json!({"firmware": [{"min": "2.1.0"}]});
    for (flags, limits, status) in [
        (json!({}), by.clone(), StatusCode::BAD_REQUEST),
        (json!({"all": true}), json!({}), StatusCode::BAD_REQUEST),
        (
            json!({"name": "screen-*"}),
            by.clone(),
            StatusCode::NOT_FOUND,
        ),
        (
            json!({"names": ["radio", "gone"]}),
            by.clone(),
            StatusCode::NOT_FOUND,
        ),
        (
            json!({"state": "lost"}),
            by.clone(),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"owner": "team"}),
            by.clone(),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"field": "ticket"}),
            by.clone(),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"all": true}),
            json!({"firmware": [{"min": "two"}]}),
            StatusCode::BAD_REQUEST,
        ),
    ] {
        let body = json!({"flags": flags, "limits": limits});
        for path in [NARROW, PREVIEW] {
            let (got, answer) = install.send(Method::POST, path, Some(body.clone())).await;
            assert_eq!(got, status, "{path} {body}: {answer}");
        }
    }
    assert_eq!(install.limits().await, [("radio".to_owned(), no_limits())]);
}

/// IOF-370, IOF-371: it only narrows, and it is refused whole, naming each flag that would
/// be left nowhere to run.
#[tokio::test]
async fn it_narrows_only_and_is_refused_whole_when_a_flag_would_run_nowhere() {
    let install = Install::new().await;
    install.flag("free", json!({})).await;
    install.flag("from-one", from("1.0.0")).await;
    install.flag("from-three", from("3.0.0")).await;
    install
        .flag("nightly", json!({"firmware": [{"exact": "nightly-7"}]}))
        .await;
    install
        .flag(
            "one-x",
            json!({"firmware": [{"min": "1.0.0", "max": "1.9.9"}]}),
        )
        .await;
    install.flag("board-a", json!({"hardware": ["A"]})).await;

    let body = json!({"flags": {"all": true},
        "limits": {"firmware": [{"min": "2.1.0"}], "hardware": ["B"]}});
    for path in [NARROW, PREVIEW] {
        let (status, answer) = install.send(Method::POST, path, Some(body.clone())).await;
        assert_eq!(status, StatusCode::CONFLICT, "{path}: {answer}");
        assert_eq!(
            answer["flags"],
            json!(["board-a", "nightly", "one-x"]),
            "{answer}"
        );
        let error = answer["error"].as_str().unwrap();
        for said in [
            "\"board-a\" would leave it no hardware revision",
            "\"nightly\" would leave it no firmware version to run on",
            "\"one-x\" would leave it no firmware version to run on",
        ] {
            assert!(error.contains(said), "{error}");
        }
    }
    let before = install.limits().await;
    assert_eq!(
        before[0],
        (
            "board-a".to_owned(),
            json!({"firmware": [], "hardware": ["A"]})
        )
    );
    assert!(install.log("?action=narrow_limits").await.is_empty());

    install
        .ok(
            Method::POST,
            NARROW,
            Some(
                json!({"flags": {"names": ["free", "from-one", "from-three"]},
                "limits": {"firmware": [{"min": "2.1.0"}]}}),
            ),
        )
        .await;
    let after: Vec<(String, Value)> = install
        .limits()
        .await
        .into_iter()
        .filter(|(flag, _)| flag.starts_with("f"))
        .collect();
    assert_eq!(
        after,
        [
            ("free".to_owned(), from("2.1.0")),
            ("from-one".to_owned(), from("2.1.0")),
            ("from-three".to_owned(), from("3.0.0")),
        ]
    );
}

/// IOF-98, IOF-372: a flag limited by a range end of four numbers is off on every agent
/// before [2, 1], which can't be sent it. Narrowing it to ends such an agent can be sent
/// would turn it on there, so it is refused, naming the flag, and nothing is narrowed.
#[tokio::test]
async fn a_narrowing_that_older_agents_could_be_sent_is_refused() {
    let install = Install::new().await;
    let long = json!({"firmware": [{"min": "1.0.0", "max": "1.2.3.4"}]});
    install.flag("long-end", long.clone()).await;

    let body = json!({"flags": {"all": true}, "limits": {"firmware": [{"max": "1.2.0"}]}});
    for path in [NARROW, PREVIEW] {
        let (status, answer) = install.send(Method::POST, path, Some(body.clone())).await;
        assert_eq!(status, StatusCode::CONFLICT, "{path}: {answer}");
        assert_eq!(answer["flags"], json!(["long-end"]), "{answer}");
        let error = answer["error"].as_str().unwrap();
        assert!(
            error.contains("\"long-end\" would let agents before protocol version [2, 1] run it"),
            "{error}"
        );
    }
    assert_eq!(
        install.limits().await[0],
        (
            "long-end".to_owned(),
            json!({"firmware": long["firmware"], "hardware": []})
        )
    );
}

/// IOF-372: it needs flags.limits, no limit to groups, and ownership of every flag chosen.
#[tokio::test]
async fn it_needs_the_permission_for_every_flag_and_no_limit_to_groups() {
    let install = Install::new().await;
    install
        .ok(Method::POST, "/v1/groups", Some(json!({"name": "beta"})))
        .await;
    let viewer = install.key("v", json!({"role": "viewer"})).await;
    let operator = install.key("o", json!({"role": "operator"})).await;
    let limited = install
        .key("g", json!({"role": "operator", "groups": ["beta"]}))
        .await;
    let owner = install
        .key("own", json!({"role": "operator", "own_flags": true}))
        .await;
    install.flag("theirs", json!({})).await;
    install.flag("others", json!({})).await;
    let (status, _) = install
        .call(
            &owner,
            Method::POST,
            "/v1/flags",
            Some(json!({"name": "mine"})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let body = json!({"flags": {"all": true}, "limits": {"hardware": ["B"]}});

    for (token, status) in [
        (&viewer, StatusCode::FORBIDDEN),
        (&limited, StatusCode::FORBIDDEN),
        (&owner, StatusCode::FORBIDDEN),
    ] {
        for path in [PREVIEW, NARROW] {
            let (got, answer) = install
                .call(token, Method::POST, path, Some(body.clone()))
                .await;
            assert_eq!(got, status, "{path}: {answer}");
        }
    }
    let (_, answer) = install
        .call(&owner, Method::POST, NARROW, Some(body.clone()))
        .await;
    assert_eq!(answer["flags"], json!(["others", "theirs"]), "{answer}");
    let error = answer["error"].as_str().unwrap();
    assert!(error.contains("\"others\", \"theirs\""), "{error}");
    for (flag, limits) in install.limits().await {
        assert_eq!(limits, no_limits(), "{flag}");
    }

    let mine = json!({"flags": {"names": ["mine"]}, "limits": {"hardware": ["B"]}});
    let (status, answer) = install.call(&owner, Method::POST, NARROW, Some(mine)).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let (status, answer) = install
        .call(&operator, Method::POST, NARROW, Some(body.clone()))
        .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let (status, answer) = install.send(Method::POST, NARROW, Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
}

/// IOF-372: no decision hook is asked, and one entry of the change log names each flag with
/// its limits before and after.
#[tokio::test]
async fn it_is_never_asked_and_is_logged_as_one_entry() {
    let install = Install::new().await;
    let denying = MockServer::start().await;
    Mock::given(matchers::method("POST"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"allow": false, "reason": "no"})),
        )
        .mount(&denying)
        .await;
    install.flag("radio", from("1.0.0")).await;
    install.flag("screen", json!({})).await;
    let body = json!({"url": denying.uri(), "timeout_ms": 30000, "on_no_answer": "deny"});
    install
        .ok(Method::POST, "/v1/decision-hooks", Some(body))
        .await;

    let body = json!({"flags": {"all": true}, "limits": {"firmware": [{"min": "2.1.0"}]}});
    let answer = install.ok(Method::POST, NARROW, Some(body)).await;
    assert!(denying.received_requests().await.unwrap().is_empty());
    let changes = json!([
        {"flag": "radio", "before": {"firmware": [{"min": "1.0.0"}]},
         "after": {"firmware": [{"min": "2.1.0"}]}},
        {"flag": "screen", "before": {}, "after": {"firmware": [{"min": "2.1.0"}]}},
    ]);
    assert_eq!(answer["flags"], changes);

    let log = install.log("?action=narrow_limits").await;
    assert_eq!(
        log,
        [(
            "narrow_limits".to_owned(),
            json!({"flags": ["radio", "screen"], "limits": {"firmware": [{"min": "2.1.0"}]},
                "changes": changes}),
        )]
    );
    let of_radio = install.log("?flag=radio").await;
    let narrowed = of_radio
        .iter()
        .find(|(action, _)| action == "narrow_limits")
        .unwrap();
    assert_eq!(narrowed.1["flags"], json!(["radio"]));
    assert_eq!(narrowed.1["changes"], json!([changes[0]]));
    let flag = install.ok(Method::GET, "/v1/flags/screen", None).await;
    assert_eq!(flag["last_change"]["action"], "narrow_limits", "{flag}");
}

/// IOF-320, IOF-372: a dry run counts what the change does to devices, as the preview of one
/// flag's limits does, and changes and logs nothing.
#[tokio::test]
async fn a_dry_run_counts_what_it_would_do_and_changes_nothing() {
    let install = Install::new().await;
    install.flag("radio", json!({})).await;
    install.flag("screen", json!({})).await;
    for flag in ["radio", "screen"] {
        let path = format!("/v1/flags/{flag}/settings/all");
        install
            .ok(Method::PUT, &path, Some(json!({"value": "on"})))
            .await;
    }
    install.device("d1", "1.0.0", &["radio", "screen"]).await;
    install.device("d2", "1.5.0", &["radio"]).await;
    install.device("d3", "2.2.0", &["radio", "screen"]).await;
    let limits = json!({"firmware": [{"min": "2.1.0"}]});
    let body = json!({"flags": {"all": true}, "limits": limits});
    let log = install.log("").await.len();

    let preview = install.ok(Method::POST, PREVIEW, Some(body.clone())).await;
    assert_eq!(preview["devices"], 3, "{preview}");
    let flags = preview["flags"].as_array().unwrap();
    assert_eq!(flags.len(), 2);
    for (flag, turns_off) in [("radio", 2), ("screen", 1)] {
        let one = flags.iter().find(|one| one["flag"] == flag).unwrap();
        assert_eq!(one["after"], limits, "{one}");
        assert_eq!(one["effect"]["turns_off"], turns_off, "{one}");
        assert_eq!(one["effect"]["turns_on"], 0, "{one}");
        let path = format!("/v1/flags/{flag}/preview");
        let single = json!({"change": "limits", "firmware": [{"min": "2.1.0"}]});
        let alone = install.ok(Method::POST, &path, Some(single)).await;
        assert_eq!(one["effect"], alone["effect"], "{flag}");
    }
    assert_eq!(install.log("").await.len(), log);
    for (flag, limits) in install.limits().await {
        assert_eq!(limits, no_limits(), "{flag}");
    }

    // Without devices.read there are no counts.
    install
        .ok(
            Method::POST,
            "/v1/roles",
            Some(json!({"name": "limiter", "permissions": ["flags.limits"]})),
        )
        .await;
    let limiter = install.key("l", json!({"role": "limiter"})).await;
    let (status, preview) = install
        .call(&limiter, Method::POST, PREVIEW, Some(body))
        .await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert!(preview.get("devices").is_none(), "{preview}");
    assert!(preview["flags"][0].get("effect").is_none(), "{preview}");
}
