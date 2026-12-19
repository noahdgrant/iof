//! Import and export of a project's state (IOF-275 to IOF-278): through the operator API,
//! with the sample file of `docs/import.md`. See `design/import.md`. The decision hooks
//! listen on a local port.

use iof_server_test_support::database as test_database;

#[path = "support/schema.rs"]
mod schema;
use schema::misfits;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use serde_json::{Value, json};
use sqlx::AnyPool;
use tower::ServiceExt;
use wiremock::{Mock, MockServer, ResponseTemplate, matchers};

use iof_protocol::report::{Declared, Full, Report};
use iof_server::decision_hooks::Settings;
use iof_server::{api, database, keys, projects, reports};

const NOW: i64 = 1_764_633_600_000;

fn guide() -> String {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/import.md");
    std::fs::read_to_string(path).unwrap()
}

/// The file `docs/import.md` shows, which is its first JSON.
fn sample() -> String {
    let guide = guide();
    let (_, rest) = guide.split_once("```json\n").unwrap();
    rest.split("```").next().unwrap().to_owned()
}

struct Install {
    _dir: tempfile::TempDir,
    router: Router,
    pool: AnyPool,
    /// The key of an install admin.
    root: String,
}

impl Install {
    /// A server with the projects `default` and `lab`.
    async fn new() -> Self {
        Self::giving_up_after(None).await
    }

    /// As `new`, with the time the server's edge gives a request.
    async fn giving_up_after(request_timeout: Option<Duration>) -> Self {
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
        let settings = Settings {
            allow_http: true,
            request_timeout,
            first_wait: Duration::ZERO,
        };
        let clock: api::Clock = Arc::new(|| NOW);
        let router = api::router_deciding(pool.clone(), false, clock, Vec::new(), settings);
        Self {
            _dir: dir,
            router,
            pool,
            root,
        }
    }

    /// Calls the API with the body's bytes as they are, and answers its text.
    async fn call(
        &self,
        token: &str,
        project: &str,
        method: Method,
        path: &str,
        body: String,
    ) -> (StatusCode, String) {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {token}"))
            .header(api::PROJECT_HEADER, project)
            .header("content-type", "application/json")
            .body(Body::from(body))
            .unwrap();
        let response = self.router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (status, String::from_utf8(bytes.to_vec()).unwrap())
    }

    async fn post(&self, token: &str, path: &str, file: &str) -> (StatusCode, Value) {
        let body = file.to_owned();
        let (status, text) = self.call(token, "default", Method::POST, path, body).await;
        (status, serde_json::from_str(&text).unwrap())
    }

    /// Imports `file` as root, which must succeed.
    async fn import(&self, file: &str) -> Value {
        let (status, answer) = self.post(&self.root, "/v1/import", file).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        answer
    }

    /// The dry run of `file` as root, which must succeed.
    async fn preview(&self, file: &str) -> Value {
        let (status, answer) = self.post(&self.root, "/v1/import/preview", file).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        answer
    }

    /// Checks that the import of `file` and its dry run are refused with 400 for `line`, and
    /// that neither changes anything.
    async fn refuses(&self, file: &str, line: usize, reason: &str) {
        let before = self.everything().await;
        let refusal = json!({"error": format!("line {line}: {reason}"), "line": line});
        for path in ["/v1/import", "/v1/import/preview"] {
            let answer = self.post(&self.root, path, file).await;
            assert_eq!(answer, (StatusCode::BAD_REQUEST, refusal.clone()), "{file}");
        }
        assert_eq!(self.everything().await, before, "{file}");
    }

    async fn ok(&self, method: Method, path: &str, body: Value) -> Value {
        let body = if body.is_null() {
            String::new()
        } else {
            body.to_string()
        };
        let (status, text) = self
            .call(&self.root, "default", method.clone(), path, body)
            .await;
        assert!(status.is_success(), "{method} {path}: {status} {text}");
        serde_json::from_str(&text).unwrap_or(Value::Null)
    }

    async fn export_of(&self, project: &str) -> String {
        let (status, text) = self
            .call(
                &self.root,
                project,
                Method::GET,
                "/v1/export",
                String::new(),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{text}");
        text
    }

    async fn state(&self) -> Value {
        serde_json::from_str(&self.export_of("default").await).unwrap()
    }

    /// The project's state and its change log.
    async fn everything(&self) -> (String, Vec<(String, Value)>) {
        (self.export_of("default").await, self.log("").await)
    }

    async fn log(&self, query: &str) -> Vec<(String, Value)> {
        let path = format!("/v1/change-log{query}");
        self.ok(Method::GET, &path, Value::Null).await["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| {
                assert_eq!(entry["at"], NOW);
                assert_eq!(entry["by"], "root");
                let action = entry["action"].as_str().unwrap().to_owned();
                (action, entry["detail"].clone())
            })
            .collect()
    }

    /// An operator key with `access` (`role`, `groups`, `own_flags`).
    async fn key(&self, name: &str, access: Value) -> String {
        let mut body = access;
        body["name"] = json!(name);
        body["kind"] = json!("operator");
        let created = self.ok(Method::POST, "/v1/keys", body).await;
        created["key"].as_str().unwrap().to_owned()
    }

    /// A device checks in declaring `flags`.
    async fn check_in(&self, device: &str, firmware: &str, flags: &[&str]) {
        let declared = flags.iter().map(|name| Declared {
            name: (*name).to_owned(),
            restart: false,
        });
        let report = Report {
            version: (1, 0),
            device_id: device.to_owned(),
            sequence: 1,
            held_set: None,
            full: Some(Full {
                firmware_version: firmware.to_owned(),
                hardware_revision: "B".to_owned(),
                declared: declared.collect(),
            }),
            states: Vec::new(),
            refusal: None,
            key_ids: Some(vec![1]),
            fields: None,
            take: None,
        };
        let mut connection = self.pool.acquire().await.unwrap();
        reports::apply(&mut connection, "default", device, Some(&report), NOW)
            .await
            .unwrap();
    }

    /// Registers a decision hook that allows, or denies with a reason.
    async fn hook(&self, allow: bool) -> MockServer {
        let server = MockServer::start().await;
        let answer = json!({"allow": allow, "reason": "release freeze"});
        Mock::given(matchers::method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(answer))
            .mount(&server)
            .await;
        let hook = json!({"url": server.uri(), "timeout_ms": 5000, "on_no_answer": "deny"});
        self.ok(Method::POST, "/v1/decision-hooks", hook).await;
        server
    }
}

/// A decision hook that counts how many questions it has at once.
#[derive(Default)]
struct Busy {
    now: AtomicUsize,
    most: AtomicUsize,
    asked: AtomicUsize,
}

