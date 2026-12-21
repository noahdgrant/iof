//! Flag templates, and creating a flag from one (IOF-353 to IOF-359) or with limits of its
//! own (IOF-368 to IOF-370), alone or with many others in one change (IOF-374, IOF-375). See `design/templates.md`. The decision hooks listen on a local port.

use iof_server_test_support::database as test_database;

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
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
use iof_server::{api, database, projects, resolve};

/// The clock's first reading in every test, in Unix milliseconds.
const NOW: i64 = 1_764_633_600_000;

struct Install {
    _dir: tempfile::TempDir,
    pool: sqlx::AnyPool,
    router: Router,
    root: String,
    clock: Arc<AtomicI64>,
}

impl Install {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = test_database::database(dir.path());
        database::migrate(&path).await.unwrap();
        let pool = database::pool(&path).await.unwrap();
        let mut connection = pool.acquire().await.unwrap();
        let (_, root) = keys::create_system_admin(&mut connection, "root", "test", 1)
            .await
            .unwrap();
        projects::create(&mut connection, "lab", 1).await.unwrap();
        drop(connection);
        let clock = Arc::new(AtomicI64::new(NOW));
        let read = clock.clone();
        let router = api::router_deciding(
            pool.clone(),
            false,
            Arc::new(move || read.load(Ordering::SeqCst)),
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
            clock,
        }
    }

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

    async fn send(&self, method: Method, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        self.call(&self.root, "default", method, path, body).await
    }

    async fn ok(&self, method: Method, path: &str, body: Option<Value>) -> Value {
        let (status, answer) = self.send(method.clone(), path, body).await;
        assert!(status.is_success(), "{method} {path}: {status} {answer}");
        answer
    }

    /// The token of a new operator key with `access`, such as `{"level": "viewer"}`.
    async fn key(&self, name: &str, access: Value) -> String {
        let mut body = json!({"name": name, "kind": "operator"});
        body.as_object_mut()
            .unwrap()
            .extend(access.as_object().unwrap().clone());
        let made = self.ok(Method::POST, "/v1/keys", Some(body)).await;
        made["key"].as_str().unwrap().to_owned()
    }

    async fn group(&self, name: &str) {
        self.ok(Method::POST, "/v1/groups", Some(json!({"name": name})))
            .await;
    }

    /// The group "beta", the flag field "ticket" and the team "radio", returning its ID.
    async fn parts(&self) -> i64 {
        self.group("beta").await;
        self.ok(
            Method::POST,
            "/v1/fields",
            Some(json!({"on": "flag", "name": "ticket"})),
        )
        .await;
        let team = self
            .ok(Method::POST, "/v1/teams", Some(json!({"name": "radio"})))
            .await;
        team["id"].as_i64().unwrap()
    }

    async fn template(&self, template: Value) -> Value {
        self.ok(Method::POST, "/v1/flag-templates", Some(template))
            .await
    }

    async fn create(&self, flag: &str, template: &str) -> (StatusCode, Value) {
        let body = json!({"name": flag, "template": template});
        self.send(Method::POST, "/v1/flags", Some(body)).await
    }

    /// The flags of the default project.
    async fn flags(&self) -> Vec<Value> {
        self.ok(Method::GET, "/v1/flags", None).await["flags"]
            .as_array()
            .unwrap()
            .clone()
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

    /// `device` checks in for the first time, with firmware that declares `new-radio` and
    /// `other-radio`.
    async fn device(&self, device: &str) {
        let now = self.clock.load(Ordering::SeqCst);
        let report = Report {
            version: (1, 0),
            device_id: device.to_owned(),
            sequence: 1,
            held_set: None,
            full: Some(Full {
                firmware_version: "1.0.0".to_owned(),
                hardware_revision: "B".to_owned(),
                declared: ["new-radio", "other-radio"]
                    .map(|name| Declared {
                        name: name.to_owned(),
                        restart: false,
                    })
                    .to_vec(),
            }),
            states: Vec::new(),
            refusal: None,
            key_ids: Some(vec![1]),
            fields: None,
            take: None,
        };
        let pool = &self.pool;
        iof_server::sets::check_in(pool, None, "default", device, Some(&report), now)
            .await
            .unwrap();
    }

    /// What creating `flag` from `template` would do.
    async fn preview(&self, template: &str, flag: &str) -> (StatusCode, Value) {
        let path = format!("/v1/flag-templates/{template}/preview");
        let body = json!({"flag": flag});
        self.send(Method::POST, &path, Some(body)).await
    }

    async fn hook(&self, url: &str) {
        let body = json!({"url": url, "timeout_ms": 30000, "on_no_answer": "deny"});
        self.ok(Method::POST, "/v1/decision-hooks", Some(body))
            .await;
    }
}

/// A template with every part, whose owner is the team `team`.
fn every_part(name: &str, team: i64) -> Value {
    json!({
        "name": name,
        "description": "Behind a ticket",
        "limits": {"firmware": [{"min": "2.0.0"}], "hardware": ["B"]},
        "owners": [{"kind": "team", "id": team}],
        "fields": {"ticket": "UI-12"},
        "settings": {"all_devices": "25%", "groups": {"beta": "on"}},
    })
}

async fn service(body: Value) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(matchers::method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(&server)
        .await;
    server
}

async fn allowing() -> MockServer {
    service(json!({"allow": true})).await
}

