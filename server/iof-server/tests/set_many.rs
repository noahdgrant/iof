//! Setting one setting on many flags at once (IOF-389 to IOF-391). See "Setting many flags"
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

const SET: &str = "/v1/flag-settings";
const PREVIEW: &str = "/v1/flag-settings/preview";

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

    async fn flag(&self, flag: &str) {
        let body = json!({"name": flag});
        self.ok(Method::POST, "/v1/flags", Some(body)).await;
    }

    async fn group(&self, group: &str, devices: &[&str]) {
        let body = json!({"name": group});
        self.ok(Method::POST, "/v1/groups", Some(body)).await;
        let path = format!("/v1/groups/{group}/devices");
        let body = json!({"devices": devices});
        self.ok(Method::PUT, &path, Some(body)).await;
    }

    /// Sets `flag` to `value` at `level`, such as `all` or `groups/beta`, one flag alone.
    async fn set(&self, flag: &str, level: &str, value: &str) {
        let path = format!("/v1/flags/{flag}/settings/{level}");
        let body = json!({"value": value});
        self.ok(Method::PUT, &path, Some(body)).await;
    }

    /// Each flag's settings, by name.
    async fn settings(&self) -> Vec<(String, Value)> {
        let flags = self.ok(Method::GET, "/v1/flags", None).await;
        flags["flags"]
            .as_array()
            .unwrap()
            .iter()
            .map(|flag| {
                (
                    flag["name"].as_str().unwrap().to_owned(),
                    flag["settings"].clone(),
                )
            })
            .collect()
    }

    /// The setting of each flag for `group`, by name.
    async fn of_group(&self, group: &str) -> Vec<(String, Value)> {
        self.settings()
            .await
            .into_iter()
            .map(|(flag, settings)| (flag, settings["groups"][group].clone()))
            .collect()
    }

    /// The names of the flags that setting `beta` off on `select` changed.
    async fn chosen(&self, select: Value) -> Vec<String> {
        let body = json!({"flags": select, "group": "beta", "value": "off"});
        let answer = self.ok(Method::POST, SET, Some(body)).await;
        names(&answer["flags"])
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

    /// A decision hook that allows or denies every change, and what it is asked.
    async fn hook(&self, allow: bool) -> MockServer {
        let service = MockServer::start().await;
        let answer = json!({"allow": allow, "reason": "release freeze"});
        Mock::given(matchers::method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(answer))
            .mount(&service)
            .await;
        let body = json!({"url": service.uri(), "timeout_ms": 30000, "on_no_answer": "deny"});
        self.ok(Method::POST, "/v1/decision-hooks", Some(body))
            .await;
        service
    }

    /// `device` checks in with firmware 1.0.0 that declares `flags`.
    async fn device(&self, device: &str, flags: &[&str]) {
        let report = Report {
            version: (1, 0),
            device_id: device.to_owned(),
            sequence: 1,
            held_set: None,
            full: Some(Full {
                firmware_version: "1.0.0".to_owned(),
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

/// The `flag` of each item of `list`.
fn names(list: &Value) -> Vec<String> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|one| one["flag"].as_str().unwrap().to_owned())
        .collect()
}

/// The flags of the hook's questions, in the order asked.
async fn asked(service: &MockServer) -> Vec<String> {
    let mut flags: Vec<String> = service
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|request| {
            let question: Value = serde_json::from_slice(&request.body).unwrap();
            assert_eq!(question["type"], "flag.setting_set", "{question}");
            question["data"]["flag"].as_str().unwrap().to_owned()
        })
        .collect();
    flags.sort();
    flags
}

/// IOF-389: the selector of narrowing chooses the flags, and each chosen flag gets the
/// setting, for all devices, a group or one device.
#[tokio::test]
async fn the_selector_chooses_the_flags_and_each_gets_the_setting() {
    let install = Install::new().await;
    install.group("beta", &[]).await;
    for flag in ["radio-a", "radio-b", "screen", "kept-one"] {
        install.flag(flag).await;
    }
    let template = json!({"name": "radio"});
    install
        .ok(Method::POST, "/v1/flag-templates", Some(template))
        .await;
    let templated = json!({"name": "templated", "template": "radio"});
    install.ok(Method::POST, "/v1/flags", Some(templated)).await;
    let kept = json!({"state": "kept"});
    install
        .ok(Method::PUT, "/v1/flags/kept-one/state", Some(kept))
        .await;

    assert_eq!(
        install.chosen(json!({"name": "radio-*"})).await,
        ["radio-a", "radio-b"]
    );
    assert_eq!(
        install
            .chosen(json!({"template": "radio", "state": "active"}))
            .await,
        ["templated"]
    );
    assert_eq!(
        install.chosen(json!({"names": ["screen"]})).await,
        ["screen"]
    );
    for (flag, setting) in install.of_group("beta").await {
        let expected = if flag == "kept-one" {
            Value::Null
        } else {
            json!("off")
        };
        assert_eq!(setting, expected, "{flag}");
    }

    let body = json!({"flags": {"state": "active"}, "value": "25%"});
    install.ok(Method::POST, SET, Some(body)).await;
    let body = json!({"flags": {"names": ["screen"]}, "device": "d1", "value": "on"});
    install.ok(Method::POST, SET, Some(body)).await;
    for (flag, settings) in install.settings().await {
        if flag == "kept-one" {
            continue;
        }
        assert_eq!(settings["all_devices"], "25%", "{flag}");
        let device = if flag == "screen" {
            json!({"d1": "on"})
        } else {
            json!({})
        };
        assert_eq!(settings["devices"], device, "{flag}");
    }

    // A flag created afterwards has its own settings.
    install.flag("later").await;
    let settings = install.settings().await;
    let later = settings.iter().find(|(flag, _)| flag == "later").unwrap();
    assert_eq!(later.1["groups"], json!({}));
    assert_eq!(later.1["all_devices"], Value::Null);
}

/// IOF-389: a selector that chooses nothing, a closed flag, a target that is not there and a
/// setting the target can't take are refused, and nothing is set.
#[tokio::test]
async fn a_change_that_chooses_wrongly_is_refused_and_sets_nothing() {
    let install = Install::new().await;
    install.group("beta", &[]).await;
    install.flag("radio").await;
    install.flag("closed").await;
    let dropped = json!({"state": "dropped"});
    install
        .ok(Method::PUT, "/v1/flags/closed/state", Some(dropped))
        .await;
    let all = json!({"all": true});
    let radio = json!({"names": ["radio"]});
    for (body, status) in [
        (
            json!({"flags": {}, "value": "off"}),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"flags": {"name": "screen-*"}, "value": "off"}),
            StatusCode::NOT_FOUND,
        ),
        (
            json!({"flags": {"names": ["radio", "gone"]}, "value": "off"}),
            StatusCode::NOT_FOUND,
        ),
        (
            json!({"flags": radio, "group": "gone", "value": "off"}),
            StatusCode::NOT_FOUND,
        ),
        (
            json!({"flags": radio, "group": "beta", "device": "d1", "value": "off"}),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"flags": radio, "device": "d1", "value": "25%"}),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"flags": radio, "value": "unset", "skip_set": true}),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"flags": radio, "value": "sometimes"}),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"flags": all, "group": "beta", "value": "off"}),
            StatusCode::CONFLICT,
        ),
    ] {
        for path in [SET, PREVIEW] {
            let (got, answer) = install.send(Method::POST, path, Some(body.clone())).await;
            assert_eq!(got, status, "{path} {body}: {answer}");
            if status == StatusCode::CONFLICT {
                assert_eq!(answer["flags"], json!(["closed"]), "{answer}");
                let error = answer["error"].as_str().unwrap();
                assert!(error.contains("\"closed\""), "{error}");
            }
        }
    }
    for (flag, settings) in install.settings().await {
        assert_eq!(settings["groups"], json!({}), "{flag}");
        assert_eq!(settings["all_devices"], Value::Null, "{flag}");
    }
    assert!(install.log("?action=set_settings").await.is_empty());
}