impl Busy {
    /// Registers a hook in `install` that takes `delay` to answer each question.
    async fn hook(install: &Install, allow: bool, delay: Duration, rule: &str) -> Arc<Self> {
        let busy = Arc::new(Self::default());
        let counted = busy.clone();
        let answer = move || async move {
            counted.asked.fetch_add(1, Ordering::SeqCst);
            let now = counted.now.fetch_add(1, Ordering::SeqCst) + 1;
            counted.most.fetch_max(now, Ordering::SeqCst);
            tokio::time::sleep(delay).await;
            counted.now.fetch_sub(1, Ordering::SeqCst);
            axum::Json(json!({"allow": allow, "reason": "release freeze"}))
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let service = Router::new().route("/", axum::routing::post(answer));
        tokio::spawn(async move { axum::serve(listener, service).await });
        // Under the request timeout, where the install has one.
        let timeout_ms = if delay.as_millis() > 100 { 900 } else { 20_000 };
        let hook = json!({"url": url, "timeout_ms": timeout_ms, "on_no_answer": rule});
        install.ok(Method::POST, "/v1/decision-hooks", hook).await;
        busy
    }
}

/// A file that turns a new flag on for `count` devices, a line for each.
fn fleet_settings(count: usize) -> String {
    let devices: Vec<String> = (0..count).map(|n| format!("\"d{n}\": \"on\"")).collect();
    let devices = devices.join(",\n");
    file(&[&format!(
        "\"flags\": [{{\"name\": \"f\", \"settings\": {{\"devices\": {{\n{devices}}}}}}}]"
    )])
}

/// A file of these parts beside its version, a line for each.
fn file(parts: &[&str]) -> String {
    format!("{{\"version\": 1,\n{}\n}}", parts.join(",\n"))
}

fn lines_and_actions(answer: &Value) -> Vec<(u64, &str)> {
    let changes = answer["changes"].as_array().unwrap().iter();
    changes
        .map(|change| {
            (
                change["line"].as_u64().unwrap(),
                change["action"].as_str().unwrap(),
            )
        })
        .collect()
}

#[tokio::test]
async fn the_sample_in_the_guide_is_imported() {
    let install = Install::new().await;

    let answer = install.import(&sample()).await;

    let count = |created| json!({"created": created, "changed": 0, "unchanged": 0});
    let mut summary = json!({
        "fields": count(6), "groups": count(6), "standing_exclusions": count(1),
        "templates": count(1), "flags": count(4),
    });
    // A device is made by checking in, so one the file names is changed.
    summary["devices"] = json!({"created": 0, "changed": 2, "unchanged": 0});
    assert_eq!(answer["summary"], summary);
    let warnings = answer["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 1);
    assert_eq!(
        warnings[0]["message"],
        "closing the flag \"fast-join\" as kept can turn it on for devices that declare it; \
         firmware without the flag runs the behaviour with no automatic revert, on devices that \
         reverted it too"
    );
    assert_eq!(
        install.state().await,
        json!({
            "version": 1,
            "fields": [
                {"on": "device", "name": "battery", "reported": true},
                {"on": "device", "name": "channel", "plugin": true, "must_be_known": true},
                {"on": "device", "name": "modem", "version": true, "must_be_known": true},
                {"on": "device", "name": "site"},
                {"on": "device", "name": "tier", "connector": true, "must_be_known": false,
                 "makes_groups": true, "max_groups": 10},
                {"on": "flag", "name": "ticket"},
            ],
            "groups": [
                {"name": "any-store", "any": true, "conditions": [
                    {"field": "site", "op": "equals", "value": "store"},
                    {"field": "site", "op": "equals", "value": "depot"},
                ]},
                {"name": "bench", "devices": ["sensor-1", "sensor-2"]},
                {"name": "eu-sites", "conditions": [
                    {"field": "site", "op": "starts_with", "values": ["eu-", "emea-"]},
                ]},
                {"name": "new-modems", "conditions": [
                    {"field": "modem", "op": "at_least", "value": "2.1.0"},
                    {"field": "site", "op": "not_in", "values": ["lab", "store"]},
                ]},
                {"name": "oslo", "match": {"site": "oslo"}},
                {"name": "tier=gold", "match": {"tier": "gold"}, "made_by": "tier"},
            ],
            "standing_exclusions": [
                {"group": "eu-sites", "why": "No new behaviour until the EU review"},
            ],
            "templates": [{"name": "starter", "description": "Joins faster"}],
            "flags": [
                {
                    "name": "dark-mode",
                    "description": "A darker screen",
                    "state": "active",
                    "limits": {"firmware": [{"min": "1.4.0"}], "hardware": ["B"]},
                    "settings": {
                        "all_devices": "25%",
                        "groups": {"bench": "on", "oslo": "50%"},
                        "devices": {"sensor-9": "off"},
                    },
                    "fields": {"ticket": "FW-12"},
                },
                {"name": "fast-join", "description": "Joins faster", "template": "starter",
                 "state": "kept",
                 "settings": {"all_devices": "on"}},
                {"name": "new-codec", "state": "active", "frozen": true},
                {"name": "old-radio", "state": "active", "disabled": true},
            ],
            "devices": [
                {"id": "sensor-1", "fields": {"modem": "2.1.3", "site": "oslo"}},
                {"id": "sensor-9", "fields": {"site": "store"}},
            ],
        })
    );

    // The rest of the API has what the routes of their own would have made.
    let flags = install.ok(Method::GET, "/v1/flags", Value::Null).await;
    assert_eq!(flags["flags"][0]["owners"][0]["name"], "root");
    assert_eq!(flags["flags"][0]["created_at"], NOW);
    assert_eq!(flags["flags"][2]["frozen"]["by"], "root");
    assert_eq!(flags["flags"][3]["disabled"]["by"], "root");
}

#[tokio::test]
async fn an_export_imported_into_a_new_project_exports_the_same() {
    let install = Install::new().await;
    install.import(&sample()).await;
    // What a file can say and the sample does not: text to escape, an empty group, a
    // flag closed as dropped and disabled with a setting, and the exact and open limits.
    let more = json!({
        "version": 1,
        "groups": [{"name": "empty"}, {"name": "søk \"x\"/y", "devices": ["d 1", "dé"]}],
        "flags": [
            {"name": "gone", "state": "dropped", "disabled": true,
             "settings": {"all_devices": "on"}},
            {"name": "ü", "description": "two\nlines", "limits": {"firmware": [
                {"exact": "1.0.0-rc1"}, {"min": "2.0.0", "max": "3.0.0"}, {"max": "0.9.0"},
            ]}, "settings": {"groups": {"søk \"x\"/y": "0%"}}},
        ],
    });
    install.import(&more.to_string()).await;
    let exported = install.export_of("default").await;

    let (status, answer) = install
        .call(
            &install.root,
            "lab",
            Method::POST,
            "/v1/import",
            exported.clone(),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{answer}");

    assert_eq!(install.export_of("lab").await, exported);
    // And it changes nothing of the project it came from.
    let again = install.import(&exported).await;
    assert_eq!(again["changes"], json!([]));
    assert_eq!(again["summary"]["flags"]["unchanged"], 6);
}

/// A field that must be known is imported and exported as one (IOF-343).
#[tokio::test]
async fn a_field_that_must_be_known_is_exported_and_imported_as_one() {
    let install = Install::new().await;
    let file = json!({
        "version": 1,
        "fields": [{"on": "device", "name": "tier", "must_be_known": true}],
    });

    install.import(&file.to_string()).await;

    let exported = install.export_of("default").await;
    let exported: Value = serde_json::from_str(&exported).unwrap();
    assert_eq!(exported["fields"], file["fields"]);
    let other = r#""fields": [{"on": "device", "name": "tier"}]"#;
    let reason = "the device field \"tier\" is defined already, and its marks never change";
    install.refuses(&self::file(&[other]), 2, reason).await;
}

/// A field the connector sets is imported and exported as one, saying whether it must be
/// known, and a file gives it no value (IOF-349).
#[tokio::test]
async fn a_field_the_connector_sets_is_exported_and_imported_and_takes_no_value_from_a_file() {
    let install = Install::new().await;
    let file = json!({
        "version": 1,
        "fields": [{"on": "device", "name": "tier", "connector": true, "must_be_known": false}],
    });

    install.import(&file.to_string()).await;

    let exported = install.export_of("default").await;
    let exported: Value = serde_json::from_str(&exported).unwrap();
    assert_eq!(exported["fields"], file["fields"]);
    let value = r#""devices": [{"id": "d", "fields": {"tier": "vip"}}]"#;
    let reason = "the device field \"tier\" is set by the connector, so no operator sets it";
    install.refuses(&self::file(&[value]), 2, reason).await;
    let unsaid = r#""fields": [{"on": "device", "name": "channel", "connector": true}]"#;
    let reason = "a field the connector sets must say whether it must be known";
    install.refuses(&self::file(&[unsaid]), 2, reason).await;
}

#[tokio::test]
async fn an_empty_project_exports_an_empty_file_that_is_imported() {
    let install = Install::new().await;
    let empty = install.export_of("default").await;
    assert_eq!(
        serde_json::from_str::<Value>(&empty).unwrap(),
        json!({"version": 1, "fields": [], "groups": [], "flags": [], "devices": []})
    );
    install.import(&empty).await;
    assert_eq!(install.log("").await, []);
}

/// What a file changes of a project that has things already, and what it leaves.
#[tokio::test]
async fn an_import_changes_what_the_file_names_and_removes_nothing() {
    let install = Install::new().await;
    install.import(&sample()).await;
    let file = file(&[
        r#""groups": [{"name": "bench", "devices": ["sensor-2", "sensor-3"]},"#,
        r#"  {"name": "oslo", "devices": ["sensor-4"]}]"#,
        r#""flags": [{"name": "dark-mode","#,
        r#"  "settings": {"all_devices": "30%", "groups": {"bench": "on"}},"#,
        r#"  "limits": {"hardware": ["C"]}}]"#,
        r#""devices": [{"id": "sensor-1", "fields": {"site": "bergen"}}]"#,
    ])
    .replace(",,\n", ",\n");
    let before = install.state().await;

    let preview = install.preview(&file).await;
    assert_eq!(install.state().await, before, "a dry run changed something");
    let answer = install.import(&file).await;

    assert_eq!(answer, preview);
    assert_eq!(
        answer["changes"],
        json!([
            {"line": 2, "action": "set_group_devices", "group": "bench",
             "added": ["sensor-3"], "removed": ["sensor-1"]},
            {"line": 3, "action": "set_group_match", "group": "oslo", "match": {},
             "from": {"match": {"site": "oslo"}}},
            {"line": 3, "action": "set_group_devices", "group": "oslo",
             "added": ["sensor-4"], "removed": []},
            {"line": 6, "action": "set_limits", "flag": "dark-mode",
             "firmware": [], "hardware": ["C"],
             "from": {"firmware": [{"min": "1.4.0"}], "hardware": ["B"]}},
            {"line": 5, "action": "set_setting", "flag": "dark-mode", "scope": "all",
             "value": "30%", "from": "25%"},
            {"line": 7, "action": "set_device_fields", "device": "sensor-1",
             "fields": {"site": "bergen"}, "from": {"site": "oslo"}},
        ])
    );
    assert_eq!(
        answer["summary"],
        json!({
            "fields": {"created": 0, "changed": 0, "unchanged": 0},
            "groups": {"created": 0, "changed": 2, "unchanged": 0},
            "standing_exclusions": {"created": 0, "changed": 0, "unchanged": 0},
            "templates": {"created": 0, "changed": 0, "unchanged": 0},
            "flags": {"created": 0, "changed": 1, "unchanged": 0},
            "devices": {"created": 0, "changed": 1, "unchanged": 0},
        })
    );
    let mut expected = before;
    expected["groups"][1]["devices"] = json!(["sensor-2", "sensor-3"]);
    expected["groups"][4] = json!({"name": "oslo", "devices": ["sensor-4"]});
    expected["flags"][0]["limits"] = json!({"hardware": ["C"]});
    expected["flags"][0]["settings"]["all_devices"] = json!("30%");
    expected["devices"][0]["fields"]["site"] = json!("bergen");
    assert_eq!(install.state().await, expected);
}

#[tokio::test]
async fn a_file_with_an_error_in_the_middle_changes_nothing_and_names_its_line() {
    let install = Install::new().await;
    install.import(&sample()).await;
    let file = file(&[
        r#""flags": [{"name": "first", "settings": {"all_devices": "on"}},"#,
        r#"  {"name": "second", "settings": {"groups": {"olso": "on"}}},"#,
        r#"  {"name": "third", "settings": {"all_devices": "101%"}}]"#,
    ])
    .replace(",,\n", ",\n");
    install
        .refuses(
            &file,
            3,
            "no group is named \"olso\", in the project or in the file",
        )
        .await;
}

/// What the guide shows of a dry run and of a refusal is what the server answers.
#[tokio::test]
async fn the_guide_shows_the_servers_answers() {
    let install = Install::new().await;
    let misspelt = sample().replace("\"oslo\": \"50%\"", "\"olso\": \"50%\"");
    let (_, refusal) = install.post(&install.root, "/v1/import", &misspelt).await;
    install.import(&sample().replace("25%", "10%")).await;
    // Of the devices the guide counts, 25% of them takes in one that 10% did not.
    for device in ["sensor-16", "sensor-20"] {
        install.check_in(device, "1.4.0", &["dark-mode"]).await;
    }
    // `iof` prints the two answers as one.
    let mut preview = install.preview(&sample()).await;
    let path = "/v1/import/preview/counts";
    let (_, mut counts) = install.post(&install.root, path, &sample()).await;
    preview["counts"] = counts["flags"].take();

    let blocks = guide();
    let shown: Vec<Value> = blocks
        .split("```json\n")
        .skip(1)
        .map(|rest| serde_json::from_str(rest.split("```").next().unwrap()).unwrap())
        .collect();
    assert_eq!(shown[1..], [preview, refusal.clone()]);
    let printed = format!("(400): {}\n", refusal["error"].as_str().unwrap());
    assert!(blocks.contains(&printed), "{printed}");
}

/// Each error a file can have of its own or against a project, on its line.
#[tokio::test]
async fn each_error_is_refused_at_its_line() {
    let install = Install::new().await;
    install.import(&sample()).await;
    let dropped = r#"{"version": 1, "flags": [{"name": "gone", "state": "dropped"}]}"#;
    install.import(dropped).await;
    let gone = "the flag \"gone\" is closed as dropped: it is off on every device until it is \
                reopened";
    let kept = "the flag \"fast-join\" is closed as kept: it is on whatever its settings say, and \
                they can't be changed until it is reopened";
    install.check_in("d1", "1.0.0", &["once"]).await;
    let once = json!({"name": "once"});
    install.ok(Method::POST, "/v1/flags", once).await;
    let path = "/v1/flags/once?force=true";
    install.ok(Method::DELETE, path, Value::Null).await;

    let cases = [
        (
            r#""groups": [{"name": "a"}, {"name": "a"}]"#,
            "the group \"a\" is in the file twice",
        ),
        (
            r#""groups": [{"name": "a", "devices": ["d", "d"]}]"#,
            "the group lists the device \"d\" twice",
        ),
        (
            r#""groups": [{"name": "a", "devices": [], "match": {}}]"#,
            "the group \"a\" has one of devices, match and conditions",
        ),
        (
            r#""groups": [{"name": "a", "match": {"colour": "red"}}]"#,
            "no device field is named \"colour\", in the project or in the file",
        ),
        (
            r#""groups": [{"name": "a", "conditions": ["site>=1.0.0"]}]"#,
            "the field \"site\" is not marked as a version",
        ),
        (
            r#""groups": [{"name": "a", "conditions": [{"field": "site", "op": "equals", "value": "a", "op": "not_equals"}]}]"#,
            "\"op\" is given twice",
        ),
        (
            r#""flags": [{"name": " "}]"#,
            "the \"name\" of a flag cannot be empty",
        ),
        (
            r#""flags": [{"name": "a", "colour": "red"}]"#,
            "a flag has no \"colour\": it has name, description, template, state, disabled, frozen, limits, \
             settings, fields, attachments",
        ),
        (
            r#""flags": [{"name": "a", "disabled": false}]"#,
            "\"disabled\" is only true: an import enables no flag, so leave it out",
        ),
        (
            r#""flags": [{"name": "a", "settings": {"devices": {"d": "5%"}}}]"#,
            "a percentage is for all devices or a group, not for one device",
        ),
        (
            r#""flags": [{"name": "a", "settings": {"all_devices": "unset"}}]"#,
            "an import removes no setting: give on, off or a percentage, or leave it out",
        ),
        (
            r#""flags": [{"name": "a", "fields": {"colour": "red"}}]"#,
            "no flag field is named \"colour\", in the project or in the file",
        ),
        (
            r#""flags": [{"name": "costarring"}, {"name": "liquid"}]"#,
            "the flags \"costarring\" and \"liquid\" have one identifier: choose another name",
        ),
        (
            r#""flags": [{"name": "gone", "state": "kept"}]"#,
            "the flag \"gone\" is closed as dropped: reopen it before closing it as kept",
        ),
        (
            r#""flags": [{"name": "fast-join", "state": "dropped"}]"#,
            "the flag \"fast-join\" is closed as kept: reopen it before closing it as dropped",
        ),
        (r#""flags": [{"name": "gone", "disabled": true}]"#, gone),
        (
            r#""flags": [{"name": "fast-join", "settings": {"all_devices": "off"}}]"#,
            kept,
        ),
        (
            r#""flags": [{"name": "once"}]"#,
            "the name \"once\" was a flag's that devices have declared, so it is never used again \
             in this project: a device that still has that firmware would get the new flag's answer",
        ),
        (
            r#""flags": [{"name": "gone", "settings": {"all_devices": "on"}}]"#,
            gone,
        ),
        (
            r#""fields": [{"on": "device", "name": "site", "version": true}]"#,
            "the device field \"site\" is defined already, and its marks never change",
        ),
        (
            r#""devices": [{"id": "d", "fields": {"battery": "low"}}]"#,
            "the device field \"battery\" is reported by devices, so no operator sets it",
        ),
        (
            r#""devices": [{"id": "d"}, {"id": "d"}]"#,
            "the device \"d\" is in the file twice",
        ),
    ];
    let mut wrong = Vec::new();
    for (part, reason) in cases {
        let text =
            file(&[r#""fields": []"#, part]).replace("\"fields\": [],\n\"fields\"", "\n\"fields\"");
        let (status, answer) = install.post(&install.root, "/v1/import", &text).await;
        let expected = json!({"error": format!("line 3: {reason}"), "line": 3});
        if (status, &answer) != (StatusCode::BAD_REQUEST, &expected) {
            wrong.push(format!("{part}\n  got {status} {answer}\n  not {expected}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[tokio::test]
async fn a_file_that_is_not_one_is_refused_at_its_line() {
    let install = Install::new().await;
    for (text, line) in [
        ("", 1),
        ("{\"version\": 1,\n\"flags\": [\n{\"name\": \"a\",}]}", 3),
        ("{\n\"version\": 2}", 2),
        ("{\"flags\": []}", 1),
        ("{\"version\": 1,\n\"flag\": []}", 2),
        ("{\"version\": 1,\n\"flags\": {}}", 2),
        ("{\"version\": 1,\n\"flags\": [],\n\"flags\": []}", 3),
        ("[]", 1),
    ] {
        let (status, answer) = install.post(&install.root, "/v1/import", text).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{text}: {answer}");
        assert_eq!(answer["line"], line, "{text}: {answer}");
        let error = answer["error"].as_str().unwrap();
        assert!(error.starts_with(&format!("line {line}: ")), "{error}");
    }
    assert_eq!(install.log("").await, []);
}

/// The whole file is read before one error is chosen, so an earlier line wins over a later
/// one whichever check finds it.
#[tokio::test]
async fn the_first_error_by_line_is_the_one_named() {
    let install = Install::new().await;
    let file = file(&[
        r#""devices": [{"id": "d", "fields": {"colour": "red"}}]"#,
        r#""flags": [{"name": "a", "state": "asleep"}]"#,
    ]);
    install
        .refuses(
            &file,
            2,
            "no device field is named \"colour\", in the project or in the file",
        )
        .await;
}

/// A definition that is wrong is the error, and not the earlier lines that use it.
#[tokio::test]
async fn what_uses_a_broken_definition_is_not_blamed() {
    let install = Install::new().await;
    let uses = [
        r#""devices": [{"id": "d", "fields": {"modem": "1.0.0"}}]"#,
        r#""groups": [{"name": "a", "conditions": ["modem>=1.0.0"]}]"#,
    ];
    for (definitions, reason) in [
        (
            r#""fields": [{"on": "device", "name": "modem", "verson": true}]"#,
            "unknown field `verson`, expected one of `on`, `name`, `version`, `reported`, `connector`, `plugin`, `must_be_known`, \
             `makes_groups`, `max_groups`, `choices`",
        ),
        (
            r#""fields": [{"on": "device", "nam": "modem"}]"#,
            "unknown field `nam`, expected one of `on`, `name`, `version`, `reported`, `connector`, `plugin`, `must_be_known`, \
             `makes_groups`, `max_groups`, `choices`",
        ),
        (
            r#""fields": [{"on": "device", "name": "modem", "version": "yes"}]"#,
            "invalid type: string \"yes\", expected a boolean",
        ),
        (r#""fields": {}"#, "invalid type: map, expected a sequence"),
        (
            r#""feilds": [{"on": "device", "name": "modem"}]"#,
            "the file has no \"feilds\": it has version, fields, groups, \
             standing_exclusions, templates, templates_required, flags, devices",
        ),
    ] {
        let text = file(&[uses[0], uses[1], definitions]);
        install.refuses(&text, 4, reason).await;
    }
    // Nor one that is wrong only beside the project's, or beside the file's own.
    let modem = r#"{"on": "device", "name": "modem"}"#;
    let twice = file(&[
        uses[1],
        &format!(
            "\"fields\": [{modem},\n{{\"on\": \"device\", \"name\": \"modem\", \"version\": true}}]"
        ),
    ]);
    let reason = "the device field \"modem\" is in the file twice";
    install.refuses(&twice, 4, reason).await;
    let defined = r#""fields": [{"on": "device", "name": "modem", "version": true}]"#;
    install.import(&file(&[defined])).await;
    let reason = "the device field \"modem\" is defined already, and its marks never change";
    let other = file(&[uses[1], &format!("\"fields\": [{modem}]")]);
    install.refuses(&other, 3, reason).await;

    let flag = r#""flags": [{"name": "f", "settings": {"groups": {"bench": "on"}}}]"#;
    for (groups, reason) in [
        (
            r#""groups": [{"name": ["bench"]}]"#,
            "invalid type: sequence, expected a string",
        ),
        (
            r#""groups": ["bench"]"#,
            "invalid type: string \"bench\", expected an object",
        ),
        (
            r#""groups": [{"name": "bench", "device": []}]"#,
            "a group has no \"device\": it has name, devices, match, conditions, any, made_by",
        ),
    ] {
        install.refuses(&file(&[flag, groups]), 3, reason).await;
    }
    // A use of another name is still at fault.
    let text = file(&[
        r#""devices": [{"id": "d", "fields": {"colour": "red"}}]"#,
        r#""fields": [{"on": "device", "name": "modem", "version": "yes"}]"#,
    ]);
    let unknown = "no device field is named \"colour\", in the project or in the file";
    install.refuses(&text, 2, unknown).await;
}

/// A part whose name is wrong is read to its end, since an earlier line of it can be wrong.
#[tokio::test]
async fn an_error_before_a_bad_name_is_the_one_named() {
    let install = Install::new().await;
    for (part, reason) in [
        (
            "\"flags\": [{\"disabled\": false,\n\"name\": \"\"}]",
            "\"disabled\" is only true: an import enables no flag, so leave it out",
        ),
        (
            "\"groups\": [{\"devices\": [\"\"],\n\"name\": 5}]",
            "a device ID cannot be empty",
        ),
        (
            "\"devices\": [{\"fields\": {\"site\": \"a\\u0000\"},\n\"id\": \"\"}]",
            "the value of the field \"site\" must be text with no control characters",
        ),
        (
            "\"flags\": [{\"disabled\": false,\n\"name\": \"a\",\n\"name\": \"b\"}]",
            "\"disabled\" is only true: an import enables no flag, so leave it out",
        ),
        (
            "\"flags\": [{\"name\": \"costarring\"}, {\"fields\": {\"x\": \"y\"},\n\"name\": \"liquid\"}]",
            "no flag field is named \"x\", in the project or in the file",
        ),
    ] {
        install.refuses(&file(&[part]), 2, reason).await;
    }
}

/// A project with `radio`, on for one of the three devices that declare it, and the same
/// flag closed either way.
async fn with_closed_flags() -> Install {
    let install = Install::new().await;
    let flags = file(&[
        r#""flags": [{"name": "radio", "settings": {"devices": {"d1": "on"}}},
        {"name": "was-kept", "state": "kept", "settings": {"devices": {"d1": "on"}}},
        {"name": "was-dropped", "state": "dropped", "settings": {"devices": {"d1": "on"}}}]"#,
    ]);
    install.import(&flags).await;
    let declared = ["radio", "was-kept", "was-dropped"];
    for (device, firmware) in [("d1", "1.0.0"), ("d2", "1.1.0"), ("d3", "1.1.0")] {
        install.check_in(device, firmware, &declared).await;
    }
    install.check_in("d4", "1.1.0", &[]).await;
    install
}

/// Each move a file can make of `with_closed_flags`: the flag, its state before and after,
/// the devices it turns on and off, and whether it can turn the flag on.
const MOVES: [(&str, &str, &str, u64, u64, bool); 4] = [
    ("radio", "active", "kept", 2, 0, true),
    ("radio", "active", "dropped", 0, 1, false),
    ("was-kept", "kept", "active", 0, 2, false),
    ("was-dropped", "dropped", "active", 1, 0, true),
];

fn moving(flag: &str, state: &str) -> String {
    format!("{{\"version\": 1, \"flags\": [\n{{\"name\": \"{flag}\",\n\"state\": \"{state}\"}}]}}")
}

#[tokio::test]
async fn a_file_closes_a_flag_either_way_and_reopens_it_with_what_that_does_to_devices() {
    for (flag, from, to, on, off, _) in MOVES {
        let install = with_closed_flags().await;
        let state = async || {
            let held = install.state().await;
            let flags = held["flags"].as_array().unwrap();
            flags.iter().find(|one| one["name"] == flag).unwrap()["state"].clone()
        };
        let text = moving(flag, to);

        let preview = install.preview(&text).await;

        assert_eq!(state().await, from);
        assert_eq!(lines_and_actions(&preview), [(3, "set_state")]);
        let warnings = preview["warnings"].as_array().unwrap();
        assert_eq!(warnings.len(), 1, "{preview}");
        assert_eq!(
            (&warnings[0]["line"], &warnings[0]["flag"]),
            (&json!(3), &json!(flag))
        );
        let said = warnings[0]["message"].as_str().unwrap();
        let way = match to {
            "kept" => "on",
            "dropped" => "off",
            _ => "on or off",
        };
        let can = format!("can turn it {way} for devices that declare it");
        assert!(said.contains(&can), "{said}");
        assert!(!said.contains("devices.read"), "{said}");
        assert_eq!(said.contains("no automatic revert"), to == "kept", "{said}");

        // How many that is comes apart, so that the changes wait for no count.
        assert_eq!(preview["changes"][0].get("devices"), None);
        let path = "/v1/import/preview/counts";
        let (status, counts) = install.post(&install.root, path, &text).await;
        assert_eq!(status, StatusCode::OK, "{counts}");
        // Only d1 has a setting, and a flag closed as dropped keeps every device off.
        let kept_off = |state: &str, devices: u64| match devices {
            0 => json!([]),
            _ if state == "dropped" => json!([{"by": "dropped", "devices": devices}]),
            _ => json!([{"by": "no_setting", "devices": devices}]),
        };
        assert_eq!(
            counts,
            json!({"flags": [{"flag": flag, "effect": {
                "turns_on": on, "turns_off": off, "reverted": 0, "on_trial": 0,
                "not_yet_reported": if from == "dropped" { 0 } else if from == "kept" { 3 } else { 1 },
                "declaring": 3,
                "versions": [
                    {"firmware_version": "1.0.0", "devices": 1},
                    {"firmware_version": "1.1.0", "devices": 2},
                ],
                "kept_off_now": kept_off(from, on),
                "kept_off_after": kept_off(to, off),
            }}]})
        );
        assert_eq!(state().await, from);

        let mut made = preview.clone();
        made["changes"][0]["devices"] = json!(3);
        assert_eq!(install.import(&text).await, made);
        assert_eq!(state().await, to);
        assert_eq!(
            install.log("").await.last().unwrap().1["changes"],
            json!([{"action": "set_state", "flag": flag, "from": from, "state": to, "devices": 3}])
        );
    }
}

/// IOF-277: the permission to close, and to set the flag for all where it can turn it on.
#[tokio::test]
async fn a_file_that_closes_or_reopens_a_flag_needs_the_permission_of_the_route() {
    let install = with_closed_flags().await;
    let mut keys = Vec::new();
    for (name, permissions) in [
        ("close", json!(["devices.read", "flags.close"])),
        (
            "set-all",
            json!(["devices.read", "flags.set-all", "flags.delete"]),
        ),
        (
            "both",
            json!(["devices.read", "flags.close", "flags.set-all"]),
        ),
    ] {
        let role = json!({"name": name, "permissions": permissions});
        install.ok(Method::POST, "/v1/roles", role).await;
        keys.push(install.key(name, json!({"role": name})).await);
    }
    let before = install.export_of("default").await;
    for (flag, _, to, _, _, on) in MOVES {
        let text = moving(flag, to);
        // Reopening sets the flag for all devices again, whichever way it was closed.
        let sets_all = on || to == "active";
        for (key, needed) in [
            (&keys[0], sets_all.then_some("flags.set-all")),
            (&keys[1], Some("flags.close")),
        ] {
            let Some(needed) = needed else { continue };
            for path in ["/v1/import/preview", "/v1/import"] {
                let (status, answer) = install.post(key, path, &text).await;
                assert_eq!(status, StatusCode::FORBIDDEN, "{flag} to {to}: {answer}");
                assert_eq!(answer["line"], 3);
                assert!(
                    answer["error"].as_str().unwrap().contains(needed),
                    "{answer}"
                );
            }
        }
        assert_eq!(install.export_of("default").await, before);
        let allowed = if sets_all { &keys[2] } else { &keys[0] };
        let (status, answer) = install.post(allowed, "/v1/import", &text).await;
        assert_eq!(status, StatusCode::OK, "{flag} to {to}: {answer}");
        let back = "UPDATE flags SET state = CASE name WHEN 'was-kept' THEN 'kept' \
                            WHEN 'was-dropped' THEN 'dropped' ELSE 'active' END";
        sqlx::query(back).execute(&install.pool).await.unwrap();
    }
}

/// Who may not read devices may close a flag, and is not told how many declare it or on
/// which firmware, nor whether any does.
#[tokio::test]
async fn without_devices_read_a_file_that_closes_a_flag_tells_nothing_of_devices() {
    let install = with_closed_flags().await;
    install
        .ok(Method::POST, "/v1/flags", json!({"name": "undeclared"}))
        .await;
    let role = json!({"name": "closer", "permissions": ["flags.close", "flags.set-all"]});
    install.ok(Method::POST, "/v1/roles", role).await;
    let key = install.key("closer", json!({"role": "closer"})).await;
    for flag in ["radio", "undeclared"] {
        let text = moving(flag, "dropped");
        for path in ["/v1/import/preview", "/v1/import"] {
            let (status, answer) = install.post(&key, path, &text).await;
            assert_eq!(status, StatusCode::OK, "{answer}");
            assert_eq!(
                answer["warnings"],
                json!([{"line": 3, "flag": flag, "message": format!(
                    "closing the flag \"{flag}\" as dropped can turn it off for devices that \
                     declare it; how many takes the permission devices.read")}])
            );
            assert_eq!(
                answer["changes"],
                json!([{"line": 3, "action": "set_state", "flag": flag, "state": "dropped",
                        "from": "active"}])
            );
        }
    }
}

/// IOF-224: what can turn a flag on is put to the hooks, and nothing else is.
#[tokio::test]
async fn a_hook_denies_a_file_that_closes_a_flag_as_kept_or_reopens_a_dropped_one() {
    for (flag, from, to, _, _, on) in MOVES {
        let install = with_closed_flags().await;
        let service = install.hook(false).await;
        let before = install.export_of("default").await;

        let (status, answer) = install
            .post(&install.root, "/v1/import", &moving(flag, to))
            .await;

        let asked = service.received_requests().await.unwrap();
        if !on {
            assert_eq!(status, StatusCode::OK, "{flag} to {to}: {answer}");
            assert_eq!(asked.len(), 0);
            continue;
        }
        assert_eq!(status, StatusCode::FORBIDDEN, "{flag} to {to}: {answer}");
        assert_eq!(answer["line"], 3);
        assert_eq!(install.export_of("default").await, before);
        assert_eq!(asked.len(), 1);
        let question: Value = serde_json::from_slice(&asked[0].body).unwrap();
        assert_eq!(question["type"], "flag.state_set");
        assert_eq!(
            question["data"],
            json!({"flag": flag, "from": from, "state": to, "devices": 3, "by": "root",
                   "by_kind": "key"})
        );
    }
}

/// A file that reopens a flag sets it too, and one that closes it sets what it is
/// reopened to.
#[tokio::test]
async fn a_file_reopens_a_flag_before_it_sets_it_and_closes_it_after() {
    let install = with_closed_flags().await;
    let text = file(&[
        r#""flags": [{"name": "was-dropped", "state": "active", "settings": {"all_devices": "off",
        "devices": {"d1": "off"}}, "disabled": true},
        {"name": "radio", "settings": {"all_devices": "on"}, "state": "dropped"}]"#,
    ]);
    let path = "/v1/import/preview/counts";
    let (_, counts) = install.post(&install.root, path, &text).await;
    // As the file leaves the flag, reopening it turns it on for no device.
    assert_eq!(counts["flags"][1]["flag"], "was-dropped");
    assert_eq!(counts["flags"][1]["effect"]["turns_on"], 0, "{counts}");
    install.import(&text).await;
    let state = install.state().await;
    assert_eq!(
        state["flags"][1],
        json!({"name": "was-dropped", "state": "active", "disabled": true,
               "settings": {"all_devices": "off", "devices": {"d1": "off"}}})
    );
    assert_eq!(
        state["flags"][0],
        json!({"name": "radio", "state": "dropped",
               "settings": {"all_devices": "on", "devices": {"d1": "on"}}})
    );
}

#[tokio::test]
async fn a_disabled_flag_stays_disabled_with_a_warning() {
    let install = Install::new().await;
    install.import(&sample()).await;
    let file = file(&[r#""flags": [{"name": "old-radio", "settings": {"all_devices": "on"}}]"#]);
    let answer = install.import(&file).await;
    assert_eq!(
        answer["warnings"],
        json!([{"line": 2, "flag": "old-radio", "message":
            "the flag \"old-radio\" is disabled and stays disabled: an import enables no flag"}])
    );
    assert_eq!(install.state().await["flags"][3]["disabled"], true);
}

/// Each kind of change needs the permission its own route needs, and a caller with every
/// other is refused at its line (IOF-277).
#[tokio::test]
async fn each_change_needs_its_permission() {
    let install = Install::new().await;
    install.import(&sample()).await;
    // What a template gives a new flag needs no permission but the one to create it (IOF-358).
    let radio = json!({
        "name": "radio",
        "limits": {"hardware": ["B"]},
        "settings": {"all_devices": "on", "groups": {"bench": "off"}},
    });
    install.ok(Method::POST, "/v1/flag-templates", radio).await;
    let cases = [
        (
            "flags.create",
            r#""flags": [{"name": "from-radio", "template": "radio"}]"#,
        ),
        ("groups.manage", r#""groups": [{"name": "new"}]"#),
        (
            "groups.manage",
            r#""groups": [{"name": "bench", "devices": []}]"#,
        ),
        (
            "groups.manage",
            r#""groups": [{"name": "oslo", "match": {"site": "x"}}]"#,
        ),
        (
            "groups.manage",
            r#""devices": [{"id": "sensor-1", "fields": {"site": "x"}}]"#,
        ),
        ("flags.create", r#""flags": [{"name": "new"}]"#),
        (
            "flags.create",
            r#""flags": [{"name": "dark-mode", "description": "x"}]"#,
        ),
        (
            "flags.create",
            r#""flags": [{"name": "dark-mode", "fields": {"ticket": "x"}}]"#,
        ),
        (
            "flags.limits",
            r#""flags": [{"name": "dark-mode", "limits": {}}]"#,
        ),
        (
            "flags.set-all",
            r#""flags": [{"name": "dark-mode", "settings": {"all_devices": "off"}}]"#,
        ),
        (
            "flags.set",
            r#""flags": [{"name": "dark-mode", "settings": {"groups": {"bench": "off"}}}]"#,
        ),
        (
            "flags.set",
            r#""flags": [{"name": "dark-mode", "settings": {"devices": {"d": "off"}}}]"#,
        ),
        (
            "flags.disable",
            r#""flags": [{"name": "dark-mode", "disabled": true}]"#,
        ),
        (
            "flags.disable",
            r#""flags": [{"name": "dark-mode", "frozen": true}]"#,
        ),
        (
            "flags.close",
            r#""flags": [{"name": "dark-mode", "state": "dropped"}]"#,
        ),
    ];
    let all = [
        "devices.read",
        "flags.close",
        "flags.create",
        "flags.delete",
        "flags.limits",
        "flags.set",
        "flags.set-all",
        "flags.disable",
        "groups.manage",
    ];
    let mut wrong = Vec::new();
    for (number, (needed, part)) in cases.iter().enumerate() {
        let others: Vec<&str> = all.into_iter().filter(|one| one != needed).collect();
        let mut tokens = Vec::new();
        for (name, permissions) in [("one", vec!["devices.read", *needed]), ("others", others)] {
            let role = format!("{name}-{number}");
            let body = json!({"name": role, "permissions": permissions});
            install.ok(Method::POST, "/v1/roles", body).await;
            tokens.push(install.key(&role, json!({"role": role})).await);
        }
        let text = file(&[part]);
        let path = "/v1/import/preview";
        let (allowed, answer) = install.post(&tokens[0], path, &text).await;
        let (refused, refusal) = install.post(&tokens[1], path, &text).await;
        let said = refusal["error"].as_str().unwrap_or_default();
        if allowed != StatusCode::OK
            || refused != StatusCode::FORBIDDEN
            || refusal["line"] != 2
            || !said.starts_with("line 2: ")
            || !said.contains(needed)
        {
            wrong.push(format!("{part}: {allowed} {answer}, {refused} {refusal}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[tokio::test]
async fn only_an_admin_imports_a_field_definition() {
    let install = Install::new().await;
    let operator = install.key("operator", json!({"role": "operator"})).await;
    let admin = install.key("admin", json!({"role": "admin"})).await;
    let before = install.export_of("default").await;
    let text = file(&[
        r#""flags": [{"name": "a"}]"#,
        r#""fields": [{"on": "flag", "name": "ticket"}]"#,
    ]);
    let (status, answer) = install.post(&operator, "/v1/import", &text).await;
    assert_eq!(
        (status, &answer["line"]),
        (StatusCode::FORBIDDEN, &json!(3))
    );
    assert_eq!(install.export_of("default").await, before);
    let (status, answer) = install.post(&admin, "/v1/import", &text).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
}

/// A limited caller may import no file at all, and neither may one that changes nothing.
#[tokio::test]
async fn a_caller_limited_to_groups_or_its_own_flags_imports_nothing() {
    let install = Install::new().await;
    let lab = json!({"name": "lab"});
    install.ok(Method::POST, "/v1/groups", lab).await;
    let empty = file(&[r#""flags": []"#]);
    for (name, access) in [
        ("group", json!({"role": "admin", "groups": ["lab"]})),
        ("own", json!({"role": "admin", "own_flags": true})),
        ("viewer", json!({"role": "viewer"})),
    ] {
        let key = install.key(name, access).await;
        for path in ["/v1/import", "/v1/import/preview"] {
            let (status, answer) = install.post(&key, path, &empty).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{name}: {answer}");
        }
    }
}

/// What an import changes tells what the project held, so a file that states a group's
/// contents, a device's values or a device's setting is for a caller that reads devices,
/// right or wrong.
#[tokio::test]
async fn without_devices_read_no_file_tells_what_the_project_holds_of_devices() {
    let install = Install::new().await;
    install.import(&sample()).await;
    let dropped = r#"{"version": 1, "flags": [{"name": "gone", "state": "dropped",
        "settings": {"devices": {"d": "on"}}}]}"#;
    install.import(dropped).await;
    for permission in ["groups.manage", "flags.create", "flags.set"] {
        let role = json!({"name": permission, "permissions": [permission]});
        install.ok(Method::POST, "/v1/roles", role).await;
        let key = install.key(permission, json!({"role": permission})).await;
        for part in [
            r#""groups": [{"name": "bench", "devices": ["sensor-1", "x", "y"]}]"#,
            r#""groups": [{"name": "bench", "devices": ["sensor-1", "sensor-2"]}]"#,
            r#""groups": [{"name": "oslo", "match": {"site": "oslo"}}]"#,
            r#""groups": [{"name": "oslo", "match": {"site": "x"}}]"#,
            r#""devices": [{"id": "sensor-1", "fields": {"site": "oslo"}}]"#,
            r#""devices": [{"id": "sensor-1", "fields": {"site": "x"}}]"#,
            r#""flags": [{"name": "dark-mode", "settings": {"devices": {"sensor-9": "off"}}}]"#,
            r#""flags": [{"name": "dark-mode", "settings": {"devices": {"sensor-9": "on"}}}]"#,
            r#""flags": [{"name": "gone", "settings": {"devices": {"d": "on"}}}]"#,
            r#""flags": [{"name": "gone", "settings": {"devices": {"d": "off"}}}]"#,
        ] {
            for path in ["/v1/import", "/v1/import/preview"] {
                let (status, answer) = install.post(&key, path, &file(&[part])).await;
                let said = answer["error"].as_str().unwrap_or_default();
                assert!(
                    status == StatusCode::FORBIDDEN
                        && said.starts_with("line 2: ")
                        && said.contains("devices.read"),
                    "{permission} {part}: {status} {answer}"
                );
            }
        }
    }
}

#[tokio::test]
async fn a_hook_that_denies_one_change_refuses_the_whole_file() {
    let install = Install::new().await;
    install.import(&sample()).await;
    let service = install.hook(false).await;
    let before = install.export_of("default").await;
    let text = file(&[
        r#""groups": [{"name": "new", "devices": ["d"]}]"#,
        r#""flags": [{"name": "old-radio", "settings": {"all_devices": "off"}},"#,
        r#"{"name": "dark-mode", "settings": {"all_devices": "26%"}}]"#,
    ])
    .replace(",,\n", ",\n");

    let preview = install.preview(&text).await;
    assert_eq!(service.received_requests().await.unwrap().len(), 0);
    assert_eq!(preview["changes"].as_array().unwrap().len(), 4);
    let (status, answer) = install.post(&install.root, "/v1/import", &text).await;

    assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
    assert_eq!(answer["line"], 4);
    let said = answer["error"].as_str().unwrap();
    assert!(
        said.starts_with("line 4: ") && said.contains("release freeze"),
        "{said}"
    );
    assert_eq!(install.export_of("default").await, before);
    let log = install.log("").await;
    assert_eq!(log.last().unwrap().0, "deny_change");
    // Only what can turn a flag on was asked about (IOF-224).
    let asked = service.received_requests().await.unwrap();
    assert_eq!(asked.len(), 1);
    let question: Value = serde_json::from_slice(&asked[0].body).unwrap();
    assert_eq!(question["type"], "flag.setting_set");
    assert_eq!(question["data"]["flag"], "dark-mode");
    assert_eq!(question["data"]["value"], "26%");
}

#[tokio::test]
async fn hooks_that_allow_let_the_file_through() {
    let install = Install::new().await;
    let service = install.hook(true).await;
    install.import(&sample()).await;
    assert_eq!(install.state().await["flags"].as_array().unwrap().len(), 4);
    let asked: Vec<Value> = service
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|request| serde_json::from_slice(&request.body).unwrap())
        .collect();
    // The settings of both flags, but the one that is off for a device, and the one closed as
    // kept. The limits of a new flag admit less than none do.
    assert_eq!(asked.len(), 5, "{asked:?}");
}

/// However many changes a file makes, a few questions are out at a time, so none fails for
/// want of a connection and is taken for a hook that gives no answer.
#[tokio::test]
async fn a_few_questions_of_a_large_file_are_asked_at_a_time() {
    let install = Install::new().await;
    let busy = Busy::hook(&install, true, Duration::from_millis(1), "deny").await;
    install.import(&fleet_settings(3_000)).await;

    assert_eq!(busy.asked.load(Ordering::SeqCst), 3_000);
    assert!(busy.most.load(Ordering::SeqCst) <= 16, "{:?}", busy.most);
    let state = install.state().await;
    let set = state["flags"][0]["settings"]["devices"].as_object();
    assert_eq!(set.unwrap().len(), 3_000);
    let logged: Vec<String> = install.log("").await.into_iter().map(|one| one.0).collect();
    assert_eq!(logged, ["create_decision_hook", "import"]);
}

/// The questions of every request together are few, or several files at once would still
/// run the server out of connections.
#[tokio::test]
async fn files_imported_at_once_share_the_questions_the_server_has_out() {
    let install = Install::new().await;
    let busy = Busy::hook(&install, true, Duration::from_millis(5), "deny").await;
    let [f, g, h] = ["f", "g", "h"].map(|flag| {
        fleet_settings(200).replace("\"name\": \"f\"", &format!("\"name\": \"{flag}\""))
    });
    tokio::join!(install.import(&f), install.import(&g), install.import(&h));
    assert_eq!(busy.asked.load(Ordering::SeqCst), 600);
    assert!(busy.most.load(Ordering::SeqCst) <= 16, "{:?}", busy.most);
}

/// A hook that denies is heard whatever its rule for no answer, and the first denial ends
/// the asking.
#[tokio::test]
async fn a_large_file_that_is_denied_is_refused_at_its_first_line_and_asks_no_more() {
    let install = Install::new().await;
    let busy = Busy::hook(&install, false, Duration::ZERO, "allow").await;
    let file = fleet_settings(3_000);
    let (status, answer) = install.post(&install.root, "/v1/import", &file).await;

    assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
    assert_eq!(answer["line"], 3, "{answer}");
    assert!(busy.asked.load(Ordering::SeqCst) <= 32, "{:?}", busy.asked);
    assert_eq!(install.state().await["flags"], json!([]));
    let logged: Vec<String> = install.log("").await.into_iter().map(|one| one.0).collect();
    assert!(logged.len() <= 33, "{logged:?}");
    assert!(logged[1..].iter().all(|action| action == "deny_change"));
}

/// A question that was never sent is not one without an answer: the file is refused in the
/// time the request has, and nothing is said to be unanswered.
#[tokio::test]
async fn a_file_with_more_questions_than_fit_the_request_is_refused() {
    for rule in ["allow", "deny"] {
        let install = Install::giving_up_after(Some(Duration::from_secs(1))).await;
        let busy = Busy::hook(&install, true, Duration::from_millis(300), rule).await;
        let asked = std::time::Instant::now();
        let file = fleet_settings(200);
        let (status, answer) = install.post(&install.root, "/v1/import", &file).await;

        assert_eq!(status, StatusCode::REQUEST_TIMEOUT, "{answer}");
        assert!(asked.elapsed() < Duration::from_secs(1));
        assert!(busy.asked.load(Ordering::SeqCst) < 200);
        let said = answer["error"].as_str().unwrap();
        assert!(said.contains("200") && said.contains("split"), "{said}");
        assert_eq!(install.state().await["flags"], json!([]));
        assert_eq!(install.log("").await.len(), 1);
    }
}

/// A flag the file closes as dropped is off when the import is done, whatever it was set to.
#[tokio::test]
async fn hooks_are_not_asked_about_a_flag_the_file_closes_as_dropped() {
    let install = Install::new().await;
    let service = install.hook(false).await;
    let text = file(&[
        r#""flags": [{"name": "a", "state": "dropped", "settings": {"all_devices": "on"}}]"#,
    ]);
    install.import(&text).await;
    assert_eq!(service.received_requests().await.unwrap().len(), 0);
}

/// The database is free while the hooks decide. What changes then refuses the import only
/// if it would do something else.
#[tokio::test]
async fn a_project_that_changes_while_the_hooks_decide_refuses_another_import() {
    let install = Install::new().await;
    install.import(&sample()).await;
    let busy = Busy::hook(&install, true, Duration::from_millis(300), "deny").await;
    let text = file(&[
        r#""groups": [{"name": "bench", "devices": ["x"]}]"#,
        r#""flags": [{"name": "dark-mode", "settings": {"all_devices": "30%"}}]"#,
    ]);
    let path = "/v1/groups/bench/devices";
    let changes = [
        (Method::POST, "/v1/groups", json!({"name": "other"})),
        (Method::PUT, path, json!({"devices": ["sensor-1"]})),
    ];
    for (allowed, (method, path, body)) in [true, false].into_iter().zip(changes) {
        let before = install.export_of("default").await;
        let meanwhile = async {
            let asked = busy.asked.load(Ordering::SeqCst);
            while busy.asked.load(Ordering::SeqCst) == asked {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            install.ok(method, path, body).await;
        };
        let import = install.post(&install.root, "/v1/import", &text);
        let ((status, answer), ()) = tokio::join!(import, meanwhile);
        if allowed {
            assert_eq!(status, StatusCode::OK, "{answer}");
            // As it was, for the next.
            install.import(&before).await;
        } else {
            assert_eq!(status, StatusCode::CONFLICT, "{answer}");
            let state = install.state().await;
            assert_eq!(state["groups"][1]["devices"], json!(["sensor-1"]));
            assert_eq!(state["flags"][0]["settings"]["all_devices"], "25%");
        }
    }
}

impl Install {
    /// Imports `text` while a hook decides, and makes `change` meanwhile.
    async fn import_while<T>(
        &self,
        busy: &Busy,
        path: &str,
        text: &str,
        change: impl Future<Output = T>,
    ) -> (StatusCode, Value) {
        let asked = busy.asked.load(Ordering::SeqCst);
        let meanwhile = async {
            let waited = async {
                while busy.asked.load(Ordering::SeqCst) == asked {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            };
            tokio::time::timeout(Duration::from_secs(30), waited)
                .await
                .expect("a hook is asked about the import");
            change.await;
        };
        tokio::join!(self.post(&self.root, path, text), meanwhile).0
    }
}

/// Whether a change needs a hook depends on what is beneath it, which can change while the
/// hooks decide on another: by a person's change, or by a check-in no log entry tells of.
#[tokio::test]
async fn a_change_that_comes_to_turn_a_flag_on_while_others_are_decided_is_not_made() {
    let install = Install::new().await;
    install.check_in("d", "1.0.0", &["b"]).await;
    let setup = file(&[
        r#""groups": [{"name": "bench", "devices": ["x"]},
            {"name": "old", "conditions": ["firmware.version<2.0.0"]}]"#,
        r#""flags": [{"name": "a"}, {"name": "b", "settings": {"all_devices": "on"}},
            {"name": "c", "settings": {"groups": {"old": "on"}}}]"#,
    ]);
    install.import(&setup).await;
    let busy = Busy::hook(&install, true, Duration::from_millis(300), "deny").await;
    let asked = r#"{"name": "a", "settings": {"all_devices": "on"}}"#;

    let text = file(&[&format!(
        "\"flags\": [{asked}, {{\"name\": \"b\", \"settings\": {{\"groups\": {{\"bench\": \"on\"}}}}}}]"
    )]);
    let off = install.ok(
        Method::PUT,
        "/v1/flags/b/settings/all",
        json!({"value": "off"}),
    );
    let (status, answer) = install.import_while(&busy, "/v1/import", &text, off).await;
    assert_eq!(status, StatusCode::CONFLICT, "{answer}");

    let text = file(&[&format!(
        "\"flags\": [{asked}, {{\"name\": \"c\", \"settings\": {{\"devices\": {{\"d\": \"on\"}}}}}}]"
    )]);
    let updated = sqlx::query("UPDATE devices SET firmware_version = '2.0.0' WHERE id = 'd'")
        .execute(&install.pool);
    let (status, answer) = install
        .import_while(&busy, "/v1/import", &text, updated)
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{answer}");

    let state = install.state().await;
    assert_eq!(state["flags"][0].get("settings"), None);
    assert_eq!(state["flags"][1]["settings"], json!({"all_devices": "off"}));
    assert_eq!(
        state["flags"][2]["settings"],
        json!({"groups": {"old": "on"}})
    );
}

/// A device that comes to declare a flag while the hooks decide is one it is closed on.
#[tokio::test]
async fn a_flag_is_not_closed_on_what_devices_declared_before() {
    let install = Install::new().await;
    install
        .import(&file(&[r#""flags": [{"name": "a"}, {"name": "b"}]"#]))
        .await;
    let busy = Busy::hook(&install, true, Duration::from_millis(300), "deny").await;
    let text = file(&[
        r#""flags": [{"name": "a", "settings": {"all_devices": "on"}},
        {"name": "b", "state": "dropped"}]"#,
    ]);
    let path = held(&install.preview(&text).await);

    let declares = install.check_in("d1", "1.0.0", &["b"]);
    let (status, answer) = install.import_while(&busy, &path, &text, declares).await;
    assert_eq!(status, StatusCode::CONFLICT, "{answer}");

    // One more makes no difference, and the log has it.
    let path = held(&install.preview(&text).await);
    let declares = install.check_in("d2", "1.0.0", &["b"]);
    let (status, answer) = install.import_while(&busy, &path, &text, declares).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let log = install.log("").await;
    let changes = log.last().unwrap().1["changes"].as_array().unwrap().clone();
    let closed = changes.iter().find(|one| one["flag"] == "b").unwrap();
    assert_eq!(closed["devices"], 2);
}

/// The import held to the dry run `preview`.
fn held(preview: &Value) -> String {
    format!(
        "/v1/import?expected={}",
        preview["digest"].as_str().unwrap()
    )
}

/// What a dry run tells and what its changes do can change though the changes don't.
#[tokio::test]
async fn an_import_is_not_made_when_its_changes_come_to_do_something_else() {
    let install = Install::new().await;
    let setup = file(&[
        r#""groups": [{"name": "bench", "devices": ["x"]}]"#,
        r#""flags": [{"name": "a", "disabled": true}, {"name": "b", "settings": {"all_devices": "50%"}}]"#,
    ]);
    install.import(&setup).await;
    for (part, method, path, body) in [
        (
            r#""flags": [{"name": "a", "settings": {"all_devices": "on"}}]"#,
            Method::DELETE,
            "/v1/flags/a/disable",
            Value::Null,
        ),
        (
            r#""flags": [{"name": "b", "settings": {"groups": {"bench": "60%"}}}]"#,
            Method::PUT,
            "/v1/flags/b/settings/all",
            json!({"value": "10%"}),
        ),
    ] {
        let text = file(&[part]);
        let path_held = held(&install.preview(&text).await);
        install.ok(method, path, body).await;
        let before = install.everything().await;
        let (status, answer) = install.post(&install.root, &path_held, &text).await;
        assert_eq!(status, StatusCode::CONFLICT, "{part}: {answer}");
        assert_eq!(install.everything().await, before);
    }
}

/// The dry run names what it would do, and an import given that does it or nothing.
#[tokio::test]
async fn an_import_can_be_held_to_the_dry_run_that_was_confirmed() {
    let install = Install::new().await;
    install.import(&sample()).await;
    install.check_in("d1", "1.0.0", &["dark-mode"]).await;
    let text = file(&[
        r#""groups": [{"name": "bench", "devices": ["x"]}]"#,
        r#""flags": [{"name": "dark-mode", "state": "dropped"}, {"name": "new"}]"#,
    ]);
    let preview = install.preview(&text).await;
    let digest = preview["digest"].as_str().unwrap().to_owned();
    let held = format!("/v1/import?expected={digest}");
    let changed = json!({"error": "the project or the file has changed since the dry run, \
        so the import would not do what it showed; nothing was changed: run it again"});
    let is_refused = async |text: &str| {
        let before = install.everything().await;
        let answer = install.post(&install.root, &held, text).await;
        assert_eq!(answer, (StatusCode::CONFLICT, changed.clone()));
        assert_eq!(install.everything().await, before);
    };

    // Another file, and then another project.
    is_refused(&text.replace("\"x\"", "\"y\"")).await;
    let on = json!({"devices": ["sensor-1"]});
    let path = "/v1/groups/bench/devices";
    install.ok(Method::PUT, path, on).await;
    is_refused(&text).await;
    let as_before = json!({"devices": ["sensor-1", "sensor-2"]});
    install.ok(Method::PUT, path, as_before).await;

    // Neither a check-in nor the file's layout changes what it does.
    install.check_in("d2", "1.0.0", &["dark-mode"]).await;
    let relaid: Value = serde_json::from_str(&text).unwrap();
    let relaid = serde_json::to_string_pretty(&relaid).unwrap();
    let (status, answer) = install.post(&install.root, &held, &relaid).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["digest"], digest);
    is_refused(&text).await;

    let path = "/v1/import?expect=1";
    let (status, _) = install.post(&install.root, path, &text).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

/// What is written in sets is what the file says, and each change is told in its order.
#[tokio::test]
async fn a_large_file_is_applied_as_it_says() {
    let install = Install::new().await;
    let hook = json!({"url": "https://hooks.example.net", "events": ["flag.setting_set"]});
    install.ok(Method::POST, "/v1/webhooks", hook).await;
    let count = 5_000;
    let mut devices: Vec<String> = (0..count).map(|n| format!("d\"{n}\\ é")).collect();
    devices.sort();
    let values = |site: &str| -> Vec<Value> {
        let fields = json!({"site": site, "owner": "o'x"});
        let all = devices.iter();
        all.map(|id| json!({"id": id, "fields": fields})).collect()
    };
    let settings: serde_json::Map<String, Value> =
        devices.iter().map(|id| (id.clone(), json!("on"))).collect();
    let mut file = json!({
        "version": 1,
        "fields": [{"on": "device", "name": "owner"}, {"on": "device", "name": "site"}],
        "groups": [{"name": "fleet", "devices": devices}],
        "flags": [{"name": "f", "state": "active", "settings": {"devices": settings}}],
        "devices": values("oslo"),
    });
    install.import(&file.to_string()).await;
    assert_eq!(install.state().await, file);

    let queued: Vec<String> = sqlx::query_scalar("SELECT body FROM webhook_deliveries ORDER BY id")
        .fetch_all(&install.pool)
        .await
        .unwrap();
    let told: Vec<Value> = queued
        .iter()
        .map(|body| serde_json::from_str::<Value>(body).unwrap()["data"]["device"].clone())
        .collect();
    assert_eq!(json!(told), file["groups"][0]["devices"]);

    // Again with other values, which replace these.
    file["devices"] = json!(values("bergen"));
    file["groups"][0]["devices"] = json!(["only"]);
    install.import(&file.to_string()).await;
    assert_eq!(install.state().await, file);
}

#[tokio::test]
async fn an_import_is_one_log_entry_with_every_change() {
    let install = Install::new().await;

    let answer = install.import(&sample()).await;

    let log = install.log("").await;
    assert_eq!(log.len(), 1);
    let (action, detail) = &log[0];
    assert_eq!(action, "import");
    assert_eq!(
        detail["flags"],
        json!(["dark-mode", "fast-join", "new-codec", "old-radio"])
    );
    // As answered, but for the lines, which are the file's.
    let mut changes = answer["changes"].clone();
    for change in changes.as_array_mut().unwrap() {
        change.as_object_mut().unwrap().remove("line");
    }
    assert_eq!(detail["changes"], changes);

    // Asked about one flag, it shows that flag's changes.
    let log = install.log("?flag=fast-join").await;
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].1["flags"], json!(["fast-join"]));
    let changes = log[0].1["changes"].as_array().unwrap();
    assert!(changes.len() > 1);
    assert!(changes.iter().all(|change| change["flag"] == "fast-join"));
    assert_eq!(install.log("?flag=other").await, []);

    install.import(&sample()).await;
    assert_eq!(install.log("").await.len(), 1, "nothing changed");
}

#[tokio::test]
async fn webhooks_are_told_of_each_change_to_a_flag() {
    let install = Install::new().await;
    let events = [
        "flag.created",
        "flag.limits_set",
        "flag.setting_set",
        "flag.disabled",
        "flag.frozen",
        "flag.state_set",
    ];
    let hook = json!({"url": "https://hooks.example.net", "events": events});
    install.ok(Method::POST, "/v1/webhooks", hook).await;
    install.import(&sample()).await;

    let path = "/v1/webhooks/1/deliveries";
    let queued = install.ok(Method::GET, path, Value::Null).await;
    let mut told: Vec<&str> = queued["deliveries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|delivery| delivery["type"].as_str().unwrap())
        .collect();
    told.sort_unstable();
    let mut expected = vec!["flag.created"; 4];
    expected.extend(["flag.disabled", "flag.frozen", "flag.limits_set"]);
    expected.extend(["flag.setting_set"; 5]);
    expected.push("flag.state_set");
    assert_eq!(told, expected);
}

/// A file may come before the fleet: what it says of a device waits for it, and goes when
/// the device is removed.
#[tokio::test]
async fn what_a_file_says_of_a_device_waits_for_its_first_check_in() {
    let install = Install::new().await;
    install.import(&sample()).await;
    install.check_in("sensor-1", "1.4.0", &["dark-mode"]).await;

    let shown = install
        .ok(Method::GET, "/v1/devices/sensor-1", Value::Null)
        .await;
    assert_eq!(shown["fields"], json!({"modem": "2.1.3", "site": "oslo"}));
    let groups = install.ok(Method::GET, "/v1/groups", Value::Null).await;
    assert_eq!(groups["groups"][4]["name"], "oslo");
    assert_eq!(groups["groups"][4]["devices"], json!(["sensor-1"]));

    install
        .ok(Method::DELETE, "/v1/devices/sensor-1", Value::Null)
        .await;
    assert_eq!(
        install.state().await["devices"],
        json!([{"id": "sensor-9", "fields": {"site": "store"}}])
    );
}

#[tokio::test]
async fn a_caller_limited_to_groups_or_without_devices_read_exports_nothing() {
    let install = Install::new().await;
    install
        .ok(Method::POST, "/v1/groups", json!({"name": "lab"}))
        .await;
    let role = json!({"name": "blind", "permissions": ["groups.manage"]});
    install.ok(Method::POST, "/v1/roles", role).await;
    for (name, access, status) in [
        (
            "limited",
            json!({"role": "admin", "groups": ["lab"]}),
            StatusCode::FORBIDDEN,
        ),
        ("blind", json!({"role": "blind"}), StatusCode::FORBIDDEN),
        ("viewer", json!({"role": "viewer"}), StatusCode::OK),
    ] {
        let key = install.key(name, access).await;
        let (got, _) = install
            .call(&key, "default", Method::GET, "/v1/export", String::new())
            .await;
        assert_eq!(got, status, "{name}");
    }
}

/// A file larger than what the framework takes by itself: the server's `max_body_bytes` is
/// the only bound.
#[tokio::test]
async fn a_file_of_a_large_group_is_imported() {
    let install = Install::new().await;
    let devices: Vec<String> = (0..40_000)
        .map(|number| format!("a-device-with-a-rather-long-identifier-{number:012}"))
        .collect();
    let text = json!({"version": 1, "groups": [{"name": "all", "devices": devices}]}).to_string();
    assert!(text.len() > 2 * 1024 * 1024);
    let answer = install.preview(&text).await;
    let added = answer["changes"][1]["added"].as_array().unwrap();
    assert_eq!(added.len(), 40_000);
}

// The schema: IOF-275.

#[tokio::test]
async fn the_sample_an_export_and_each_answer_fit_the_schema() {
    let install = Install::new().await;
    install.import(&sample()).await;
    let document: Value = serde_json::from_str(api::OPENAPI).unwrap();
    let sample: Value = serde_json::from_str(&sample()).unwrap();
    let exported = install.state().await;
    let change = file(&[
        r#""groups": [{"name": "oslo", "devices": ["d"]}]"#,
        r#""flags": [{"name": "old-radio", "state": "dropped", "fields": {"ticket": "x"}}]"#,
    ]);
    install.check_in("d1", "1.0.0", &["old-radio"]).await;
    let path = "/v1/import/preview/counts";
    let (_, counts) = install.post(&install.root, path, &change).await;
    assert_eq!(counts["flags"][1]["effect"]["declaring"], 1, "{counts}");
    let answers = [
        ("ImportReach", counts),
        ("Imported", install.preview(&change).await),
        (
            "Imported",
            Install::new().await.import(&sample.to_string()).await,
        ),
        ("ImportFile", sample),
        ("ImportFile", exported),
    ];
    for (name, value) in &answers {
        let mut errors = Vec::new();
        let schema = &document["components"]["schemas"][*name];
        misfits(&document, schema, value, name, &mut errors);
        assert!(errors.is_empty(), "{errors:?}");
    }
}

/// The sample shows every member of the format, and the guide names each.
#[test]
fn the_sample_shows_each_part_of_the_format() {
    let document: Value = serde_json::from_str(api::OPENAPI).unwrap();
    let sample = sample();
    for part in [
        "ImportFile",
        "ImportField",
        "ImportGroup",
        "ImportFlag",
        "ImportDevice",
    ] {
        let schema = &document["components"]["schemas"][part];
        for name in schema["properties"].as_object().unwrap().keys() {
            // The guide shows it apart: in the sample, it would bind every later file.
            if name == "templates_required" {
                assert!(guide().contains("\"templates_required\": true"));
                continue;
            }
            let shown = sample.contains(&format!("\"{name}\":"));
            assert!(shown, "{part}'s \"{name}\" is not in the sample");
        }
    }
}

/// A template that gives a flag every part but an owner, which the guide's sample can take.
fn radio() -> Value {
    json!({
        "name": "radio",
        "description": "Behind a ticket",
        "limits": {"firmware": [{"min": "2.0.0"}], "hardware": ["B"]},
        "fields": {"ticket": "UI-12"},
        "settings": {"all_devices": "25%", "groups": {"bench": "on"}},
    })
}

async fn with_radio() -> Install {
    let install = Install::new().await;
    install.import(&sample()).await;
    install
        .ok(Method::POST, "/v1/flag-templates", radio())
        .await;
    install
}

async fn flag_of(install: &Install, name: &str) -> Value {
    let flags = install.state().await["flags"].clone();
    let flags = flags.as_array().unwrap().clone();
    flags.into_iter().find(|flag| flag["name"] == name).unwrap()
}

/// IOF-361.
#[tokio::test]
async fn a_new_flag_starts_from_its_template_and_the_files_own_values_apply_after_it() {
    let install = with_radio().await;
    let team = install
        .ok(Method::POST, "/v1/teams", json!({"name": "radio"}))
        .await["id"]
        .as_i64()
        .unwrap();
    let mut with_owner = radio();
    with_owner["name"] = json!("owned");
    with_owner["owners"] = json!([{"kind": "team", "id": team}]);
    install
        .ok(Method::POST, "/v1/flag-templates", with_owner)
        .await;
    let text = file(&[r#""flags": [
  {"name": "plain", "template": "radio"},
  {"name": "own", "template": "radio", "description": "Mine",
   "limits": {"hardware": ["C"]},
   "settings": {"all_devices": "50%", "groups": {"bench": "on", "oslo": "off"}},
   "fields": {"ticket": "FW-1"}},
  {"name": "teamed", "template": "owned"},
  {"name": "bare"}
]"#]);

    let dry = install.preview(&text).await;
    let created: Vec<&Value> = dry["changes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|change| change["action"] == "create_flag")
        .collect();
    let named: Vec<(&Value, Option<&Value>)> = created
        .iter()
        .map(|change| (&change["flag"], change.get("template")))
        .collect();
    assert_eq!(
        named,
        [
            (&json!("plain"), Some(&json!("radio"))),
            (&json!("own"), Some(&json!("radio"))),
            (&json!("teamed"), Some(&json!("owned"))),
            (&json!("bare"), None),
        ]
    );
    assert_eq!(
        install.state().await["flags"].as_array().unwrap().len(),
        4,
        "a dry run changes nothing"
    );

    install.import(&text).await;

    let plain = flag_of(&install, "plain").await;
    assert_eq!(
        plain,
        json!({
            "name": "plain",
            "description": "Behind a ticket",
            "template": "radio",
            "state": "active",
            "limits": {"firmware": [{"min": "2.0.0"}], "hardware": ["B"]},
            "settings": {"all_devices": "25%", "groups": {"bench": "on"}},
            "fields": {"ticket": "UI-12"},
        })
    );
    // Where the file says the same thing, it wins, and what it leaves out is the template's.
    let own = flag_of(&install, "own").await;
    assert_eq!(own["template"], "radio");
    assert_eq!(own["description"], "Mine");
    assert_eq!(own["limits"], json!({"hardware": ["C"]}));
    assert_eq!(
        own["settings"],
        json!({"all_devices": "50%", "groups": {"bench": "on", "oslo": "off"}})
    );
    assert_eq!(own["fields"], json!({"ticket": "FW-1"}));
    assert!(flag_of(&install, "bare").await.get("template").is_none());

    // The flag has its template's owner and the importer, and the flags list says the
    // template.
    let listed = install.ok(Method::GET, "/v1/flags", Value::Null).await;
    let teamed = listed["flags"]
        .as_array()
        .unwrap()
        .iter()
        .find(|flag| flag["name"] == "teamed")
        .unwrap();
    assert_eq!(teamed["template"], "owned");
    let owners: Vec<&Value> = teamed["owners"]
        .as_array()
        .unwrap()
        .iter()
        .map(|owner| &owner["kind"])
        .collect();
    assert_eq!(owners.len(), 2, "{teamed}");

    // One log entry holds it all, and the flag's own entry names its template.
    let log = install.log("").await;
    assert_eq!(
        log.iter().filter(|(action, _)| action == "import").count(),
        2
    );
    let entry = &install.log("?flag=plain").await[0].1;
    let create = entry["changes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|change| change["action"] == "create_flag")
        .unwrap();
    assert_eq!(create["template"], "radio");

    // And importing the same file again changes nothing.
    assert_eq!(install.import(&text).await["changes"], json!([]));
}

/// IOF-361.
#[tokio::test]
async fn a_template_that_is_not_there_or_a_flag_that_exists_is_refused_at_its_line() {
    let install = with_radio().await;
    install
        .refuses(
            &file(&[r#""flags": [{"name": "x", "template": "nope"}]"#]),
            2,
            "no flag template is named \"nope\"",
        )
        .await;
    install
        .refuses(
            &file(&[r#""flags": [{"name": "x", "template": " "}]"#]),
            2,
            "the \"template\" of a flag cannot be empty",
        )
        .await;
    install
        .refuses(
            &file(&[r#""flags": [{"name": "dark-mode", "template": "radio"}]"#]),
            2,
            "the flag \"dark-mode\" exists, created from no template: a template is for a new \
             flag",
        )
        .await;
}

/// IOF-360, IOF-361.
#[tokio::test]
async fn a_project_that_requires_templates_refuses_a_file_that_creates_a_flag_without_one() {
    let install = with_radio().await;
    install
        .ok(
            Method::PUT,
            "/v1/flag-template-requirement",
            json!({"required": true}),
        )
        .await;
    let before = install.everything().await;
    let text = file(&[r#""flags": [
  {"name": "fine", "template": "radio"},
  {"name": "bare"}
]"#]);

    install
        .refuses(
            &text,
            4,
            "the project requires every new flag to be created from a flag template: give the \
             flag a \"template\"",
        )
        .await;
    assert_eq!(install.everything().await, before, "whole, not in part");

    // A flag that exists is not new, so a file that only changes it needs no template.
    let change = file(&[r#""flags": [{"name": "dark-mode", "description": "x"}]"#]);
    install.import(&change).await;
    // And with a template, the file is imported.
    install
        .import(&file(&[
            r#""flags": [{"name": "fine", "template": "radio"}]"#,
        ]))
        .await;
    assert_eq!(flag_of(&install, "fine").await["template"], "radio");

    // Turned off again, a flag with none is made.
    install
        .ok(
            Method::PUT,
            "/v1/flag-template-requirement",
            json!({"required": false}),
        )
        .await;
    install
        .import(&file(&[r#""flags": [{"name": "bare"}]"#]))
        .await;
}

/// IOF-278, IOF-361.
#[tokio::test]
async fn an_export_names_each_flags_template_and_a_round_trip_keeps_it() {
    let install = with_radio().await;
    let text = file(&[r#""flags": [
  {"name": "plain", "template": "radio"},
  {"name": "own", "template": "radio", "settings": {"all_devices": "off"}}
]"#]);
    install.import(&text).await;
    let exported = install.export_of("default").await;
    assert_eq!(flag_of(&install, "plain").await["template"], "radio");

    // Into a project with another template of the name, the file's takes its place, and
    // the flags start from it and end the same.
    let put = |path: &'static str, body: String| {
        install.call(&install.root, "lab", Method::POST, path, body)
    };
    let groups =
        file(&[r#""fields": [{"on": "flag", "name": "ticket"}], "groups": [{"name": "bench"}]"#]);
    assert_eq!(put("/v1/import", groups).await.0, StatusCode::OK);
    let other = json!({"name": "radio", "description": "Another"});
    assert_eq!(
        put("/v1/flag-templates", other.to_string()).await.0,
        StatusCode::CREATED
    );
    let (status, answer) = put("/v1/import", exported.clone()).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let answer: Value = serde_json::from_str(&answer).unwrap();
    let replaced = answer["changes"].as_array().unwrap().iter();
    let replaced: Vec<&Value> = replaced
        .filter(|change| change["action"] == "edit_flag_template")
        .collect();
    assert_eq!(replaced.len(), 1, "{answer}");
    assert_eq!(
        replaced[0]["from"],
        json!({"name": "radio", "description": "Another",
        "limits": {}, "owners": [], "fields": {},
        "settings": {"all_devices": null, "groups": {}}})
    );
    assert_eq!(install.export_of("lab").await, exported);

    // The template goes away; the flag still names it, and its export still imports.
    install
        .ok(Method::DELETE, "/v1/flag-templates/radio", Value::Null)
        .await;
    let without = install.export_of("default").await;
    assert!(!without.contains(r#""name": "radio""#), "{without}");
    assert_eq!(install.import(&without).await["changes"], json!([]));
}

/// A connector gives `device` the value `value` of the field `field` at a check-in.
async fn connector_gives(install: &Install, device: &str, field: &str, value: &str) {
    let fields = json!({field: value});
    iof_server::sets::check_in_with_fields(
        &install.pool,
        None,
        None,
        "default",
        device,
        None,
        Some(&fields),
        iof_server::made_groups::Through::UNNAMED,
        NOW,
    )
    .await
    .unwrap();
}

/// IOF-278, IOF-361, IOF-363 to IOF-366: a project's templates, its requirement and the
/// groups a connector's field made go with its export, so it imports into a new project.
#[tokio::test]
async fn templates_the_requirement_and_made_groups_hold_a_round_trip_into_a_new_project() {
    let install = with_radio().await;
    let region = json!({"on": "device", "name": "region", "connector": true,
                        "must_be_known": false, "makes_groups": true, "max_groups": 5});
    install
        .import(&json!({"version": 1, "fields": [region]}).to_string())
        .await;
    connector_gives(&install, "sensor-1", "region", "north").await;
    install
        .import(&file(&[
            r#""flags": [{"name": "plain", "template": "radio"}]"#,
        ]))
        .await;
    let required = json!({"required": true});
    install
        .ok(Method::PUT, "/v1/flag-template-requirement", required)
        .await;

    let exported = install.export_of("default").await;
    let state: Value = serde_json::from_str(&exported).unwrap();
    assert!(
        state["fields"].as_array().unwrap().contains(&region),
        "{state}"
    );
    let made = json!({"name": "region=north", "match": {"region": "north"}, "made_by": "region"});
    assert!(
        state["groups"].as_array().unwrap().contains(&made),
        "{state}"
    );
    assert_eq!(
        state["templates"],
        json!([radio(), {"name": "starter", "description": "Joins faster"}])
    );
    assert_eq!(state["templates_required"], true);

    let (status, answer) = install
        .call(
            &install.root,
            "lab",
            Method::POST,
            "/v1/import",
            exported.clone(),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(install.export_of("lab").await, exported);
    let (_, groups) = install
        .call(
            &install.root,
            "lab",
            Method::GET,
            "/v1/groups",
            String::new(),
        )
        .await;
    assert!(groups.contains(r#""made_by":"region""#), "{groups}");
    let (_, required) = install
        .call(
            &install.root,
            "lab",
            Method::GET,
            "/v1/flag-template-requirement",
            String::new(),
        )
        .await;
    assert_eq!(required, r#"{"required":true}"#);
    // And it changes nothing of the project it came from.
    assert_eq!(install.import(&exported).await["changes"], json!([]));
}

/// What a file says of templates, the requirement and made groups that can't be.
#[tokio::test]
async fn templates_the_requirement_and_made_groups_are_refused_at_their_line() {
    let install = Install::new().await;
    let reason = "\"templates_required\" is only true: an import requires no less, so leave it out";
    install
        .refuses(&file(&[r#""templates_required": false"#]), 2, reason)
        .await;
    let reason = "the project has no flag template to require: give one in \"templates\"";
    install
        .refuses(&file(&[r#""templates_required": true"#]), 2, reason)
        .await;
    let away = r#""templates": [{"name": "t", "settings": {"groups": {"nowhere": "on"}}}]"#;
    let reason =
        "the flag template \"t\" names no group \"nowhere\", in the project or in the file";
    install.refuses(&file(&[away]), 2, reason).await;
    let wrong = r#""templates": [{"name": "t", "colour": "red"}]"#;
    let reason = "unknown field `colour`, expected one of `description`, `limits`, `owners`, \
                  `fields`, `settings`, `attachments`";
    install.refuses(&file(&[wrong]), 2, reason).await;

    let fields = r#""fields": [
{"on": "device", "name": "site"},
{"on": "device", "name": "region", "connector": true, "must_be_known": false, "makes_groups": true}
]"#;
    let unmarked = r#""groups": [{"name": "site=a", "match": {"site": "a"}, "made_by": "site"}]"#;
    let reason = "the device field \"site\" makes no groups, so it made no group \"site=a\"";
    install.refuses(&file(&[fields, unmarked]), 6, reason).await;
    let named =
        r#""groups": [{"name": "north", "match": {"region": "north"}, "made_by": "region"}]"#;
    let reason = "a group the field \"region\" makes is named \"region=value\" and matches \
                  that value";
    install.refuses(&file(&[fields, named]), 6, reason).await;
    let marked = r#""fields": [{"on": "device", "name": "site", "makes_groups": true}]"#;
    let reason = "only a field the connector or a plugin sets makes groups";
    install.refuses(&file(&[marked]), 2, reason).await;

    let made = r#""groups": [{"name": "region=north", "match": {"region": "north"}, "made_by": "region"}]"#;
    install.import(&file(&[fields, made])).await;
    let changed = r#""groups": [{"name": "region=north", "match": {"region": "south"}}]"#;
    let reason =
        "the field \"region\" made the group \"region=north\", so its condition can't change";
    install.refuses(&file(&[changed]), 2, reason).await;
    let ordinary = r#""groups": [{"name": "site=a", "made_by": "site"}]"#;
    install
        .import(&file(&[r#""groups": [{"name": "site=a"}]"#]))
        .await;
    let reason = "the group \"site=a\" exists, and no field made it";
    install.refuses(&file(&[ordinary]), 2, reason).await;
}

/// IOF-357, IOF-221: a hook is asked what a template turns on, and told its template.
#[tokio::test]
async fn a_hook_is_asked_about_what_a_template_turns_on_in_a_file_and_told_the_template() {
    let install = with_radio().await;
    let service = install.hook(false).await;
    let before = install.export_of("default").await;
    let text = file(&[r#""flags": [{"name": "plain", "template": "radio"}]"#]);

    let (status, answer) = install.post(&install.root, "/v1/import", &text).await;

    assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
    assert_eq!(
        install.export_of("default").await,
        before,
        "no flag is made"
    );
    let asked = service.received_requests().await.unwrap();
    assert!(!asked.is_empty());
    for request in asked {
        let question: Value = serde_json::from_slice(&request.body).unwrap();
        assert_eq!(question["type"], "flag.setting_set");
        assert_eq!(question["data"]["flag"], "plain");
        assert_eq!(question["data"]["template"], "radio");
    }
}

/// IOF-357: a template that turns nothing on asks nothing.
#[tokio::test]
async fn a_template_that_turns_no_device_on_is_not_put_to_the_hooks_by_a_file() {
    let install = Install::new().await;
    install
        .ok(
            Method::POST,
            "/v1/flag-templates",
            json!({"name": "quiet", "limits": {"hardware": ["B"]},
                   "settings": {"all_devices": "off"}}),
        )
        .await;
    let service = install.hook(false).await;

    install
        .import(&file(&[
            r#""flags": [{"name": "plain", "template": "quiet"}]"#,
        ]))
        .await;

    assert_eq!(service.received_requests().await.unwrap().len(), 0);
    assert_eq!(flag_of(&install, "plain").await["template"], "quiet");
}

/// A project with the devices `d1` and `d2`, which declare the flags `f`, `g` and `h`, and
/// groups that set them: `beta` sets `f` on, `quiet` sets it off, `eu` holds devices by
/// their region and sets `g` on, and `plain` sets nothing, where all devices have `h` off.
async fn with_grouped_flags() -> Install {
    let install = Install::new().await;
    for device in ["d1", "d2"] {
        install.check_in(device, "1.0.0", &["f", "g", "h"]).await;
    }
    let setup = file(&[
        r#""fields": [{"on": "device", "name": "region"}]"#,
        r#""groups": [{"name": "beta", "devices": ["d2"]}, {"name": "quiet", "devices": []},
            {"name": "eu", "match": {"region": "eu"}}, {"name": "plain", "devices": []}]"#,
        r#""flags": [{"name": "f", "settings": {"groups": {"beta": "on", "quiet": "off"}}},
            {"name": "g", "settings": {"groups": {"eu": "on"}}},
            {"name": "h", "settings": {"all_devices": "off"}}]"#,
    ]);
    install.import(&setup).await;
    install
}

/// What a hook was asked, in order.
async fn questions(service: &MockServer) -> Vec<Value> {
    let asked = service.received_requests().await.unwrap();
    asked
        .iter()
        .map(|request| serde_json::from_slice(&request.body).unwrap())
        .collect()
}

/// Files imported first, API calls made then, the file, the line it is refused at and what
/// the hook is asked.
type Case<'a> = (&'a [&'a String], &'a [Call<'a>], &'a String, usize, Value);

/// A `PUT` of the body to the path.
type Call<'a> = (&'a str, Value);

/// IOF-277: an import is one change, so the hooks are asked about what the file leaves. A
/// file that only says who a group holds, or a device's values, turns a flag on for a
/// device through a group that sets it on, and that setting is put to the hooks.
#[tokio::test]
async fn a_hook_is_asked_about_a_flag_a_file_turns_on_through_a_group() {
    let stored_on = file(&[r#""groups": [{"name": "beta", "devices": ["d1", "d2"]}]"#]);
    let by_value = file(&[r#""devices": [{"id": "d1", "fields": {"region": "eu"}}]"#]);
    // All devices have `f` on, and `d1` is held off by `quiet`.
    let held_off: &[Call] = &[
        ("/v1/flags/f/settings/all", json!({"value": "on"})),
        ("/v1/groups/quiet/devices", json!({"devices": ["d1"]})),
    ];
    // A new group set on in the file: its own setting turns on no device it holds as
    // stored, so only the members it is given make it turn one on.
    let set_in_file = file(&[
        r#""groups": [{"name": "quiet", "devices": []}, {"name": "gamma", "devices": ["d1"]}]"#,
        r#""flags": [{"name": "f", "settings": {"all_devices": "on",
            "groups": {"beta": "on", "quiet": "off", "gamma": "on"}}}]"#,
    ]);
    let let_go = file(&[r#""groups": [{"name": "quiet", "devices": []}]"#]);
    let in_us = file(&[r#""devices": [{"id": "d1", "fields": {"region": "us"}}]"#]);
    let condition = file(&[r#""groups": [{"name": "eu", "match": {"region": "us"}}]"#]);
    // `m` is on for all devices but those without a `tier`, which `vip` needs known: a
    // condition that no longer uses it lets them go.
    let needs_tier = file(&[
        r#""fields": [{"on": "device", "name": "tier", "must_be_known": true}]"#,
        r#""groups": [{"name": "vip", "match": {"tier": "vip"}}]"#,
        r#""flags": [{"name": "m", "settings": {"all_devices": "on", "groups": {"vip": "off"}}}]"#,
    ]);
    let no_tier = file(&[r#""groups": [{"name": "vip", "match": {"region": "eu"}}]"#]);
    let group = |flag: &str, group: &str| json!({"flag": flag, "scope": "group", "group": group, "value": "on"});
    let all = |flag: &str| json!({"flag": flag, "scope": "all", "value": "on"});
    let cases: [Case; 6] = [
        (&[], &[], &stored_on, 2, group("f", "beta")),
        (&[], &[], &by_value, 2, group("g", "eu")),
        (&[], held_off, &set_in_file, 4, group("f", "gamma")),
        (&[], held_off, &let_go, 2, all("f")),
        (&[&in_us], &[], &condition, 2, group("g", "eu")),
        (&[&needs_tier], &[], &no_tier, 2, all("m")),
    ];
    for (setup, calls, text, line, asked) in cases {
        let install = with_grouped_flags().await;
        for setup in setup {
            install.import(setup).await;
        }
        for (path, body) in calls {
            install.ok(Method::PUT, path, body.clone()).await;
        }
        let service = install.hook(false).await;
        let before = install.everything().await.0;

        let (status, answer) = install.post(&install.root, "/v1/import", text).await;

        assert_eq!(status, StatusCode::FORBIDDEN, "{text}: {answer}");
        assert_eq!(answer["line"], line, "{text}: {answer}");
        assert!(answer["error"].as_str().unwrap().contains("release freeze"));
        assert_eq!(install.everything().await.0, before);
        let questions = questions(&service).await;
        let regrouped: Vec<&Value> = questions
            .iter()
            .filter(|question| question["data"]["regrouped"] == true)
            .collect();
        assert_eq!(regrouped.len(), 1, "{text}: {questions:?}");
        let mut expected = asked;
        expected["regrouped"] = json!(true);
        expected["by"] = json!("root");
        expected["by_kind"] = json!("key");
        if let Some(from) = regrouped[0]["data"].get("from") {
            expected["from"] = from.clone();
        }
        assert_eq!(regrouped[0]["type"], "flag.setting_set");
        assert_eq!(regrouped[0]["data"], expected, "{text}");
        let log = install.log("").await;
        assert_eq!(log.last().unwrap().0, "deny_change");
    }
}

/// IOF-224, IOF-221: a file that turns no device on asks no hook, though it changes who a
/// group holds.
#[tokio::test]
async fn a_file_that_regroups_devices_and_turns_none_on_asks_no_hook() {
    let files = [
        file(&[r#""groups": [{"name": "quiet", "devices": ["d1"]}]"#]),
        file(&[r#""groups": [{"name": "plain", "devices": ["d1", "d2"]}]"#]),
        file(&[r#""groups": [{"name": "beta", "devices": []}]"#]),
    ];
    for text in files {
        let install = with_grouped_flags().await;
        let service = install.hook(false).await;
        install.import(&text).await;
        assert_eq!(questions(&service).await, Vec::<Value>::new(), "{text}");
    }
}

/// What the hooks were asked about is what is written: a device that comes to meet a
/// group's new condition while the hooks decide would turn on a flag no hook was asked
/// about, so the import is refused.
#[tokio::test]
async fn a_flag_that_comes_to_be_turned_on_while_the_hooks_decide_refuses_the_import() {
    let install = with_grouped_flags().await;
    install
        .import(&file(&[
            r#""groups": [{"name": "new", "conditions": ["firmware.version>=3.0.0"]}]"#,
            r#""flags": [{"name": "k", "settings": {"groups": {"new": "on"}}}]"#,
        ]))
        .await;
    let busy = Busy::hook(&install, true, Duration::from_millis(300), "deny").await;
    let text = file(&[r#""groups": [{"name": "beta", "devices": ["d1", "d2"]},
            {"name": "new", "conditions": ["firmware.version>=2.0.0"]}]"#]);
    let before = install.state().await;

    let updated = sqlx::query("UPDATE devices SET firmware_version = '2.0.0' WHERE id = 'd2'")
        .execute(&install.pool);
    let (status, answer) = install
        .import_while(&busy, "/v1/import", &text, updated)
        .await;

    assert_eq!(status, StatusCode::CONFLICT, "{answer}");
    assert_eq!(install.state().await, before);
    // Asked again, the hooks hear of both, and it is made.
    let (status, answer) = install.post(&install.root, "/v1/import", &text).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
}

/// A device that a flag's widened limits let in is asked about as the limits, and not as one
/// its new group turns on, though the file moves it too.
#[tokio::test]
async fn a_device_widened_limits_let_in_is_asked_about_as_the_limits() {
    let install = with_grouped_flags().await;
    install
        .import(&file(&[
            r#""flags": [{"name": "h", "limits": {"hardware": ["Z"]}, "settings": {"all_devices": "on"}}]"#,
        ]))
        .await;
    let service = install.hook(false).await;
    let text = file(&[
        r#""groups": [{"name": "plain", "devices": ["d1"]}]"#,
        r#""flags": [{"name": "h", "limits": {"hardware": ["B", "Z"]}, "settings": {"all_devices": "on"}}]"#,
    ]);

    let (status, answer) = install.post(&install.root, "/v1/import", &text).await;

    assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
    assert_eq!(answer["line"], 3, "{answer}");
    let questions = questions(&service).await;
    assert_eq!(questions.len(), 1, "{questions:?}");
    assert_eq!(questions[0]["type"], "flag.limits_set");
}

/// Widened limits in the same file do not hide a group's setting that turns a device on:
/// the limits alone would leave it off, so the hooks hear of both.
#[tokio::test]
async fn a_group_setting_is_asked_about_beside_the_limits_that_widen_in_the_same_file() {
    let install = with_grouped_flags().await;
    let settings = r#""settings": {"groups": {"beta": "on", "quiet": "off"}}"#;
    install
        .import(&file(&[&format!(
            r#""flags": [{{"name": "f", "limits": {{"hardware": ["Z"]}}, {settings}}}]"#
        )]))
        .await;
    let service = install.hook(false).await;
    let text = file(&[
        r#""groups": [{"name": "beta", "devices": ["d1", "d2"]}]"#,
        &format!(r#""flags": [{{"name": "f", "limits": {{"hardware": ["B", "Z"]}}, {settings}}}]"#),
    ]);

    let (status, answer) = install.post(&install.root, "/v1/import", &text).await;

    assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
    assert_eq!(answer["line"], 2, "{answer}");
    let questions = questions(&service).await;
    let regrouped = questions
        .iter()
        .find(|question| question["data"]["regrouped"] == true)
        .unwrap_or_else(|| panic!("{questions:?}"));
    assert_eq!(
        regrouped["data"],
        json!({"flag": "f", "scope": "group", "group": "beta", "value": "on",
               "regrouped": true, "by": "root", "by_kind": "key"})
    );
}

/// Imports `setup`, then `text` with a hook that denies everything, and answers what the
/// import did and the data of each question about a setting that regrouping turns on.
async fn regrouped_beside(setup: &[&str], text: &[&str]) -> (StatusCode, Value, Vec<Value>) {
    let install = with_grouped_flags().await;
    install.import(&file(setup)).await;
    let service = install.hook(false).await;
    let (status, answer) = install.post(&install.root, "/v1/import", &file(text)).await;
    let regrouped = questions(&service)
        .await
        .into_iter()
        .map(|question| question["data"].clone());
    let regrouped = regrouped.filter(|data| data["regrouped"] == true);
    (status, answer, regrouped.collect())
}

/// A flag's own change in the same file covers a device only where it turns the device on
/// through the setting that did before the file moved it: a device that leaves one group
/// set on for another is asked about the other, whatever the limits or the flag's state.
#[tokio::test]
async fn a_device_moved_to_another_group_set_on_is_asked_about_that_group() {
    let alpha = r#""groups": [{"name": "alpha", "devices": ["d1"]}]"#;
    let settings = r#""settings": {"groups": {"alpha": "on", "beta": "on", "quiet": "off"}}"#;
    let moved = r#""groups": [{"name": "alpha", "devices": []},
        {"name": "beta", "devices": ["d1", "d2"]}]"#;
    let flag = |more: &str| format!(r#""flags": [{{"name": "f", {more}, {settings}}}]"#);
    let cases = [
        (
            flag(r#""limits": {"hardware": ["Z"]}"#),
            flag(r#""limits": {"hardware": ["B", "Z"]}"#),
        ),
        (flag(r#""state": "dropped""#), flag(r#""state": "active""#)),
    ];
    for (before, after) in cases {
        let (status, answer, regrouped) =
            regrouped_beside(&[alpha, &before], &[moved, &after]).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{after}: {answer}");
        assert_eq!(
            regrouped,
            [
                json!({"flag": "f", "scope": "group", "group": "beta", "value": "on",
                    "regrouped": true, "by": "root", "by_kind": "key"})
            ],
            "{after}"
        );
    }
}

/// Wider limits in the same file hide no setting that a device's new groups, values or
/// fields held off bring to turn it on.
#[tokio::test]
async fn wider_limits_in_the_same_file_hide_no_setting_regrouping_turns_on() {
    let narrow = r#""limits": {"hardware": ["Z"]}"#;
    let wide = r#""limits": {"hardware": ["B", "Z"]}"#;
    let flag = |name: &str, limits: &str, settings: &str| {
        format!(r#""flags": [{{"name": "{name}", {limits}, "settings": {settings}}}]"#)
    };
    let percentage = r#"{"groups": {"beta": "100%", "quiet": "off"}}"#;
    let all = r#"{"all_devices": "on", "groups": {"beta": "on", "quiet": "off"}}"#;
    let needs = r#"{"all_devices": "on", "groups": {"vip": "off"}}"#;
    let tier = r#""fields": [{"on": "device", "name": "tier", "must_be_known": true}]"#;
    let cases = [
        (
            vec![flag("f", narrow, percentage)],
            vec![
                r#""groups": [{"name": "beta", "devices": ["d1", "d2"]}]"#.to_owned(),
                flag("f", wide, percentage),
            ],
            json!({"flag": "f", "scope": "group", "group": "beta", "value": "100%"}),
        ),
        (
            vec![
                r#""groups": [{"name": "quiet", "devices": ["d1"]}]"#.to_owned(),
                flag("f", narrow, all),
            ],
            vec![
                r#""groups": [{"name": "quiet", "devices": []}]"#.to_owned(),
                flag("f", wide, all),
            ],
            json!({"flag": "f", "scope": "all", "value": "on"}),
        ),
        (
            vec![
                tier.to_owned(),
                r#""groups": [{"name": "vip", "match": {"tier": "vip"}}]"#.to_owned(),
                flag("h", narrow, needs),
            ],
            vec![
                r#""groups": [{"name": "vip", "match": {"region": "eu"}}]"#.to_owned(),
                flag("h", wide, needs),
            ],
            json!({"flag": "h", "scope": "all", "value": "on"}),
        ),
    ];
    for (setup, text, asked) in cases {
        let setup: Vec<&str> = setup.iter().map(String::as_str).collect();
        let text: Vec<&str> = text.iter().map(String::as_str).collect();
        let (status, answer, regrouped) = regrouped_beside(&setup, &text).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{text:?}: {answer}");
        let mut expected = asked;
        expected["regrouped"] = json!(true);
        expected["by"] = json!("root");
        expected["by_kind"] = json!("key");
        assert!(regrouped.contains(&expected), "{text:?}: {regrouped:?}");
    }
}

/// A device that wider limits turn on through the group that held it already is asked
/// about as the limits, and a file that only moves devices toward off asks nothing.
#[tokio::test]
async fn wider_limits_are_not_asked_about_twice_and_moves_toward_off_not_at_all() {
    let settings = r#""settings": {"groups": {"beta": "on", "quiet": "off"}}"#;
    let flag = |limits: &str| {
        format!(r#""flags": [{{"name": "f", "limits": {{"hardware": {limits}}}, {settings}}}]"#)
    };
    let in_beta = r#""groups": [{"name": "beta", "devices": ["d1", "d2"]}]"#;
    let (_, answer, regrouped) = regrouped_beside(
        &[in_beta, &flag(r#"["Z"]"#)],
        &[
            r#""groups": [{"name": "plain", "devices": ["d1"]},
                {"name": "eu", "match": {"region": "us"}}]"#,
            r#""devices": [{"id": "d1", "fields": {"region": "us"}}]"#,
            &flag(r#"["B", "Z"]"#),
        ],
    )
    .await;
    // `g` is turned on for `d1` by `eu`, through its new value.
    let flags: Vec<&Value> = regrouped.iter().map(|data| &data["flag"]).collect();
    assert_eq!(flags, [&json!("g")], "{answer}");

    let (status, answer, regrouped) = regrouped_beside(
        &[in_beta],
        &[
            r#""groups": [{"name": "beta", "devices": []},
                {"name": "quiet", "devices": ["d1", "d2"]},
                {"name": "eu", "match": {"region": "nowhere"}}]"#,
            r#""devices": [{"id": "d2", "fields": {"region": "us"}}]"#,
            &flag(r#"["Z"]"#),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(regrouped, Vec::<Value>::new());
}

// Choices for a field's values (IOF-401).

/// A file that defines a field's choices and gives its values in them is imported, and the
/// lists come back in an export and import into another project as they were.
#[tokio::test]
async fn a_file_defines_choices_with_values_in_them_and_the_lists_survive_a_round_trip() {
    let install = Install::new().await;
    let given = json!({
        "version": 1,
        "fields": [
            {"on": "device", "name": "tier", "choices": ["standard", "vip"]},
            {"on": "flag", "name": "state", "choices": ["open", "done"]},
        ],
        "templates": [{"name": "radio", "fields": {"state": "open"}}],
        "flags": [{"name": "new-radio", "fields": {"state": "done"}}],
        "devices": [{"id": "d1", "fields": {"tier": "vip"}}],
    });
    install.import(&given.to_string()).await;

    let exported = install.export_of("default").await;
    let state: Value = serde_json::from_str(&exported).unwrap();
    assert_eq!(state["fields"], given["fields"]);
    let (status, answer) = install
        .call(
            &install.root,
            "lab",
            Method::POST,
            "/v1/import",
            exported.clone(),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(install.export_of("lab").await, exported);
    let again = install.import(&exported).await;
    assert_eq!(again["changes"], json!([]));
}

/// A value outside the choices, the project's or the file's, is refused at its line.
#[tokio::test]
async fn a_value_outside_a_fields_choices_is_refused_at_its_line() {
    let install = Install::new().await;
    let defined = json!({
        "version": 1,
        "fields": [
            {"on": "device", "name": "tier", "choices": ["standard", "vip"]},
            {"on": "flag", "name": "state", "choices": ["open", "done"]},
        ],
    });
    install.import(&defined.to_string()).await;

    let device = r#""devices": [{"id": "d1", "fields": {"tier": "gold"}}]"#;
    let reason = "\"gold\" is not one of the choices of the field \"tier\": \"standard\", \"vip\"";
    install.refuses(&file(&[device]), 2, reason).await;
    let flag = r#""flags": [{"name": "new-radio", "fields": {"state": "Open"}}]"#;
    let reason = "\"Open\" is not one of the choices of the field \"state\": \"open\", \"done\"";
    install.refuses(&file(&[flag]), 2, reason).await;
    let template = r#""templates": [{"name": "radio", "fields": {"state": "later"}}]"#;
    let reason = "the flag template \"radio\" gives \"later\" is not one of the choices of the \
                  field \"state\": \"open\", \"done\"";
    install.refuses(&file(&[template]), 2, reason).await;

    // Those the file gives are the ones a value is held to.
    let changed = [
        r#""fields": [{"on": "device", "name": "tier", "choices": ["gold"]}]"#,
        r#""devices": [{"id": "d1", "fields": {"tier": "vip"}}]"#,
    ];
    let reason = "\"vip\" is not one of the choices of the field \"tier\": \"gold\"";
    install.refuses(&file(&changed), 3, reason).await;
}

/// A file that gives a list over values it leaves as they are is refused at the list, naming
/// them; one that changes them too is imported, and leaving the list out keeps it.
#[tokio::test]
async fn a_file_that_gives_a_list_over_values_it_leaves_outside_it_is_refused() {
    let install = Install::new().await;
    let given = json!({
        "version": 1,
        "fields": [
            {"on": "device", "name": "tier"},
            {"on": "flag", "name": "state"},
        ],
        "templates": [{"name": "radio", "fields": {"state": "later"}}],
        "flags": [{"name": "new-radio", "fields": {"state": "wip"}}],
        "devices": [
            {"id": "d1", "fields": {"tier": "gold"}},
            {"id": "d2", "fields": {"tier": "silver"}},
        ],
    });
    install.import(&given.to_string()).await;

    let list = r#""fields": [{"on": "device", "name": "tier", "choices": ["standard", "vip"]}]"#;
    let reason = "the device field \"tier\" has values outside these choices: \"gold\", \
                  \"silver\"; change them first";
    install.refuses(&file(&[list]), 2, reason).await;
    let list = r#""fields": [{"on": "flag", "name": "state", "choices": ["open", "done"]}]"#;
    let reason = "the flag field \"state\" has values outside these choices: \"later\", \
                  \"wip\"; change them first";
    install.refuses(&file(&[list]), 2, reason).await;

    let fixed = json!({
        "version": 1,
        "fields": [{"on": "device", "name": "tier", "choices": ["standard", "vip"]}],
        "devices": [
            {"id": "d1", "fields": {"tier": "vip"}},
            {"id": "d2", "fields": {"tier": "standard"}},
        ],
    });
    let answer = install.import(&fixed.to_string()).await;
    assert_eq!(
        lines_and_actions(&answer),
        [
            (1, "set_field_choices"),
            (1, "set_device_fields"),
            (1, "set_device_fields")
        ]
    );
    let unsaid = r#""fields": [{"on": "device", "name": "tier"}]"#;
    install.import(&file(&[unsaid])).await;
    assert_eq!(
        install.state().await["fields"][0],
        json!({"on": "device", "name": "tier", "choices": ["standard", "vip"]})
    );
}