async fn denying() -> MockServer {
    service(json!({"allow": false, "reason": "release freeze"})).await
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

/// IOF-353.
#[tokio::test]
async fn a_template_with_every_part_and_one_with_none_is_made_read_changed_and_deleted() {
    let install = Install::new().await;
    let team = install.parts().await;

    let full = install.template(every_part("radio", team)).await;
    let bare = install.template(json!({"name": "bare"})).await;

    let shown = json!({
        "name": "radio",
        "created_at": NOW,
        "description": "Behind a ticket",
        "limits": {"firmware": [{"min": "2.0.0"}], "hardware": ["B"]},
        "owners": [{"kind": "team", "id": team, "name": "radio"}],
        "fields": {"ticket": "UI-12"},
        "settings": {"all_devices": "25%", "groups": {"beta": "on"}},
        "attachments": [],
    });
    let empty = json!({
        "name": "bare",
        "created_at": NOW,
        "description": "",
        "limits": {"firmware": [], "hardware": []},
        "owners": [],
        "fields": {},
        "settings": {"all_devices": null, "groups": {}},
        "attachments": [],
    });
    assert_eq!(full, shown);
    assert_eq!(bare, empty);
    assert_eq!(
        install.ok(Method::GET, "/v1/flag-templates", None).await,
        json!({"templates": [empty, shown]})
    );
    assert_eq!(
        install
            .ok(Method::GET, "/v1/flag-templates/radio", None)
            .await,
        shown
    );

    install.clock.store(NOW + 1000, Ordering::SeqCst);
    let changed = install
        .ok(
            Method::PUT,
            "/v1/flag-templates/radio",
            Some(json!({"description": "Now with less"})),
        )
        .await;
    assert_eq!(
        changed,
        json!({
            "name": "radio",
            "created_at": NOW,
            "description": "Now with less",
            "limits": {"firmware": [], "hardware": []},
            "owners": [],
            "fields": {},
            "settings": {"all_devices": null, "groups": {}},
            "attachments": [],
        })
    );
    assert_eq!(
        install
            .ok(Method::GET, "/v1/flag-templates/radio", None)
            .await,
        changed
    );

    let (status, _) = install
        .send(Method::DELETE, "/v1/flag-templates/radio", None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        install.ok(Method::GET, "/v1/flag-templates", None).await,
        json!({"templates": [empty]})
    );

    // A name is unique in its project alone, and a template is seen only there.
    let (status, _) = install
        .call(
            &install.root,
            "lab",
            Method::POST,
            "/v1/flag-templates",
            Some(json!({"name": "bare"})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = install
        .call(
            &install.root,
            "lab",
            Method::GET,
            "/v1/flag-templates/radio",
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_template_that_names_what_is_not_there_or_does_not_fit_is_refused() {
    let install = Install::new().await;
    install.parts().await;
    install.template(json!({"name": "radio"})).await;

    let refused = [
        (json!({"name": "radio"}), StatusCode::CONFLICT),
        (json!({"name": " "}), StatusCode::BAD_REQUEST),
        (json!({}), StatusCode::BAD_REQUEST),
        (json!({"name": "a", "colour": 1}), StatusCode::BAD_REQUEST),
        (
            json!({"name": "a", "settings": {"devices": {"d1": "on"}}}),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"name": "a", "settings": {"all_devices": "unset"}}),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"name": "a", "settings": {"groups": {"beta": "101%"}}}),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"name": "a", "limits": {"firmware": [{"min": "two"}]}}),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"name": "a", "settings": {"groups": {"gamma": "on"}}}),
            StatusCode::NOT_FOUND,
        ),
        (
            json!({"name": "a", "fields": {"colour": "red"}}),
            StatusCode::NOT_FOUND,
        ),
        (
            json!({"name": "a", "owners": [{"kind": "team", "id": 99}]}),
            StatusCode::NOT_FOUND,
        ),
    ];
    for (template, expected) in refused {
        let (status, answer) = install
            .send(Method::POST, "/v1/flag-templates", Some(template.clone()))
            .await;
        assert_eq!(status, expected, "{template}: {answer}");
    }
    for method in [Method::PUT, Method::DELETE, Method::GET] {
        let body = (method == Method::PUT).then(|| json!({}));
        let (status, answer) = install
            .send(method.clone(), "/v1/flag-templates/gone", body)
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method}: {answer}");
        assert_eq!(answer["error"], "no flag template is named \"gone\"");
    }
    let listed = install.ok(Method::GET, "/v1/flag-templates", None).await;
    assert_eq!(listed["templates"].as_array().unwrap().len(), 1);
}