/// IOF-389: with `skip_set`, a flag that has a setting of its own for the target keeps it,
/// and the answer names it with that setting.
#[tokio::test]
async fn skip_set_leaves_a_flag_that_has_its_own_setting_for_the_target() {
    let install = Install::new().await;
    install.group("beta", &[]).await;
    for flag in ["radio", "screen", "sound"] {
        install.flag(flag).await;
    }
    install.set("screen", "groups/beta", "on").await;
    install.set("sound", "all", "on").await;

    let body = json!({"flags": {"all": true}, "group": "beta", "value": "off", "skip_set": true});
    let preview = install.ok(Method::POST, PREVIEW, Some(body.clone())).await;
    let answer = install.ok(Method::POST, SET, Some(body)).await;
    for answer in [&preview, &answer] {
        assert_eq!(names(&answer["flags"]), ["radio", "sound"], "{answer}");
        assert_eq!(
            answer["skipped"],
            json!([{"flag": "screen", "setting": "on"}]),
            "{answer}"
        );
    }
    assert_eq!(
        install.of_group("beta").await,
        [
            ("radio".to_owned(), json!("off")),
            ("screen".to_owned(), json!("on")),
            ("sound".to_owned(), json!("off")),
        ]
    );

    // Without it, every chosen flag gets the setting.
    let body = json!({"flags": {"all": true}, "group": "beta", "value": "off"});
    let answer = install.ok(Method::POST, SET, Some(body)).await;
    assert_eq!(answer["skipped"], json!([]), "{answer}");
    assert_eq!(
        answer["flags"][1],
        json!({"flag": "screen", "before": "on", "after": "off"})
    );
    for (flag, setting) in install.of_group("beta").await {
        assert_eq!(setting, "off", "{flag}");
    }
}

/// IOF-224, IOF-390: a change that turns no device on is asked of no hook, even one that
/// denies everything.
#[tokio::test]
async fn a_change_that_turns_no_device_on_is_never_asked() {
    let install = Install::new().await;
    install.group("beta", &["d1"]).await;
    for flag in ["radio", "screen"] {
        install.flag(flag).await;
        install.set(flag, "all", "on").await;
    }
    let service = install.hook(false).await;

    for body in [
        json!({"flags": {"all": true}, "group": "beta", "value": "off"}),
        json!({"flags": {"all": true}, "value": "10%"}),
        json!({"flags": {"all": true}, "value": "unset"}),
    ] {
        let (status, answer) = install.send(Method::POST, SET, Some(body.clone())).await;
        assert_eq!(status, StatusCode::OK, "{body}: {answer}");
    }
    assert!(asked(&service).await.is_empty());
}

/// IOF-390: a change that can turn devices on is asked flag by flag, as an import's changes
/// are, and one denial refuses the whole change.
#[tokio::test]
async fn a_change_that_can_turn_devices_on_is_asked_flag_by_flag() {
    let install = Install::new().await;
    install.group("beta", &["d1"]).await;
    for flag in ["radio", "screen", "sound"] {
        install.flag(flag).await;
    }
    // On already for the group's members, so setting it on there turns nobody on.
    install.set("sound", "all", "on").await;
    let service = install.hook(false).await;

    let body = json!({"flags": {"all": true}, "group": "beta", "value": "on"});
    let (status, answer) = install.send(Method::POST, SET, Some(body.clone())).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
    let error = answer["error"].as_str().unwrap();
    assert!(error.contains("release freeze"), "{error}");
    assert_eq!(asked(&service).await, ["radio", "screen"]);
    for (flag, setting) in install.of_group("beta").await {
        assert_eq!(setting, Value::Null, "{flag}");
    }
    let log = install.log("?action=deny_change").await;
    assert_eq!(log.len(), 2, "{log:?}");
    assert!(install.log("?action=set_settings").await.is_empty());

    let allowing = Install::new().await;
    allowing.group("beta", &["d1"]).await;
    for flag in ["radio", "screen"] {
        allowing.flag(flag).await;
    }
    let service = allowing.hook(true).await;
    allowing.ok(Method::POST, SET, Some(body)).await;
    assert_eq!(asked(&service).await, ["radio", "screen"]);
    for (flag, setting) in allowing.of_group("beta").await {
        assert_eq!(setting, "on", "{flag}");
    }
}