/// IOF-171, IOF-359.
#[tokio::test]
async fn managing_templates_needs_a_project_admin() {
    let install = Install::new().await;
    install.group("beta").await;
    install.group("gamma").await;
    install
        .template(json!({"name": "radio", "settings": {"groups": {"beta": "on", "gamma": "on"}}}))
        .await;
    let templater = install.key("t", json!({"level": "project_admin"})).await;
    let refused = [
        ("viewer", json!({"level": "viewer"})),
        ("member", json!({"level": "member"})),
    ];
    for (name, access) in refused {
        let token = install.key(name, access).await;
        let calls = [
            (
                Method::POST,
                "/v1/flag-templates",
                Some(json!({"name": "x"})),
            ),
            (Method::PUT, "/v1/flag-templates/radio", Some(json!({}))),
            (Method::DELETE, "/v1/flag-templates/radio", None),
        ];
        for (method, path, body) in calls {
            let (status, answer) = install
                .call(&token, "default", method.clone(), path, body)
                .await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{name} {method}: {answer}");
        }
        let (status, _) = install
            .call(&token, "default", Method::GET, "/v1/flag-templates", None)
            .await;
        assert_eq!(status, StatusCode::OK, "{name} reads");
    }
    let member = install.key("m2", json!({"level": "member"})).await;
    let (_, answer) = install
        .call(
            &member,
            "default",
            Method::DELETE,
            "/v1/flag-templates/radio",
            None,
        )
        .await;
    assert_eq!(
        answer["error"],
        "this needs the permission flag-templates.manage, and the key \"m2\" is a member"
    );

    // Every caller sees every group's settings.
    let viewer = install.key("lv", json!({"level": "viewer"})).await;
    for path in ["/v1/flag-templates/radio", "/v1/flag-templates"] {
        let (_, answer) = install
            .call(&viewer, "default", Method::GET, path, None)
            .await;
        let template = answer.get("templates").map_or(&answer, |all| &all[0]);
        assert_eq!(
            template["settings"]["groups"],
            json!({"beta": "on", "gamma": "on"})
        );
    }

    let (status, answer) = install
        .call(
            &templater,
            "default",
            Method::POST,
            "/v1/flag-templates",
            Some(json!({"name": "x"})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{answer}");
}

/// IOF-354.
#[tokio::test]
async fn a_flag_made_from_a_template_has_what_it_gives_from_the_start() {
    let install = Install::new().await;
    let team = install.parts().await;
    install.template(every_part("radio", team)).await;

    let (status, created) = install.create("new-radio", "radio").await;

    assert_eq!(status, StatusCode::CREATED, "{created}");
    let root = json!({"kind": "key", "id": 1, "name": "root"});
    let owners = json!([root, {"kind": "team", "id": team, "name": "radio"}]);
    assert_eq!(created["name"], "new-radio");
    assert_eq!(created["description"], "Behind a ticket");
    assert_eq!(created["template"], "radio");
    assert_eq!(
        created["limits"],
        json!({"firmware": [{"min": "2.0.0"}], "hardware": ["B"]})
    );
    assert_eq!(created["owners"], owners);
    assert_eq!(created["fields"], json!({"ticket": "UI-12"}));
    assert_eq!(
        created["settings"],
        json!({"all_devices": "25%", "groups": {"beta": "on"}, "devices": {}})
    );
    let listed = install.flags().await.remove(0);
    for part in [
        "description",
        "template",
        "limits",
        "owners",
        "fields",
        "settings",
    ] {
        assert_eq!(listed[part], created[part], "{part}");
    }
    let shown = install.ok(Method::GET, "/v1/flags/new-radio", None).await;
    assert_eq!(shown["template"], "radio");

    // A description of the request's own takes the template's place.
    let body = json!({"name": "other", "template": "radio", "description": "Mine"});
    let created = install.ok(Method::POST, "/v1/flags", Some(body)).await;
    assert_eq!(created["description"], "Mine");

    // A flag made with no template records none.
    install
        .ok(Method::POST, "/v1/flags", Some(json!({"name": "plain"})))
        .await;
    let plain = install.ok(Method::GET, "/v1/flags/plain", None).await;
    assert_eq!(plain.get("template"), None);
}

/// IOF-355, IOF-356.
#[tokio::test]
async fn changing_or_deleting_a_template_changes_no_flag_made_from_it() {
    let install = Install::new().await;
    let team = install.parts().await;
    install.template(every_part("radio", team)).await;
    install.create("new-radio", "radio").await;
    let before = install.flags().await;

    install
        .ok(
            Method::PUT,
            "/v1/flag-templates/radio",
            Some(json!({"settings": {"all_devices": "off"}})),
        )
        .await;
    assert_eq!(install.flags().await[0]["settings"], before[0]["settings"]);
    assert_eq!(install.flags().await[0]["limits"], before[0]["limits"]);
    install
        .ok(Method::DELETE, "/v1/flag-templates/radio", None)
        .await;
    let after = install.flags().await;
    assert_eq!(after[0]["template"], "radio");
    assert_eq!(after[0]["owners"], before[0]["owners"]);
    assert_eq!(after[0]["fields"], before[0]["fields"]);

    // The flag then changes as any other does.
    install
        .ok(Method::PUT, "/v1/flags/new-radio/limits", Some(json!({})))
        .await;
    install
        .ok(
            Method::PUT,
            "/v1/flags/new-radio/settings/all",
            Some(json!({"value": "off"})),
        )
        .await;
}

#[tokio::test]
async fn a_flag_is_not_made_from_a_template_that_can_not_give_all_it_says() {
    let install = Install::new().await;
    let team = install.parts().await;
    install.template(every_part("radio", team)).await;
    install
        .template(json!({"name": "field", "fields": {"ticket": "UI-1"}}))
        .await;

    let (status, answer) = install.create("a", "gone").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(answer["error"], "no flag template is named \"gone\"");

    install
        .ok(Method::DELETE, &format!("/v1/teams/{team}"), None)
        .await;
    let (status, answer) = install.create("a", "radio").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        answer["error"],
        format!("the flag template \"radio\" can't be used: no team has the ID {team}")
    );

    install
        .ok(Method::DELETE, "/v1/fields/flag/ticket", None)
        .await;
    let (status, answer) = install.create("a", "field").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        answer["error"],
        "the flag template \"field\" can't be used: no flag field is named \"ticket\""
    );
    assert!(install.flags().await.is_empty());

    install.template(json!({"name": "bare"})).await;
    assert_eq!(install.create("a", "bare").await.0, StatusCode::CREATED);
    let (status, answer) = install.create("a", "bare").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(answer["error"], "a flag named \"a\" already exists");
}

/// IOF-358.
#[tokio::test]
async fn using_a_template_needs_only_flags_create() {
    let install = Install::new().await;
    let team = install.parts().await;
    install.template(every_part("radio", team)).await;
    install
        .template(
            json!({"name": "mine", "settings": {"groups": {"beta": "on"}},
            "limits": {"hardware": ["B"]}}),
        )
        .await;
    install
        .template(json!({"name": "all", "settings": {"all_devices": "off"}}))
        .await;
    let creator = install.key("c", json!({"level": "member"})).await;
    let viewer = install.key("v", json!({"level": "viewer"})).await;
    let create = async |token: &str, flag: &str, template: &str| {
        let body = json!({"name": flag, "template": template});
        install
            .call(token, "default", Method::POST, "/v1/flags", Some(body))
            .await
    };

    for (flag, template) in [("a", "radio"), ("b", "mine"), ("c", "all")] {
        let (status, answer) = create(&creator, flag, template).await;
        assert_eq!(status, StatusCode::CREATED, "{template}: {answer}");
    }
    assert_eq!(create(&viewer, "c", "mine").await.0, StatusCode::FORBIDDEN);
    assert_eq!(install.flags().await.len(), 3);
}

/// IOF-359.
#[tokio::test]
async fn the_change_log_records_each_change_to_a_template_and_what_a_new_flag_got() {
    let install = Install::new().await;
    let team = install.parts().await;
    install.template(every_part("radio", team)).await;
    install.create("new-radio", "radio").await;
    install
        .ok(Method::PUT, "/v1/flag-templates/radio", Some(json!({})))
        .await;
    install
        .ok(Method::DELETE, "/v1/flag-templates/radio", None)
        .await;

    let log = install.log().await;
    let given = |mut detail: Value| {
        let whole = json!({
            "description": "Behind a ticket",
            "limits": {"firmware": [{"min": "2.0.0"}], "hardware": ["B"]},
            "owners": [{"kind": "team", "id": team}],
            "fields": {"ticket": "UI-12"},
            "settings": {"all_devices": "25%", "groups": {"beta": "on"}},
        });
        let detail = detail.as_object_mut().unwrap();
        detail.extend(whole.as_object().unwrap().clone());
        Value::Object(detail.clone())
    };
    let ends: Vec<_> = log[log.len() - 4..].to_vec();
    assert_eq!(
        ends,
        vec![
            (
                "create_flag_template".to_owned(),
                given(json!({"name": "radio"}))
            ),
            (
                "create_flag".to_owned(),
                given(json!({"name": "new-radio", "template": "radio", "created_at": NOW}))
            ),
            (
                "edit_flag_template".to_owned(),
                json!({"name": "radio", "description": "", "limits": {}, "owners": [],
                    "fields": {}, "settings": {"all_devices": null, "groups": {}}})
            ),
            ("delete_flag_template".to_owned(), json!({"name": "radio"})),
        ]
    );
    let history = install
        .ok(Method::GET, "/v1/change-log?flag=new-radio", None)
        .await;
    assert_eq!(history["entries"][0]["action"], "create_flag");
}