/// IOF-390: it needs what setting each flag alone needs. A caller limited to groups sets only
/// its own, and one limited to its own flags is refused the whole change when it chooses
/// a flag it does not own, naming those flags.
#[tokio::test]
async fn it_needs_what_each_flag_alone_needs() {
    let install = Install::new().await;
    install.group("beta", &[]).await;
    install.group("gamma", &[]).await;
    let viewer = install.key("v", json!({"role": "viewer"})).await;
    let limited = install
        .key("g", json!({"role": "operator", "groups": ["beta"]}))
        .await;
    let owner = install
        .key("own", json!({"role": "operator", "own_flags": true}))
        .await;
    install.flag("theirs").await;
    install.flag("others").await;
    let (status, _) = install
        .call(
            &owner,
            Method::POST,
            "/v1/flags",
            Some(json!({"name": "mine"})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let beta = json!({"flags": {"all": true}, "group": "beta", "value": "off"});
    let gamma = json!({"flags": {"all": true}, "group": "gamma", "value": "off"});
    let every = json!({"flags": {"all": true}, "value": "off"});

    for (token, body) in [
        (&viewer, &beta),
        (&limited, &gamma),
        (&limited, &every),
        (&owner, &beta),
    ] {
        for path in [PREVIEW, SET] {
            let (got, answer) = install
                .call(token, Method::POST, path, Some(body.clone()))
                .await;
            assert_eq!(got, StatusCode::FORBIDDEN, "{path} {body}: {answer}");
        }
    }
    let (_, answer) = install
        .call(&owner, Method::POST, SET, Some(beta.clone()))
        .await;
    assert_eq!(answer["flags"], json!(["others", "theirs"]), "{answer}");
    let error = answer["error"].as_str().unwrap();
    assert!(error.contains("\"others\", \"theirs\""), "{error}");
    for (flag, settings) in install.settings().await {
        assert_eq!(settings["groups"], json!({}), "{flag}");
    }

    let mine = json!({"flags": {"names": ["mine"]}, "group": "beta", "value": "off"});
    let (status, answer) = install.call(&owner, Method::POST, SET, Some(mine)).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let (status, answer) = install.call(&limited, Method::POST, SET, Some(beta)).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    for (flag, setting) in install.of_group("beta").await {
        assert_eq!(setting, "off", "{flag}");
    }
}

/// IOF-390: one entry of the change log names each flag with its setting before and after,
/// and each flag's `flag.setting_set` event is sent as for a change to it alone.
#[tokio::test]
async fn it_is_logged_as_one_entry_and_told_flag_by_flag() {
    let install = Install::new().await;
    install.group("beta", &[]).await;
    install.flag("radio").await;
    install.flag("screen").await;
    install.set("radio", "groups/beta", "on").await;
    let hook = json!({"url": "https://hooks.example.net", "events": ["flag.setting_set"]});
    install.ok(Method::POST, "/v1/webhooks", Some(hook)).await;

    let body = json!({"flags": {"all": true}, "group": "beta", "value": "off"});
    let answer = install.ok(Method::POST, SET, Some(body)).await;
    let changes = json!([
        {"flag": "radio", "before": "on", "after": "off"},
        {"flag": "screen", "before": "unset", "after": "off"},
    ]);
    assert_eq!(answer["flags"], changes);

    let log = install.log("?action=set_settings").await;
    assert_eq!(
        log,
        [(
            "set_settings".to_owned(),
            json!({"flags": ["radio", "screen"], "scope": "group", "group": "beta",
                "value": "off", "changes": changes, "skipped": []}),
        )]
    );
    let of_radio = install.log("?flag=radio").await;
    let set = of_radio
        .iter()
        .find(|(action, _)| action == "set_settings")
        .unwrap();
    assert_eq!(set.1["flags"], json!(["radio"]));
    assert_eq!(set.1["changes"], json!([changes[0]]));
    let flag = install.ok(Method::GET, "/v1/flags/screen", None).await;
    assert_eq!(flag["last_change"]["action"], "set_settings", "{flag}");

    let queued = install
        .ok(Method::GET, "/v1/webhooks/1/deliveries", None)
        .await;
    let told: Vec<&str> = queued["deliveries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|delivery| delivery["type"].as_str().unwrap())
        .collect();
    // One for each flag of the change.
    assert_eq!(told, ["flag.setting_set"; 2]);
}

/// IOF-320, IOF-390: a dry run counts what the change does to each flag's devices, as the
/// preview of one flag's setting does, and changes and logs nothing.
#[tokio::test]
async fn a_dry_run_counts_what_it_would_do_and_changes_nothing() {
    let install = Install::new().await;
    install.group("beta", &["d1", "d2"]).await;
    for flag in ["radio", "screen"] {
        install.flag(flag).await;
        install.set(flag, "all", "on").await;
    }
    install.device("d1", &["radio", "screen"]).await;
    install.device("d2", &["radio"]).await;
    install.device("d3", &["radio", "screen"]).await;
    let body = json!({"flags": {"all": true}, "group": "beta", "value": "off"});
    let log = install.log("").await.len();

    let preview = install.ok(Method::POST, PREVIEW, Some(body.clone())).await;
    assert_eq!(preview["devices"], 3, "{preview}");
    let flags = preview["flags"].as_array().unwrap();
    for (flag, turns_off) in [("radio", 2), ("screen", 1)] {
        let one = flags.iter().find(|one| one["flag"] == flag).unwrap();
        assert_eq!(one["before"], "unset", "{one}");
        assert_eq!(one["after"], "off", "{one}");
        assert_eq!(one["effect"]["turns_off"], turns_off, "{one}");
        assert_eq!(one["effect"]["turns_on"], 0, "{one}");
        let path = format!("/v1/flags/{flag}/preview");
        let single = json!({"change": "set", "group": "beta", "value": "off"});
        let alone = install.ok(Method::POST, &path, Some(single)).await;
        assert_eq!(one["effect"], alone["effect"], "{flag}");
    }
    assert_eq!(install.log("").await.len(), log);
    for (flag, setting) in install.of_group("beta").await {
        assert_eq!(setting, Value::Null, "{flag}");
    }

    // Without devices.read there are no counts.
    let role = json!({"name": "setter", "permissions": ["flags.set"]});
    install.ok(Method::POST, "/v1/roles", Some(role)).await;
    let setter = install.key("s", json!({"role": "setter"})).await;
    let (status, preview) = install
        .call(&setter, Method::POST, PREVIEW, Some(body))
        .await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert!(preview.get("devices").is_none(), "{preview}");
    assert!(preview["flags"][0].get("effect").is_none(), "{preview}");
}