/// IOF-357, IOF-356.
#[tokio::test]
async fn a_template_that_turns_a_flag_on_is_put_to_the_hooks_before_the_flag_exists() {
    let install = Install::new().await;
    install.parts().await;
    install.group("gamma").await;
    install
        .template(json!({"name": "on", "settings":
            {"all_devices": "25%", "groups": {"beta": "on", "gamma": "off"}}}))
        .await;
    let server = denying().await;
    install.hook(&server.uri()).await;

    let (status, answer) = install.create("new-radio", "on").await;

    assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
    assert!(
        answer["error"]
            .as_str()
            .unwrap()
            .ends_with("denied the change: release freeze"),
        "{answer}"
    );
    assert!(install.flags().await.is_empty());
    let mut questions: Vec<Value> = asked(&server)
        .await
        .into_iter()
        .map(|question| {
            assert_eq!(question["type"], "flag.setting_set");
            question["data"].clone()
        })
        .collect();
    questions.sort_by_key(|data| data["scope"].as_str().unwrap().to_owned());
    // A setting that turns no device on is never asked about (IOF-224).
    assert_eq!(
        questions,
        vec![
            json!({"flag": "new-radio", "scope": "all", "value": "25%", "template": "on",
                "by": "root", "by_kind": "key"}),
            json!({"flag": "new-radio", "scope": "group", "group": "beta", "value": "on",
                "template": "on", "by": "root", "by_kind": "key"}),
        ]
    );
    let actions: Vec<String> = install.log().await.into_iter().map(|(a, _)| a).collect();
    assert!(actions.contains(&"deny_change".to_owned()));
    assert!(!actions.contains(&"create_flag".to_owned()));

    // A value that can't be set is refused before any hook is asked.
    let before = asked(&server).await.len();
    let body = json!({"name": "new-radio", "template": "on", "fields": {"nowhere": "x"}});
    let (status, answer) = install.send(Method::POST, "/v1/flags", Some(body)).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{answer}");
    assert_eq!(asked(&server).await.len(), before);
}

/// What the web UI shows before a flag is created from a template (IOF-357, IOF-362).
#[tokio::test]
async fn a_preview_counts_the_devices_a_new_flag_turns_on_and_asks_no_hook() {
    let install = Install::new().await;
    install.parts().await;
    install.device("d1").await;
    install.device("d2").await;
    install
        .ok(
            Method::PATCH,
            "/v1/groups/beta/devices",
            Some(json!({"add": ["d1"]})),
        )
        .await;
    install
        .template(json!({"name": "beta", "settings": {"groups": {"beta": "on"}}}))
        .await;
    install
        .template(json!({"name": "everyone", "settings": {"all_devices": "on"}}))
        .await;
    install.template(json!({"name": "bare"})).await;
    let server = denying().await;
    install.hook(&server.uri()).await;
    let turns_on = |answer: &Value| answer["effect"]["turns_on"].as_u64();

    let (status, beta) = install.preview("beta", "new-radio").await;
    assert_eq!(status, StatusCode::OK, "{beta}");
    assert_eq!(turns_on(&beta), Some(1));
    assert_eq!(
        turns_on(&install.preview("everyone", "new-radio").await.1),
        Some(2)
    );
    assert_eq!(
        turns_on(&install.preview("bare", "new-radio").await.1),
        Some(0)
    );
    assert!(asked(&server).await.is_empty());
    assert!(install.flags().await.is_empty());

    // Limits given with the template narrow it, as creating the flag does (IOF-369).
    let limited = async |limits: Value| {
        let body = json!({"flag": "new-radio", "limits": limits});
        let path = "/v1/flag-templates/everyone/preview";
        install.send(Method::POST, path, Some(body)).await
    };
    let (status, later) = limited(json!({"firmware": [{"min": "2.0.0"}]})).await;
    assert_eq!(status, StatusCode::OK, "{later}");
    assert_eq!(turns_on(&later), Some(0));
    assert_eq!(
        turns_on(&limited(json!({"hardware": ["B"]})).await.1),
        Some(2)
    );

    // It refuses what creating the flag would.
    install
        .ok(Method::POST, "/v1/flags", Some(json!({"name": "taken"})))
        .await;
    assert_eq!(
        install.preview("bare", "taken").await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        install.preview("gone", "new-radio").await.0,
        StatusCode::NOT_FOUND
    );
    install
        .template(json!({"name": "board-b", "limits": {"hardware": ["B"]}}))
        .await;
    let body = json!({"flag": "new-radio", "limits": {"hardware": ["C"]}});
    let path = "/v1/flag-templates/board-b/preview";
    assert_eq!(
        install.send(Method::POST, path, Some(body)).await.0,
        StatusCode::CONFLICT
    );
    let viewer = install.key("viewer", json!({"level": "viewer"})).await;
    let (status, _) = install
        .call(
            &viewer,
            "default",
            Method::POST,
            "/v1/flag-templates/bare/preview",
            Some(json!({"flag": "new-radio"})),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

/// A percentage picks devices by the new flag's name, as a setting of the flag would, and
/// not by the template's.
#[tokio::test]
async fn a_preview_of_a_percentage_picks_by_the_new_flag_s_name() {
    let install = Install::new().await;
    let devices: Vec<String> = (1..=16).map(|n| format!("d{n}")).collect();
    for device in &devices {
        install.device(device).await;
    }
    for name in ["half", "split"] {
        install
            .template(json!({"name": name, "settings": {"all_devices": "50%"}}))
            .await;
    }
    let picked = |flag: &str| {
        let taken = devices
            .iter()
            .filter(|device| resolve::takes_in(flag, device, 50));
        taken.count() as u64
    };
    let (new, other) = (picked("new-radio"), picked("other-radio"));
    assert_ne!(
        new, other,
        "the two names pick the same number of these devices"
    );

    for template in ["half", "split"] {
        for (flag, expected) in [("new-radio", new), ("other-radio", other)] {
            let (status, answer) = install.preview(template, flag).await;
            assert_eq!(status, StatusCode::OK, "{answer}");
            assert_eq!(answer["effect"]["turns_on"], expected, "{template} {flag}");
        }
    }
}

#[tokio::test]
async fn a_template_that_turns_no_device_on_is_not_put_to_the_hooks() {
    let install = Install::new().await;
    let team = install.parts().await;
    install
        .template(json!({"name": "off", "limits": {"hardware": ["B"]},
            "owners": [{"kind": "team", "id": team}],
            "settings": {"all_devices": "0%", "groups": {"beta": "off"}}}))
        .await;
    let server = denying().await;
    install.hook(&server.uri()).await;

    let (status, answer) = install.create("new-radio", "off").await;

    assert_eq!(status, StatusCode::CREATED, "{answer}");
    assert!(asked(&server).await.is_empty());
}

/// IOF-356.
#[tokio::test]
async fn every_later_question_about_a_flag_says_which_template_it_came_from() {
    let install = Install::new().await;
    install.parts().await;
    install
        .template(json!({"name": "on", "settings": {"groups": {"beta": "on"}}}))
        .await;
    let server = allowing().await;
    install.hook(&server.uri()).await;
    assert_eq!(
        install.create("new-radio", "on").await.0,
        StatusCode::CREATED
    );
    install
        .ok(Method::DELETE, "/v1/flag-templates/on", None)
        .await;
    install
        .ok(Method::POST, "/v1/flags", Some(json!({"name": "plain"})))
        .await;

    for flag in ["new-radio", "plain"] {
        install
            .ok(
                Method::PUT,
                &format!("/v1/flags/{flag}/settings/all"),
                Some(json!({"value": "on"})),
            )
            .await;
    }

    let templates: Vec<Value> = asked(&server)
        .await
        .iter()
        .map(|question| question["data"]["template"].clone())
        .collect();
    assert_eq!(templates, vec![json!("on"), json!("on"), Value::Null]);
}

#[tokio::test]
async fn a_template_changed_while_the_hooks_decide_makes_no_flag() {
    let install = Install::new().await;
    install.parts().await;
    install
        .template(json!({"name": "on", "settings": {"groups": {"beta": "on"}}}))
        .await;
    let server = MockServer::start().await;
    Mock::given(matchers::method("POST"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_secs(1))
                .set_body_json(json!({"allow": true})),
        )
        .mount(&server)
        .await;
    install.hook(&server.uri()).await;

    let creating = install.create("new-radio", "on");
    let changing = async {
        while asked(&server).await.is_empty() {
            tokio::task::yield_now().await;
        }
        install
            .ok(Method::PUT, "/v1/flag-templates/on", Some(json!({})))
            .await;
    };
    let ((status, answer), ()) = tokio::join!(creating, changing);

    assert_eq!(status, StatusCode::CONFLICT, "{answer}");
    assert_eq!(
        answer["error"],
        "the flag template \"on\" changed while the decision hooks were deciding; try again"
    );
    assert!(install.flags().await.is_empty());
}

/// IOF-188, IOF-253: "costarring" and "liquid" share their 32-bit identifier.
#[tokio::test]
async fn a_template_flag_with_a_used_identifier_is_refused_naming_both() {
    let install = Install::new().await;
    install.parts().await;
    install
        .template(json!({"name": "on", "settings": {"groups": {"beta": "on"}}}))
        .await;
    install
        .ok(
            Method::POST,
            "/v1/flags",
            Some(json!({"name": "costarring"})),
        )
        .await;

    let (status, answer) = install.create("liquid", "on").await;

    assert_eq!(status, StatusCode::CONFLICT, "{answer}");
    assert_eq!(
        answer["error"],
        "the flags \"costarring\" and \"liquid\" have one identifier: choose another name"
    );
    let names: Vec<String> = install
        .flags()
        .await
        .iter()
        .map(|flag| flag["name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(names, ["costarring"]);
}

/// A change to more flags than one query takes names of asks about each with its own template.
#[tokio::test]
async fn a_question_about_many_flags_says_each_one_s_template() {
    let install = Install::new().await;
    install.parts().await;
    install
        .template(json!({"name": "on", "settings": {"groups": {"beta": "on"}}}))
        .await;
    let flags: Vec<Value> = (0..600)
        .map(|number| json!({"name": format!("f{number:03}"), "settings": {"all_devices": "on"}}))
        .chain([json!({"name": "z-radio", "settings": {"all_devices": "on"}})])
        .collect();
    // "z-radio" sorts last, so it is named in the second chunk of 500.
    let server = allowing().await;
    install.hook(&server.uri()).await;
    assert_eq!(install.create("z-radio", "on").await.0, StatusCode::CREATED);
    let before = asked(&server).await.len();

    install
        .ok(
            Method::POST,
            "/v1/import",
            Some(json!({"version": 1, "flags": flags})),
        )
        .await;

    let questions = asked(&server).await;
    let questions = &questions[before..];
    assert_eq!(questions.len(), 601);
    let templated: Vec<&Value> = questions
        .iter()
        .filter(|question| !question["data"]["template"].is_null())
        .collect();
    assert_eq!(templated.len(), 1, "{templated:?}");
    assert_eq!(templated[0]["data"]["template"], "on");
}

const REQUIREMENT: &str = "/v1/flag-template-requirement";

/// IOF-360.
#[tokio::test]
async fn a_new_project_requires_no_template_and_the_requirement_needs_one_to_be_made_first() {
    let install = Install::new().await;
    assert_eq!(
        install.ok(Method::GET, REQUIREMENT, None).await,
        json!({"required": false})
    );
    let (status, _) = install
        .send(Method::POST, "/v1/flags", Some(json!({"name": "bare"})))
        .await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, answer) = install
        .send(Method::PUT, REQUIREMENT, Some(json!({"required": true})))
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{answer}");
    assert!(
        answer["error"]
            .as_str()
            .unwrap()
            .contains("no flag template")
    );
    assert_eq!(
        install.ok(Method::GET, REQUIREMENT, None).await,
        json!({"required": false})
    );

    install.template(json!({"name": "radio"})).await;
    let on = install
        .ok(Method::PUT, REQUIREMENT, Some(json!({"required": true})))
        .await;
    assert_eq!(on, json!({"required": true}));
    assert_eq!(
        install.ok(Method::GET, REQUIREMENT, None).await,
        json!({"required": true})
    );
    // Another project has its own.
    let (_, other) = install
        .call(&install.root, "lab", Method::GET, REQUIREMENT, None)
        .await;
    assert_eq!(other, json!({"required": false}));
    let (status, _) = install
        .send(Method::PUT, REQUIREMENT, Some(json!({"required": 1})))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

/// IOF-360.
#[tokio::test]
async fn with_the_requirement_on_a_flag_is_made_from_a_template_or_not_at_all() {
    let install = Install::new().await;
    install.template(json!({"name": "radio"})).await;
    install
        .ok(Method::PUT, REQUIREMENT, Some(json!({"required": true})))
        .await;

    for body in [
        json!({"name": "bare"}),
        json!({"name": "bare", "description": "x"}),
    ] {
        let (status, answer) = install.send(Method::POST, "/v1/flags", Some(body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
        assert_eq!(
            answer["error"],
            "the project requires every new flag to be created from a flag template: name one \
             as \"template\""
        );
    }
    assert_eq!(install.flags().await.len(), 0);
    let (status, _) = install.create("fine", "radio").await;
    assert_eq!(status, StatusCode::CREATED);

    // Another project is not held to it.
    let (status, _) = install
        .call(
            &install.root,
            "lab",
            Method::POST,
            "/v1/flags",
            Some(json!({"name": "bare"})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);

    install
        .ok(Method::PUT, REQUIREMENT, Some(json!({"required": false})))
        .await;
    let (status, _) = install
        .send(Method::POST, "/v1/flags", Some(json!({"name": "bare"})))
        .await;
    assert_eq!(status, StatusCode::CREATED);
}

/// IOF-360.
#[tokio::test]
async fn the_last_template_is_not_deleted_while_the_requirement_is_on() {
    let install = Install::new().await;
    install.template(json!({"name": "radio"})).await;
    install.template(json!({"name": "other"})).await;
    install
        .ok(Method::PUT, REQUIREMENT, Some(json!({"required": true})))
        .await;

    let (status, _) = install
        .send(Method::DELETE, "/v1/flag-templates/other", None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "one is left");
    let (status, answer) = install
        .send(Method::DELETE, "/v1/flag-templates/radio", None)
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{answer}");
    assert!(
        answer["error"]
            .as_str()
            .unwrap()
            .contains("last flag template")
    );
    let (status, _) = install
        .send(Method::GET, "/v1/flag-templates/radio", None)
        .await;
    assert_eq!(status, StatusCode::OK, "it is still there");
    // A missing one is a missing one.
    let (status, _) = install
        .send(Method::DELETE, "/v1/flag-templates/nope", None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Replacing it is not deleting it.
    install
        .ok(
            Method::PUT,
            "/v1/flag-templates/radio",
            Some(json!({"description": "x"})),
        )
        .await;
    install
        .ok(Method::PUT, REQUIREMENT, Some(json!({"required": false})))
        .await;
    let (status, _) = install
        .send(Method::DELETE, "/v1/flag-templates/radio", None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

/// IOF-359.
#[tokio::test]
async fn the_requirement_needs_the_permission_to_manage_templates_and_is_logged() {
    let install = Install::new().await;
    install.template(json!({"name": "radio"})).await;
    let refused = [
        ("viewer", json!({"level": "viewer"})),
        ("member", json!({"level": "member"})),
    ];
    for (name, access) in refused {
        let token = install.key(name, access).await;
        let (status, answer) = install
            .call(
                &token,
                "default",
                Method::PUT,
                REQUIREMENT,
                Some(json!({"required": true})),
            )
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{name}: {answer}");
        let (status, answer) = install
            .call(&token, "default", Method::GET, REQUIREMENT, None)
            .await;
        assert_eq!(status, StatusCode::OK, "{name} reads: {answer}");
    }

    install
        .ok(Method::PUT, REQUIREMENT, Some(json!({"required": true})))
        .await;
    // Saying it again changes nothing, and logs nothing.
    install
        .ok(Method::PUT, REQUIREMENT, Some(json!({"required": true})))
        .await;
    install
        .ok(Method::PUT, REQUIREMENT, Some(json!({"required": false})))
        .await;
    let log = install.log().await;
    let entries: Vec<&Value> = log
        .iter()
        .filter(|(action, _)| action == "set_flag_template_requirement")
        .map(|(_, detail)| detail)
        .collect();
    assert_eq!(
        entries,
        [&json!({"required": true}), &json!({"required": false})]
    );
}

/// IOF-368.
#[tokio::test]
async fn a_flag_is_given_its_limits_when_created_with_only_the_permission_to_create() {
    let install = Install::new().await;
    let creator = install.key("ci", json!({"level": "member"})).await;
    let limits = json!({
        "firmware": [{"exact": "1.4.2"}, {"min": "2.0.0", "max": "2.9.0"}, {"exact": "nightly-7"}],
        "hardware": ["B", "C"],
    });
    let body = json!({"name": "new-radio", "limits": limits});

    let (status, created) = install
        .call(&creator, "default", Method::POST, "/v1/flags", Some(body))
        .await;

    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["name"], "new-radio");
    assert_eq!(created["limits"], limits);
    let shown = install.ok(Method::GET, "/v1/flags/new-radio", None).await;
    assert_eq!(shown["limits"], limits);
    let (action, detail) = install.log().await.pop().unwrap();
    assert_eq!(action, "create_flag");
    assert_eq!(detail["limits"], limits);

    // Limits that could not be set are refused, and no flag is made.
    let backwards =
        json!({"name": "other", "limits": {"firmware": [{"min": "3.0.0", "max": "2.0.0"}]}});
    let (status, answer) = install
        .call(
            &creator,
            "default",
            Method::POST,
            "/v1/flags",
            Some(backwards),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
    assert_eq!(install.flags().await.len(), 1);
}

/// IOF-225, IOF-401.
#[tokio::test]
async fn a_flag_is_given_its_field_values_when_created_over_those_of_its_template() {
    let install = Install::new().await;
    for field in [
        json!({"on": "flag", "name": "ticket"}),
        json!({"on": "flag", "name": "note"}),
        json!({"on": "flag", "name": "team", "choices": ["radio", "power"]}),
    ] {
        install.ok(Method::POST, "/v1/fields", Some(field)).await;
    }
    let template =
        json!({"name": "radio", "fields": {"team": "radio", "ticket": "FW-1", "note": "x"}});
    install
        .ok(Method::POST, "/v1/flag-templates", Some(template))
        .await;

    let alone = json!({"name": "alone", "fields": {"team": "power"}});
    let created = install.ok(Method::POST, "/v1/flags", Some(alone)).await;
    assert_eq!(created["fields"], json!({"team": "power"}));

    let over =
        json!({"name": "over", "template": "radio", "fields": {"ticket": "FW-2", "note": null}});
    let created = install.ok(Method::POST, "/v1/flags", Some(over)).await;
    let expected = json!({"team": "radio", "ticket": "FW-2"});
    assert_eq!(created["fields"], expected);
    let shown = install.ok(Method::GET, "/v1/flags/over", None).await;
    assert_eq!(shown["fields"], expected);
    let (action, detail) = install.log().await.pop().unwrap();
    assert_eq!(action, "create_flag");
    assert_eq!(detail["fields"], expected);

    // A value outside the choices, and a field nobody defined, make no flag.
    for (fields, refused) in [
        (json!({"team": "sound"}), StatusCode::BAD_REQUEST),
        (json!({"tier": "one"}), StatusCode::NOT_FOUND),
        (json!({"tier": null}), StatusCode::NOT_FOUND),
    ] {
        let body = json!({"name": "other", "fields": fields});
        let (status, answer) = install.send(Method::POST, "/v1/flags", Some(body)).await;
        assert_eq!(status, refused, "{answer}");
    }
    assert_eq!(install.flags().await.len(), 2);
}

/// IOF-369, IOF-370.
#[tokio::test]
async fn limits_given_with_a_template_narrow_its_limits_and_never_leave_nothing() {
    let install = Install::new().await;
    install
        .template(json!({"name": "radio",
            "limits": {"firmware": [{"min": "2.0.0"}], "hardware": ["B"]}}))
        .await;
    let create = async |flag: &str, limits: Value| {
        let body = json!({"name": flag, "template": "radio", "limits": limits});
        install.send(Method::POST, "/v1/flags", Some(body)).await
    };

    let (status, overlapping) = create(
        "overlapping",
        json!({"firmware": [{"min": "1.0.0", "max": "3.0.0"}], "hardware": ["A", "B"]}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{overlapping}");
    assert_eq!(
        overlapping["limits"],
        json!({"firmware": [{"min": "2.0.0", "max": "3.0.0"}], "hardware": ["B"]})
    );
    let inside = json!({"firmware": [{"min": "2.1.0", "max": "2.2.0"}], "hardware": ["B"]});
    let (status, answer) = create("inside", inside.clone()).await;
    assert_eq!(status, StatusCode::CREATED, "{answer}");
    let shown = install.ok(Method::GET, "/v1/flags/inside", None).await;
    assert_eq!(shown["limits"], inside);
    let (action, detail) = install.log().await.pop().unwrap();
    assert_eq!(action, "create_flag");
    assert_eq!(detail["limits"], inside);

    let (status, answer) = create("older", json!({"firmware": [{"max": "1.5.0"}]})).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        answer["error"],
        "narrowing the limits of the flag \"older\" would leave it no firmware version to run on"
    );
    let (status, answer) = create("other-board", json!({"hardware": ["C"]})).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(
        answer["error"]
            .as_str()
            .unwrap()
            .contains("\"other-board\" would leave it no hardware revision"),
        "{answer}"
    );
    let names: Vec<Value> = install
        .flags()
        .await
        .iter()
        .map(|flag| flag["name"].clone())
        .collect();
    assert_eq!(names, [json!("inside"), json!("overlapping")]);
}

/// IOF-98, IOF-369: a template whose limits agents before [2, 1] can't be sent narrows to
/// limits they can be sent, as a new flag turns nothing on, whatever its limits.
#[tokio::test]
async fn a_template_with_a_long_end_narrows_to_one_older_agents_can_be_sent() {
    let install = Install::new().await;
    install
        .template(json!({"name": "radio", "limits": {"firmware": [{"min": "1.2.3.4"}]}}))
        .await;
    let limits = json!({"firmware": [{"min": "2.0.0"}]});

    let body = json!({"name": "radio-v2", "template": "radio", "limits": limits});
    let (status, created) = install.send(Method::POST, "/v1/flags", Some(body)).await;

    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["limits"]["firmware"], json!([{"min": "2.0.0"}]));
}

/// IOF-370.
#[tokio::test]
async fn a_free_form_version_survives_narrowing_only_where_both_name_it() {
    let install = Install::new().await;
    install
        .template(json!({"name": "nightly", "limits": {"firmware": [{"exact": "nightly-7"}]}}))
        .await;
    let create = async |flag: &str, firmware: Value| {
        let body = json!({"name": flag, "template": "nightly", "limits": {"firmware": firmware}});
        install.send(Method::POST, "/v1/flags", Some(body)).await
    };

    let (status, answer) = create("by-range", json!([{"min": "1.0.0"}])).await;
    assert_eq!(status, StatusCode::CONFLICT, "{answer}");
    let (status, answer) = create("by-name", json!([{"exact": "nightly-7"}])).await;
    assert_eq!(status, StatusCode::CREATED, "{answer}");
    assert_eq!(
        answer["limits"],
        json!({"firmware": [{"exact": "nightly-7"}], "hardware": []})
    );
}

/// Creating many flags in one change, as `iof flag sync` does (IOF-374, IOF-375).
async fn batch(install: &Install, token: &str, body: Value) -> (StatusCode, Value) {
    install
        .call(
            token,
            "default",
            Method::POST,
            "/v1/flag-batches",
            Some(body),
        )
        .await
}

/// IOF-374, IOF-375.
#[tokio::test]
async fn a_batch_creates_every_flag_off_with_only_the_permission_to_create() {
    let install = Install::new().await;
    let creator = install.key("ci", json!({"level": "member"})).await;
    let limits = json!({"firmware": [{"min": "2.1.0"}], "hardware": []});
    let body = json!({
        "flags": [
            {"name": "new-radio", "description": "Uses the new radio profile"},
            {"name": "new-led"},
        ],
        "limits": limits,
    });

    let (status, created) = batch(&install, &creator, body).await;

    assert_eq!(status, StatusCode::CREATED, "{created}");
    let names: Vec<&Value> = created["flags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|flag| &flag["name"])
        .collect();
    assert_eq!(names, [&json!("new-radio"), &json!("new-led")]);
    for flag in install.flags().await {
        assert_eq!(flag["limits"], limits, "{flag}");
        assert_eq!(flag["settings"]["all_devices"], Value::Null, "{flag}");
        assert_eq!(flag["settings"]["groups"], json!({}), "{flag}");
    }
    let shown = install.ok(Method::GET, "/v1/flags/new-radio", None).await;
    assert_eq!(shown["description"], "Uses the new radio profile");
    let shown = install.ok(Method::GET, "/v1/flags/new-led", None).await;
    assert_eq!(shown["description"], "");
    let logged: Vec<(String, Value)> = install
        .log()
        .await
        .into_iter()
        .filter(|(action, _)| action == "create_flag")
        .map(|(action, detail)| (action, detail["name"].clone()))
        .collect();
    assert_eq!(
        logged,
        [
            ("create_flag".to_owned(), json!("new-radio")),
            ("create_flag".to_owned(), json!("new-led")),
        ]
    );
}

/// IOF-374.
#[tokio::test]
async fn a_batch_with_any_error_creates_nothing() {
    let install = Install::new().await;
    install
        .ok(
            Method::POST,
            "/v1/flags",
            Some(json!({"name": "old-radio"})),
        )
        .await;

    let body = json!({"flags": [{"name": "new-radio"}, {"name": "old-radio"}]});
    let (status, answer) = batch(&install, &install.root, body).await;
    assert_eq!(status, StatusCode::CONFLICT, "{answer}");
    assert_eq!(answer["error"], "a flag named \"old-radio\" already exists");

    let body = json!({"flags": [{"name": "new-radio"}, {"name": "new-radio"}]});
    let (status, answer) = batch(&install, &install.root, body).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
    assert_eq!(answer["error"], "the flag \"new-radio\" is named twice");

    let body = json!({"flags": [{"name": "new-radio"}, {"name": " "}]});
    let (status, answer) = batch(&install, &install.root, body).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");

    let body = json!({"flags": []});
    let (status, answer) = batch(&install, &install.root, body).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");

    let names: Vec<Value> = install
        .flags()
        .await
        .iter()
        .map(|flag| flag["name"].clone())
        .collect();
    assert_eq!(names, [json!("old-radio")]);
}

/// IOF-375.
#[tokio::test]
async fn a_batch_starts_from_a_template_narrowing_its_limits_and_one_is_required_if_the_project_says()
 {
    let install = Install::new().await;
    install
        .template(
            json!({"name": "radio", "description": "From the radio team",
            "limits": {"firmware": [{"min": "2.0.0"}], "hardware": ["B"]}}),
        )
        .await;
    install
        .ok(
            Method::PUT,
            "/v1/flag-template-requirement",
            Some(json!({"required": true})),
        )
        .await;

    let body = json!({"flags": [{"name": "new-radio"}]});
    let (status, answer) = batch(&install, &install.root, body).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
    assert!(install.flags().await.is_empty());

    let body = json!({
        "flags": [{"name": "new-radio", "description": "A new radio"}, {"name": "new-led"}],
        "template": "radio",
        "limits": {"firmware": [{"min": "2.4.0"}]},
    });
    let (status, answer) = batch(&install, &install.root, body).await;
    assert_eq!(status, StatusCode::CREATED, "{answer}");
    for (flag, description) in [
        ("new-radio", "A new radio"),
        ("new-led", "From the radio team"),
    ] {
        let shown = install
            .ok(Method::GET, &format!("/v1/flags/{flag}"), None)
            .await;
        assert_eq!(shown["template"], "radio", "{shown}");
        assert_eq!(shown["description"], description, "{shown}");
        assert_eq!(
            shown["limits"],
            json!({"firmware": [{"min": "2.4.0"}], "hardware": ["B"]})
        );
    }

    let body = json!({"flags": [{"name": "older"}], "template": "radio",
        "limits": {"firmware": [{"max": "1.0.0"}]}});
    let (status, answer) = batch(&install, &install.root, body).await;
    assert_eq!(status, StatusCode::CONFLICT, "{answer}");
}

/// A template that turns flags on is put to the hooks once for the whole batch, and a
/// denial creates none (IOF-374).
#[tokio::test]
async fn a_batch_from_a_template_that_turns_flags_on_is_put_to_the_hooks() {
    let install = Install::new().await;
    install
        .template(json!({"name": "on", "settings": {"all_devices": "25%"}}))
        .await;
    let server = denying().await;
    install.hook(&server.uri()).await;

    let body = json!({"flags": [{"name": "new-radio"}, {"name": "new-led"}], "template": "on"});
    let (status, answer) = batch(&install, &install.root, body).await;

    assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
    assert!(install.flags().await.is_empty());
    let mut flags: Vec<Value> = asked(&server)
        .await
        .into_iter()
        .map(|question| question["data"]["flag"].clone())
        .collect();
    flags.sort_by_key(ToString::to_string);
    assert_eq!(flags, [json!("new-led"), json!("new-radio")]);
}

/// IOF-401: a template's value of a flag field with choices is one of them, and a list that
/// leaves out a template's value is refused, naming it.
#[tokio::test]
async fn a_template_value_outside_its_fields_choices_is_refused_and_a_list_over_one_names_it() {
    let install = Install::new().await;
    install.parts().await;
    install
        .template(json!({"name": "radio", "fields": {"ticket": "UI-12"}}))
        .await;

    let body = json!({"choices": ["UI-1", "UI-2"]});
    let got = install
        .send(Method::PUT, "/v1/fields/flag/ticket/choices", Some(body))
        .await;
    assert_eq!(
        got,
        (
            StatusCode::CONFLICT,
            json!({"error": "the flag field \"ticket\" has values outside these choices: \
                             \"UI-12\"; change them first"})
        )
    );

    let body = json!({"choices": ["UI-1", "UI-12"]});
    install
        .ok(Method::PUT, "/v1/fields/flag/ticket/choices", Some(body))
        .await;
    let sentence =
        "\"UI-3\" is not one of the choices of the field \"ticket\": \"UI-1\", \"UI-12\"";
    let got = install
        .send(
            Method::POST,
            "/v1/flag-templates",
            Some(json!({"name": "other", "fields": {"ticket": "UI-3"}})),
        )
        .await;
    assert_eq!(got, (StatusCode::BAD_REQUEST, json!({"error": sentence})));
    let got = install
        .send(
            Method::PUT,
            "/v1/flag-templates/radio",
            Some(json!({"fields": {"ticket": "UI-3"}})),
        )
        .await;
    assert_eq!(got, (StatusCode::BAD_REQUEST, json!({"error": sentence})));
    install
        .ok(
            Method::PUT,
            "/v1/flag-templates/radio",
            Some(json!({"fields": {"ticket": "UI-1"}})),
        )
        .await;
}
