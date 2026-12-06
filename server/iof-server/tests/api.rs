//! The operator API, called the way an operator's script calls it: JSON over HTTP with a
//! bearer key. Each test builds its own database and clock.

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tower::ServiceExt;

use iof_protocol::report::{Declared, FlagState, Full, Report, RevertReason, State};
use iof_server::config::Mapping;
use iof_server::keys::Caller;
use iof_server::oidc::Identity;
use iof_server::roles::{Access, Role};
use iof_server::{api, database, keys, people, reports};

/// An admin for every device.
const ADMIN: Access = Access {
    role: Role::Admin,
    groups: None,
};

/// The clock's reading when a test starts, in Unix milliseconds.
const START: i64 = 1_764_633_600_000;

struct Api {
    _dir: tempfile::TempDir,
    pool: SqlitePool,
    clock: Arc<AtomicI64>,
    restore_on_lift: bool,
    /// The key of the operator "alice".
    alice: String,
}

impl Api {
    async fn new() -> Self {
        Self::with_restore_on_lift(false).await
    }

    async fn with_restore_on_lift(restore_on_lift: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("iof.db");
        database::migrate(&path).await.unwrap();
        let pool = database::pool(&path).await.unwrap();
        let mut connection = pool.acquire().await.unwrap();
        let (_, alice) = keys::create(
            &mut connection,
            "alice",
            keys::Kind::Operator,
            Some(&ADMIN),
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
            restore_on_lift,
            alice,
        }
    }

    /// A copy of this API's data, with its own database, clock and alice. No request is
    /// running, so the database file is whole and a plain copy of it is a copy of the data.
    async fn copy(&self) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("iof.db");
        std::fs::copy(self._dir.path().join("iof.db"), &path).unwrap();
        Self {
            pool: database::pool(&path).await.unwrap(),
            _dir: dir,
            clock: Arc::new(AtomicI64::new(self.clock.load(Ordering::SeqCst))),
            restore_on_lift: self.restore_on_lift,
            alice: self.alice.clone(),
        }
    }

    /// Calls the API with `token` and returns the status and the JSON body, or `Null`
    /// when there is none.
    async fn call_as(
        &self,
        token: Option<&str>,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let clock = self.clock.clone();
        let router = api::router(
            self.pool.clone(),
            self.restore_on_lift,
            Arc::new(move || clock.load(Ordering::SeqCst)),
        );
        let mut request = Request::builder().method(method).uri(path);
        if let Some(token) = token {
            request = request.header("authorization", format!("Bearer {token}"));
        }
        let request = match body {
            Some(body) => request
                .header("content-type", "application/json")
                .body(Body::from(body.to_string())),
            None => request.body(Body::empty()),
        }
        .unwrap();
        let response = router.oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let value = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| panic!("not JSON: {}", String::from_utf8_lossy(&bytes)))
        };
        (status, value)
    }

    /// Calls the API as alice.
    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let alice = self.alice.clone();
        self.call_as(Some(&alice), method, path, body).await
    }

    /// Calls the API as alice and expects `status`.
    async fn expect(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        status: StatusCode,
    ) -> Value {
        let (got, value) = self.call(method.clone(), path, body).await;
        assert_eq!(got, status, "{method} {path}: {value}");
        value
    }

    async fn create_flag(&self, name: &str) {
        self.expect(
            Method::POST,
            "/v1/flags",
            Some(json!({"name": name})),
            StatusCode::CREATED,
        )
        .await;
    }

    async fn set(&self, path: &str, value: &str) {
        self.expect(
            Method::PUT,
            path,
            Some(json!({"value": value})),
            StatusCode::NO_CONTENT,
        )
        .await;
    }

    async fn create_key(&self, name: &str, kind: &str) -> String {
        let created = self
            .expect(
                Method::POST,
                "/v1/keys",
                Some(json!({"name": name, "kind": kind})),
                StatusCode::CREATED,
            )
            .await;
        created["key"].as_str().unwrap().to_owned()
    }

    /// A device that checked in with a full report declaring `declared`, on firmware
    /// `firmware` and hardware `hardware`, and reporting `states`.
    async fn device(
        &self,
        id: &str,
        firmware: &str,
        hardware: &str,
        declared: &[&str],
        states: Vec<State>,
    ) {
        let report = Report {
            version: (1, 0),
            device_id: id.to_owned(),
            sequence: 1,
            held_set: None,
            full: Some(Full {
                firmware_version: firmware.to_owned(),
                hardware_revision: hardware.to_owned(),
                declared: declared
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

    /// The device's view of `flag`, from `GET /v1/devices/{id}`.
    async fn flag_on_device(&self, device: &str, flag: &str) -> Value {
        let shown = self
            .expect(
                Method::GET,
                &format!("/v1/devices/{device}"),
                None,
                StatusCode::OK,
            )
            .await;
        shown["flags"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["name"] == flag)
            .unwrap_or_else(|| panic!("{flag} is not on {device}: {shown}"))
            .clone()
    }

    /// Signs in a person named `name` from the test issuer, in the provider group
    /// `provider_group`: "lab-team" maps to a viewer limited to "lab", "iof-admins" to an
    /// admin for every device. Returns the person's ID.
    async fn person(&self, name: &str, provider_group: &str) -> i64 {
        let map = [
            Mapping {
                provider_group: "lab-team".to_owned(),
                role: Role::Viewer,
                groups: Some(vec!["lab".to_owned()]),
            },
            Mapping {
                provider_group: "iof-admins".to_owned(),
                role: Role::Admin,
                groups: None,
            },
        ];
        let identity = Identity {
            subject: format!("sub-{name}"),
            name: name.to_owned(),
            groups: vec![provider_group.to_owned()],
        };
        let mut connection = self.pool.acquire().await.unwrap();
        people::sign_in(
            &mut connection,
            "https://id.example",
            &identity,
            &map,
            START,
        )
        .await
        .unwrap()
    }

    /// Calls the API as `caller`, the way the web UI calls it for a signed-in person.
    async fn call_for(
        &self,
        caller: &Caller,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let clock = self.clock.clone();
        let router = api::router_as(
            self.pool.clone(),
            self.restore_on_lift,
            Arc::new(move || clock.load(Ordering::SeqCst)),
            caller.clone(),
        );
        let request = Request::builder().method(method).uri(path);
        let request = match body {
            Some(body) => request
                .header("content-type", "application/json")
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
        (status, value)
    }

    /// The session caller of the person with this ID.
    async fn session_of(&self, person: i64) -> Caller {
        let mut connection = self.pool.acquire().await.unwrap();
        let token = people::open_session(&mut connection, person, START + 1000)
            .await
            .unwrap();
        people::session(&mut connection, &token, START)
            .await
            .unwrap()
            .unwrap()
    }

    /// The last entry in the change log.
    async fn last_logged(&self) -> Value {
        let log = self
            .expect(Method::GET, "/v1/change-log", None, StatusCode::OK)
            .await;
        log["entries"].as_array().unwrap().last().unwrap().clone()
    }
}

fn state(name: &str, state: FlagState) -> State {
    State {
        name: name.to_owned(),
        state,
        waiting_for_restart: false,
        revert_reason: None,
        revert_number: None,
    }
}

fn reverted(name: &str, number: u64) -> State {
    State {
        name: name.to_owned(),
        state: FlagState::Reverted,
        waiting_for_restart: false,
        revert_reason: Some(RevertReason::Failure),
        revert_number: Some(number),
    }
}

// Flags: IOF-1, IOF-94, IOF-119.

#[tokio::test]
async fn an_operator_creates_a_flag() {
    let api = Api::new().await;

    let created = api
        .expect(
            Method::POST,
            "/v1/flags",
            Some(json!({"name": "new-radio", "description": "The new radio stack"})),
            StatusCode::CREATED,
        )
        .await;

    assert_eq!(
        created,
        json!({"name": "new-radio", "description": "The new radio stack", "created_at": START})
    );
}

#[tokio::test]
async fn a_flag_with_a_used_name_is_refused() {
    let api = Api::new().await;
    api.create_flag("new-radio").await;

    let (status, body) = api
        .call(
            Method::POST,
            "/v1/flags",
            Some(json!({"name": "new-radio"})),
        )
        .await;

    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        body,
        json!({"error": "a flag named \"new-radio\" already exists"})
    );
}

#[tokio::test]
async fn a_flag_with_an_empty_name_or_a_value_is_refused() {
    let api = Api::new().await;

    let (empty, _) = api
        .call(Method::POST, "/v1/flags", Some(json!({"name": " "})))
        .await;
    let (value, _) = api
        .call(
            Method::POST,
            "/v1/flags",
            Some(json!({"name": "level", "value": 3})),
        )
        .await;

    assert_eq!(empty, StatusCode::BAD_REQUEST);
    assert_eq!(value, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_body_that_is_not_json_is_refused_with_a_json_error() {
    let api = Api::new().await;
    let request = Request::post("/v1/flags")
        .header("authorization", format!("Bearer {}", api.alice))
        .header("content-type", "application/json")
        .body(Body::from("{name"))
        .unwrap();
    let router = api::router(api.pool.clone(), false, Arc::new(|| START));

    let response = router.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(body["error"].is_string(), "{body}");
}

#[tokio::test]
async fn deleting_a_flag_removes_it_and_its_settings() {
    let api = Api::new().await;
    api.create_flag("new-radio").await;
    api.set("/v1/flags/new-radio/settings/all", "on").await;

    api.expect(
        Method::DELETE,
        "/v1/flags/new-radio",
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    api.create_flag("new-radio").await;
    api.device("d1", "1.0.0", "A", &["new-radio"], vec![]).await;

    assert_eq!(
        api.flag_on_device("d1", "new-radio").await["resolution"],
        "off"
    );
    let (again, _) = api.call(Method::DELETE, "/v1/flags/gone", None).await;
    assert_eq!(again, StatusCode::NOT_FOUND);
}

// Keys: IOF-40, IOF-120.

#[tokio::test]
async fn a_request_without_a_live_operator_key_is_refused() {
    let api = Api::new().await;
    let connector = api.create_key("gateway", "connector").await;

    let (none, _) = api
        .call_as(None, Method::POST, "/v1/flags", Some(json!({"name": "a"})))
        .await;
    let (unknown, _) = api
        .call_as(
            Some("iof_operator_00"),
            Method::POST,
            "/v1/flags",
            Some(json!({"name": "a"})),
        )
        .await;
    let (wrong_kind, body) = api
        .call_as(
            Some(&connector),
            Method::POST,
            "/v1/flags",
            Some(json!({"name": "a"})),
        )
        .await;

    assert_eq!(none, StatusCode::UNAUTHORIZED);
    assert_eq!(unknown, StatusCode::UNAUTHORIZED);
    assert_eq!(wrong_kind, StatusCode::FORBIDDEN);
    assert_eq!(
        body,
        json!({"error": "a connector key reaches only the check-in call"})
    );
}

// Settings and groups: IOF-5, IOF-6, IOF-7, IOF-8.

#[tokio::test]
async fn settings_at_each_level_reach_the_device_in_order_of_precedence() {
    let api = Api::new().await;
    api.create_flag("new-radio").await;
    api.device("d1", "1.0.0", "A", &["new-radio"], vec![]).await;

    api.set("/v1/flags/new-radio/settings/all", "on").await;
    let all = api.flag_on_device("d1", "new-radio").await;
    api.expect(
        Method::POST,
        "/v1/groups",
        Some(json!({"name": "lab"})),
        StatusCode::CREATED,
    )
    .await;
    api.expect(
        Method::PUT,
        "/v1/groups/lab/devices",
        Some(json!({"devices": ["d1", "d2"]})),
        StatusCode::NO_CONTENT,
    )
    .await;
    api.set("/v1/flags/new-radio/settings/groups/lab", "off")
        .await;
    let group = api.flag_on_device("d1", "new-radio").await;
    api.set("/v1/flags/new-radio/settings/devices/d1", "on")
        .await;
    let device = api.flag_on_device("d1", "new-radio").await;
    api.set("/v1/flags/new-radio/settings/devices/d1", "unset")
        .await;
    let unset = api.flag_on_device("d1", "new-radio").await;

    assert_eq!(
        (&all["resolution"], &all["level"]),
        (&json!("on"), &json!("all_devices"))
    );
    assert_eq!(
        (&group["resolution"], &group["level"]),
        (&json!("off"), &json!("group"))
    );
    assert_eq!(
        (&device["resolution"], &device["level"]),
        (&json!("on"), &json!("device"))
    );
    assert_eq!(
        (&unset["resolution"], &unset["level"]),
        (&json!("off"), &json!("group"))
    );
}

#[tokio::test]
async fn a_setting_other_than_on_off_or_unset_is_refused() {
    let api = Api::new().await;
    api.create_flag("new-radio").await;

    let (status, _) = api
        .call(
            Method::PUT,
            "/v1/flags/new-radio/settings/all",
            Some(json!({"value": "50%"})),
        )
        .await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_setting_for_a_missing_flag_or_group_is_refused() {
    let api = Api::new().await;
    api.create_flag("new-radio").await;
    let on = || Some(json!({"value": "on"}));

    let (flag, _) = api
        .call(Method::PUT, "/v1/flags/gone/settings/all", on())
        .await;
    let (group, body) = api
        .call(
            Method::PUT,
            "/v1/flags/new-radio/settings/groups/nobody",
            on(),
        )
        .await;
    let (members, _) = api
        .call(
            Method::PUT,
            "/v1/groups/nobody/devices",
            Some(json!({"devices": []})),
        )
        .await;

    assert_eq!(flag, StatusCode::NOT_FOUND);
    assert_eq!(group, StatusCode::NOT_FOUND);
    assert_eq!(body, json!({"error": "no group is named \"nobody\""}));
    assert_eq!(members, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_group_with_a_used_name_is_refused() {
    let api = Api::new().await;
    api.expect(
        Method::POST,
        "/v1/groups",
        Some(json!({"name": "lab"})),
        StatusCode::CREATED,
    )
    .await;

    let (status, _) = api
        .call(Method::POST, "/v1/groups", Some(json!({"name": "lab"})))
        .await;

    assert_eq!(status, StatusCode::CONFLICT);
}

// Limits: IOF-76, IOF-77, IOF-81.

#[tokio::test]
async fn limits_keep_a_flag_off_outside_its_versions_and_revisions() {
    let api = Api::new().await;
    api.create_flag("new-radio").await;
    api.set("/v1/flags/new-radio/settings/all", "on").await;
    api.device("old", "0.9.0", "A", &["new-radio"], vec![])
        .await;
    api.device("ranged", "1.2.0", "A", &["new-radio"], vec![])
        .await;
    api.device("exact", "build-7", "A", &["new-radio"], vec![])
        .await;
    api.device("rev-b", "1.2.0", "B", &["new-radio"], vec![])
        .await;

    api.expect(
        Method::PUT,
        "/v1/flags/new-radio/limits",
        Some(json!({
            "firmware": [{"min": "1.0.0", "max": "1.9.9"}, {"exact": "build-7"}],
            "hardware": ["A"]
        })),
        StatusCode::NO_CONTENT,
    )
    .await;

    let mut shown = Vec::new();
    for device in ["old", "ranged", "exact", "rev-b"] {
        shown.push(api.flag_on_device(device, "new-radio").await["resolution"].clone());
    }
    assert_eq!(
        shown,
        [
            json!("outside_firmware_limits"),
            json!("on"),
            json!("on"),
            json!("outside_hardware_limits")
        ]
    );
}

#[tokio::test]
async fn empty_limits_remove_them() {
    let api = Api::new().await;
    api.create_flag("new-radio").await;
    api.set("/v1/flags/new-radio/settings/all", "on").await;
    api.device("d1", "0.9.0", "B", &["new-radio"], vec![]).await;
    let limits = json!({"firmware": [{"min": "1.0.0"}], "hardware": ["A"]});
    api.expect(
        Method::PUT,
        "/v1/flags/new-radio/limits",
        Some(limits),
        StatusCode::NO_CONTENT,
    )
    .await;

    api.expect(
        Method::PUT,
        "/v1/flags/new-radio/limits",
        Some(json!({})),
        StatusCode::NO_CONTENT,
    )
    .await;

    assert_eq!(
        api.flag_on_device("d1", "new-radio").await["resolution"],
        "on"
    );
}

#[tokio::test]
async fn a_malformed_limit_is_refused() {
    let api = Api::new().await;
    api.create_flag("new-radio").await;
    let malformed = [
        json!({"firmware": [{"min": "1.0"}]}),
        json!({"firmware": [{"min": "2.0.0", "max": "1.0.0"}]}),
        json!({"firmware": [{}]}),
        json!({"firmware": [{"exact": "build-7", "min": "1.0.0"}]}),
        json!({"hardware": [""]}),
    ];

    let mut statuses = Vec::new();
    for body in malformed {
        statuses.push(
            api.call(Method::PUT, "/v1/flags/new-radio/limits", Some(body))
                .await
                .0,
        );
    }

    assert_eq!(statuses, [StatusCode::BAD_REQUEST; 5]);
}

// Kill and lift: IOF-34, IOF-70, IOF-71, IOF-72.

/// A flag set on at every level on d1, through the group "lab", then killed.
async fn killed_everywhere(api: &Api) {
    api.create_flag("new-radio").await;
    api.device(
        "d1",
        "1.0.0",
        "A",
        &["new-radio"],
        vec![state("new-radio", FlagState::Confirmed)],
    )
    .await;
    api.expect(
        Method::POST,
        "/v1/groups",
        Some(json!({"name": "lab"})),
        StatusCode::CREATED,
    )
    .await;
    api.expect(
        Method::PUT,
        "/v1/groups/lab/devices",
        Some(json!({"devices": ["d1"]})),
        StatusCode::NO_CONTENT,
    )
    .await;
    api.set("/v1/flags/new-radio/settings/all", "on").await;
    api.set("/v1/flags/new-radio/settings/groups/lab", "on")
        .await;
    api.set("/v1/flags/new-radio/settings/devices/d1", "on")
        .await;
    api.expect(
        Method::PUT,
        "/v1/flags/new-radio/kill",
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
}

#[tokio::test]
async fn a_kill_turns_a_flag_off_whatever_its_settings_say() {
    let api = Api::new().await;

    killed_everywhere(&api).await;

    let shown = api.flag_on_device("d1", "new-radio").await;
    assert_eq!(shown["resolution"], "killed");
    assert_eq!(shown["pending"], true);
}

#[tokio::test]
async fn lifting_a_kill_clears_the_settings_by_default() {
    let api = Api::new().await;
    killed_everywhere(&api).await;

    api.expect(
        Method::DELETE,
        "/v1/flags/new-radio/kill",
        None,
        StatusCode::NO_CONTENT,
    )
    .await;

    let shown = api.flag_on_device("d1", "new-radio").await;
    assert_eq!(
        (&shown["resolution"], &shown["level"]),
        (&json!("off"), &Value::Null)
    );
}

#[tokio::test]
async fn lifting_a_kill_keeps_the_limits() {
    let api = Api::new().await;
    killed_everywhere(&api).await;
    api.expect(
        Method::PUT,
        "/v1/flags/new-radio/limits",
        Some(json!({"hardware": ["B"]})),
        StatusCode::NO_CONTENT,
    )
    .await;

    api.expect(
        Method::DELETE,
        "/v1/flags/new-radio/kill",
        None,
        StatusCode::NO_CONTENT,
    )
    .await;

    assert_eq!(
        api.flag_on_device("d1", "new-radio").await["resolution"],
        "outside_hardware_limits"
    );
}

#[tokio::test]
async fn lifting_a_kill_with_restore_on_lift_keeps_the_settings() {
    let api = Api::with_restore_on_lift(true).await;
    killed_everywhere(&api).await;

    api.expect(
        Method::DELETE,
        "/v1/flags/new-radio/kill",
        None,
        StatusCode::NO_CONTENT,
    )
    .await;

    let shown = api.flag_on_device("d1", "new-radio").await;
    assert_eq!(
        (&shown["resolution"], &shown["level"]),
        (&json!("on"), &json!("device"))
    );
}

#[tokio::test]
async fn lifting_a_flag_that_is_not_killed_is_refused_and_keeps_its_settings() {
    let api = Api::new().await;
    api.create_flag("new-radio").await;
    api.set("/v1/flags/new-radio/settings/all", "on").await;
    api.device("d1", "1.0.0", "A", &["new-radio"], vec![]).await;

    let (status, body) = api
        .call(Method::DELETE, "/v1/flags/new-radio/kill", None)
        .await;

    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        body,
        json!({"error": "the flag \"new-radio\" is not killed"})
    );
    assert_eq!(
        api.flag_on_device("d1", "new-radio").await["resolution"],
        "on"
    );
}

// Retries: IOF-116, IOF-117.

#[tokio::test]
async fn a_retry_on_one_device_or_all_clears_the_revert() {
    let api = Api::new().await;
    api.create_flag("new-radio").await;
    api.set("/v1/flags/new-radio/settings/all", "on").await;
    api.device(
        "d1",
        "1.0.0",
        "A",
        &["new-radio"],
        vec![reverted("new-radio", 4)],
    )
    .await;
    api.device(
        "d2",
        "1.0.0",
        "A",
        &["new-radio"],
        vec![reverted("new-radio", 9)],
    )
    .await;
    api.device(
        "d3",
        "1.0.0",
        "A",
        &["new-radio"],
        vec![reverted("new-radio", 2)],
    )
    .await;

    let one = api
        .expect(
            Method::POST,
            "/v1/flags/new-radio/retries",
            Some(json!({"device": "d1"})),
            StatusCode::OK,
        )
        .await;
    let d1 = api.flag_on_device("d1", "new-radio").await;
    let d2 = api.flag_on_device("d2", "new-radio").await;
    let all = api
        .expect(
            Method::POST,
            "/v1/flags/new-radio/retries",
            Some(json!({})),
            StatusCode::OK,
        )
        .await;
    let d3 = api.flag_on_device("d3", "new-radio").await;

    assert_eq!(one, json!({"retried": 1}));
    assert_eq!((&d1["resolution"], &d1["retry"]), (&json!("on"), &json!(4)));
    assert_eq!(
        (&d2["resolution"], &d2["revert_reason"]),
        (&json!("reverted"), &json!("failure"))
    );
    assert_eq!(all, json!({"retried": 3}));
    assert_eq!((&d3["resolution"], &d3["retry"]), (&json!("on"), &json!(2)));
}

// Devices: IOF-20, IOF-21, IOF-95, IOF-126.

#[tokio::test]
async fn a_device_shows_what_it_reported_and_what_is_pending() {
    let api = Api::new().await;
    api.create_flag("new-radio").await;
    api.create_flag("fast-boot").await;
    api.create_flag("unused").await;
    api.set("/v1/flags/new-radio/settings/all", "on").await;
    api.device(
        "d1",
        "1.0.0",
        "A",
        &["new-radio", "fast-boot", "mystery"],
        vec![
            state("new-radio", FlagState::Confirmed),
            state("fast-boot", FlagState::OnTrial),
        ],
    )
    .await;

    let shown = api
        .expect(Method::GET, "/v1/devices/d1", None, StatusCode::OK)
        .await;

    assert_eq!(
        shown,
        json!({
            "id": "d1",
            "first_check_in": START,
            "last_check_in": START,
            "firmware_version": "1.0.0",
            "hardware_revision": "A",
            "protocol_version": [1, 0],
            "key_ids": [1],
            "held_set": null,
            "full_report_requested": false,
            "refusal": null,
            "flags": [
                {"name": "fast-boot", "resolution": "off", "level": null, "state": "on_trial",
                 "waiting_for_restart": false, "revert_reason": null, "revert_number": null,
                 "retry": null, "pending": true},
                {"name": "new-radio", "resolution": "on", "level": "all_devices",
                 "state": "confirmed", "waiting_for_restart": false, "revert_reason": null,
                 "revert_number": null, "retry": null, "pending": false},
                {"name": "unused", "resolution": "unsupported", "level": null, "state": null,
                 "waiting_for_restart": false, "revert_reason": null, "revert_number": null,
                 "retry": null, "pending": false}
            ],
            "unknown_flags": ["mystery"]
        })
    );
}

#[tokio::test]
async fn the_device_list_holds_every_device() {
    let api = Api::new().await;
    api.device("d2", "1.0.0", "A", &[], vec![]).await;
    api.device("d1", "1.0.0", "A", &[], vec![]).await;

    let listed = api
        .expect(Method::GET, "/v1/devices", None, StatusCode::OK)
        .await;

    let ids: Vec<&Value> = listed["devices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| &d["id"])
        .collect();
    assert_eq!(ids, [&json!("d1"), &json!("d2")]);
}

#[tokio::test]
async fn removing_a_device_deletes_its_record_settings_and_membership() {
    let api = Api::new().await;
    api.create_flag("new-radio").await;
    api.device("d1", "1.0.0", "A", &["new-radio"], vec![]).await;
    api.expect(
        Method::POST,
        "/v1/groups",
        Some(json!({"name": "lab"})),
        StatusCode::CREATED,
    )
    .await;
    api.expect(
        Method::PUT,
        "/v1/groups/lab/devices",
        Some(json!({"devices": ["d1"]})),
        StatusCode::NO_CONTENT,
    )
    .await;
    api.set("/v1/flags/new-radio/settings/groups/lab", "on")
        .await;
    api.set("/v1/flags/new-radio/settings/devices/d1", "off")
        .await;

    api.expect(
        Method::DELETE,
        "/v1/devices/d1",
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    let (gone, _) = api.call(Method::GET, "/v1/devices/d1", None).await;
    // The same ID checking in again starts with no device setting and no group.
    api.device("d1", "1.0.0", "A", &["new-radio"], vec![]).await;
    let back = api.flag_on_device("d1", "new-radio").await;
    let (again, _) = api.call(Method::DELETE, "/v1/devices/never", None).await;

    assert_eq!(gone, StatusCode::NOT_FOUND);
    assert_eq!(
        (&back["resolution"], &back["level"]),
        (&json!("off"), &Value::Null)
    );
    assert_eq!(again, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn an_operator_asks_a_device_for_a_full_report() {
    let api = Api::new().await;
    api.device("d1", "1.0.0", "A", &[], vec![]).await;

    api.expect(
        Method::POST,
        "/v1/devices/d1/report-requests",
        None,
        StatusCode::ACCEPTED,
    )
    .await;
    let (unknown, _) = api
        .call(Method::POST, "/v1/devices/never/report-requests", None)
        .await;

    let shown = api
        .expect(Method::GET, "/v1/devices/d1", None, StatusCode::OK)
        .await;
    assert_eq!(shown["full_report_requested"], true);
    assert_eq!(unknown, StatusCode::NOT_FOUND);
}

// Keys: IOF-41, IOF-73.

#[tokio::test]
async fn a_key_of_an_unknown_kind_is_refused() {
    let api = Api::new().await;

    let (status, _) = api
        .call(
            Method::POST,
            "/v1/keys",
            Some(json!({"name": "bob", "kind": "admin"})),
        )
        .await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_new_operator_key_works_until_it_is_revoked() {
    let api = Api::new().await;
    let created = api
        .expect(
            Method::POST,
            "/v1/keys",
            Some(json!({"name": "bob", "kind": "operator", "role": "viewer"})),
            StatusCode::CREATED,
        )
        .await;
    let bob = created["key"].as_str().unwrap().to_owned();
    let id = created["id"].as_i64().unwrap();

    let (before, _) = api
        .call_as(Some(&bob), Method::GET, "/v1/devices", None)
        .await;
    api.expect(
        Method::DELETE,
        &format!("/v1/keys/{id}"),
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    let (after, _) = api
        .call_as(Some(&bob), Method::GET, "/v1/devices", None)
        .await;
    let (unknown, _) = api.call(Method::DELETE, "/v1/keys/999", None).await;
    let (used, _) = api
        .call(
            Method::POST,
            "/v1/keys",
            Some(json!({"name": "alice", "kind": "operator", "role": "viewer"})),
        )
        .await;

    assert_eq!(
        (
            created["name"].clone(),
            created["kind"].clone(),
            created["role"].clone(),
            created["groups"].clone()
        ),
        (
            json!("bob"),
            json!("operator"),
            json!("viewer"),
            Value::Null
        )
    );
    assert!(bob.starts_with("iof_operator_"), "{bob}");
    assert_eq!(before, StatusCode::OK);
    assert_eq!(after, StatusCode::UNAUTHORIZED);
    assert_eq!(unknown, StatusCode::NOT_FOUND);
    assert_eq!(used, StatusCode::CONFLICT);
}

// The change log: IOF-42.

#[tokio::test]
async fn each_change_is_logged_with_who_and_when() {
    let api = Api::new().await;
    let bob = {
        let created = api
            .expect(
                Method::POST,
                "/v1/keys",
                Some(json!({"name": "bob", "kind": "operator", "role": "admin"})),
                StatusCode::CREATED,
            )
            .await;
        created["key"].as_str().unwrap().to_owned()
    };
    api.device(
        "d1",
        "1.0.0",
        "A",
        &["new-radio"],
        vec![reverted("new-radio", 1)],
    )
    .await;
    let mut logged = Vec::new();

    // Each step: the caller, the call, and the entry it must leave.
    let steps: Vec<(&str, Method, &str, Option<Value>, Value)> = vec![
        (
            "alice",
            Method::POST,
            "/v1/flags",
            Some(json!({"name": "new-radio"})),
            json!({"action": "create_flag", "detail": {"name": "new-radio", "description": "", "created_at": START + 1}}),
        ),
        (
            "bob",
            Method::PUT,
            "/v1/flags/new-radio/limits",
            Some(json!({"firmware": [{"exact": "b7"}], "hardware": ["A"]})),
            json!({"action": "set_limits", "detail": {"flag": "new-radio", "firmware": [{"exact": "b7"}], "hardware": ["A"]}}),
        ),
        (
            "alice",
            Method::PUT,
            "/v1/flags/new-radio/settings/all",
            Some(json!({"value": "on"})),
            json!({"action": "set_setting", "detail": {"flag": "new-radio", "scope": "all", "value": "on"}}),
        ),
        (
            "alice",
            Method::POST,
            "/v1/groups",
            Some(json!({"name": "lab"})),
            json!({"action": "create_group", "detail": {"name": "lab", "created_at": START + 4}}),
        ),
        (
            "alice",
            Method::PUT,
            "/v1/groups/lab/devices",
            Some(json!({"devices": ["d1"]})),
            json!({"action": "set_group_devices", "detail": {"group": "lab", "devices": ["d1"]}}),
        ),
        (
            "alice",
            Method::PUT,
            "/v1/flags/new-radio/settings/groups/lab",
            Some(json!({"value": "off"})),
            json!({"action": "set_setting", "detail": {"flag": "new-radio", "scope": "group", "group": "lab", "value": "off"}}),
        ),
        (
            "alice",
            Method::PUT,
            "/v1/flags/new-radio/settings/devices/d1",
            Some(json!({"value": "unset"})),
            json!({"action": "set_setting", "detail": {"flag": "new-radio", "scope": "device", "device": "d1", "value": "unset"}}),
        ),
        (
            "bob",
            Method::PUT,
            "/v1/flags/new-radio/kill",
            None,
            json!({"action": "kill", "detail": {"flag": "new-radio"}}),
        ),
        (
            "alice",
            Method::DELETE,
            "/v1/flags/new-radio/kill",
            None,
            json!({"action": "lift_kill", "detail": {"flag": "new-radio", "settings_kept": false, "settings_cleared": 2}}),
        ),
        (
            "alice",
            Method::POST,
            "/v1/flags/new-radio/retries",
            Some(json!({"device": "d1"})),
            json!({"action": "retry", "detail": {"flag": "new-radio", "device": "d1", "retried": 1}}),
        ),
        (
            "alice",
            Method::POST,
            "/v1/devices/d1/report-requests",
            None,
            json!({"action": "request_full_report", "detail": {"device": "d1"}}),
        ),
        (
            "alice",
            Method::DELETE,
            "/v1/devices/d1",
            None,
            json!({"action": "remove_device", "detail": {"device": "d1"}}),
        ),
        (
            "alice",
            Method::DELETE,
            "/v1/flags/new-radio",
            None,
            json!({"action": "delete_flag", "detail": {"flag": "new-radio"}}),
        ),
        (
            "alice",
            Method::POST,
            "/v1/keys",
            Some(json!({"name": "gateway", "kind": "connector"})),
            json!({"action": "create_key", "detail": {"id": 3, "name": "gateway", "kind": "connector", "role": null, "groups": null}}),
        ),
        (
            "bob",
            Method::DELETE,
            "/v1/keys/3",
            None,
            json!({"action": "revoke_key", "detail": {"id": 3}}),
        ),
    ];
    for (step, (who, method, path, body, mut expected)) in steps.into_iter().enumerate() {
        let at = START + 1 + step as i64;
        api.clock.store(at, Ordering::SeqCst);
        let token = if who == "alice" {
            api.alice.clone()
        } else {
            bob.clone()
        };
        let (status, answer) = api.call_as(Some(&token), method.clone(), path, body).await;
        assert!(status.is_success(), "{method} {path}: {status} {answer}");
        let mut entry = api.last_logged().await;
        entry.as_object_mut().unwrap().remove("id");
        expected["by"] = json!(who);
        expected["by_kind"] = json!("key");
        expected["by_id"] = json!(if who == "alice" { 1 } else { 2 });
        expected["at"] = json!(at);
        logged.push((entry, expected));
    }

    for (entry, expected) in logged {
        assert_eq!(entry, expected);
    }
}

#[tokio::test]
async fn a_refused_change_leaves_no_log_entry() {
    let api = Api::new().await;
    api.create_flag("new-radio").await;

    api.call(
        Method::POST,
        "/v1/flags",
        Some(json!({"name": "new-radio"})),
    )
    .await;
    api.call(Method::DELETE, "/v1/flags/new-radio/kill", None)
        .await;

    let log = api
        .expect(Method::GET, "/v1/change-log", None, StatusCode::OK)
        .await;
    assert_eq!(log["entries"].as_array().unwrap().len(), 1);
}

// The OpenAPI document, and IOF-120 on every route.

/// Every operation the OpenAPI document describes, as (method, path) with each path
/// parameter filled in.
fn documented() -> Vec<(Method, String)> {
    let document: Value = serde_json::from_str(api::OPENAPI).unwrap();
    let mut operations = Vec::new();
    for (path, item) in document["paths"].as_object().unwrap() {
        let path = path
            .replace("{name}", "new-radio")
            .replace("{group}", "lab")
            .replace("{device}", "d1")
            .replace("{id}", "1");
        for method in item.as_object().unwrap().keys() {
            operations.push((
                method.to_uppercase().parse::<Method>().unwrap(),
                path.clone(),
            ));
        }
    }
    operations.sort_by(|a, b| (&a.1, a.0.as_str()).cmp(&(&b.1, b.0.as_str())));
    operations
}

#[tokio::test]
async fn the_document_describes_every_route_in_the_design() {
    let operations: Vec<String> = documented()
        .into_iter()
        .map(|(method, path)| format!("{method} {path}"))
        .collect();

    assert_eq!(
        operations,
        [
            "GET /v1/change-log",
            "GET /v1/devices",
            "DELETE /v1/devices/1",
            "GET /v1/devices/1",
            "POST /v1/devices/1/report-requests",
            "GET /v1/flags",
            "POST /v1/flags",
            "DELETE /v1/flags/new-radio",
            "DELETE /v1/flags/new-radio/kill",
            "PUT /v1/flags/new-radio/kill",
            "PUT /v1/flags/new-radio/limits",
            "POST /v1/flags/new-radio/retries",
            "PUT /v1/flags/new-radio/settings/all",
            "PUT /v1/flags/new-radio/settings/devices/d1",
            "PUT /v1/flags/new-radio/settings/groups/lab",
            "GET /v1/groups",
            "POST /v1/groups",
            "PUT /v1/groups/lab/devices",
            "GET /v1/keys",
            "POST /v1/keys",
            "DELETE /v1/keys/1",
            "PUT /v1/keys/1/access",
            "GET /v1/openapi.json",
            "GET /v1/people",
            "PUT /v1/people/1/access",
        ]
    );
}

#[tokio::test]
async fn every_documented_route_refuses_a_connector_key_and_no_key() {
    let api = Api::new().await;
    let connector = api.create_key("gateway", "connector").await;

    let mut refused = Vec::new();
    for (method, path) in documented() {
        let (connector, _) = api
            .call_as(Some(&connector), method.clone(), &path, Some(json!({})))
            .await;
        let (none, _) = api
            .call_as(None, method.clone(), &path, Some(json!({})))
            .await;
        refused.push((format!("{method} {path}"), connector, none));
    }

    for (operation, connector, none) in refused {
        assert_eq!(
            connector,
            StatusCode::FORBIDDEN,
            "{operation} with a connector key"
        );
        assert_eq!(none, StatusCode::UNAUTHORIZED, "{operation} with no key");
    }
}

#[tokio::test]
async fn the_document_is_served_to_an_operator() {
    let api = Api::new().await;

    let served = api
        .expect(Method::GET, "/v1/openapi.json", None, StatusCode::OK)
        .await;

    assert_eq!(served, serde_json::from_str::<Value>(api::OPENAPI).unwrap());
    assert_eq!(served["openapi"], "3.1.0");
}

// Roles and group scope: IOF-68, IOF-120, IOF-158 to IOF-162. See "Each route" in
// design/roles/v1.md.

/// The callers the role table calls each route with, and the letter that stands for each:
/// viewer, operator and admin for every device, the same limited to the group "lab", and
/// a connector key.
const CALLERS: [(char, &str); 7] = [
    ('V', "viewer"),
    ('O', "operator"),
    ('A', "admin"),
    ('v', "lab viewer"),
    ('o', "lab operator"),
    ('a', "lab admin"),
    ('c', "connector"),
];

/// A flag "new-radio" reverted on the devices "d1", in the group "lab", and "d2", in the
/// group "beta"; a key for each caller in `CALLERS`; a person 1, "Pat", a viewer limited
/// to "lab"; and a key "target", a viewer limited to "lab". Returns the tokens by caller
/// letter, and the target's ID.
async fn roles_fixture() -> (Api, std::collections::HashMap<char, String>, i64) {
    let api = Api::new().await;
    api.create_flag("new-radio").await;
    for (device, group) in [("d1", "lab"), ("d2", "beta")] {
        api.device(
            device,
            "1.0.0",
            "A",
            &["new-radio"],
            vec![reverted("new-radio", 1)],
        )
        .await;
        api.expect(
            Method::POST,
            "/v1/groups",
            Some(json!({"name": group})),
            StatusCode::CREATED,
        )
        .await;
        api.expect(
            Method::PUT,
            &format!("/v1/groups/{group}/devices"),
            Some(json!({"devices": [device]})),
            StatusCode::NO_CONTENT,
        )
        .await;
    }
    let mut tokens = std::collections::HashMap::new();
    for (letter, name) in CALLERS {
        let body = match letter {
            'c' => json!({"name": name, "kind": "connector"}),
            _ => json!({
                "name": name,
                "kind": "operator",
                "role": name.trim_start_matches("lab "),
                "groups": letter.is_lowercase().then(|| json!(["lab"])),
            }),
        };
        let created = api
            .expect(Method::POST, "/v1/keys", Some(body), StatusCode::CREATED)
            .await;
        tokens.insert(letter, created["key"].as_str().unwrap().to_owned());
    }
    api.person("Pat", "lab-team").await;
    let target = api
        .expect(
            Method::POST,
            "/v1/keys",
            Some(
                json!({"name": "target", "kind": "operator", "role": "viewer", "groups": ["lab"]}),
            ),
            StatusCode::CREATED,
        )
        .await;
    (api, tokens, target["id"].as_i64().unwrap())
}

/// Every route of the role table: its method and path as the OpenAPI document writes
/// them, the path called with `{target}` for the target key, the body, and the letters
/// of the callers it allows. The rows on "beta" and "d2" are outside the group "lab".
fn role_table() -> Vec<(
    Method,
    &'static str,
    &'static str,
    Option<Value>,
    &'static str,
)> {
    let on = || Some(json!({"value": "on"}));
    vec![
        (
            Method::GET,
            "/v1/openapi.json",
            "/v1/openapi.json",
            None,
            "VOAvoa",
        ),
        (Method::GET, "/v1/change-log", "/v1/change-log", None, "VOA"),
        (Method::GET, "/v1/flags", "/v1/flags", None, "VOAvoa"),
        (Method::GET, "/v1/groups", "/v1/groups", None, "VOAvoa"),
        (Method::GET, "/v1/people", "/v1/people", None, "Aa"),
        (
            Method::PUT,
            "/v1/people/{id}/access",
            "/v1/people/1/access",
            Some(json!({"role": "operator", "groups": ["lab"]})),
            "Aa",
        ),
        (Method::GET, "/v1/devices", "/v1/devices", None, "VOAvoa"),
        (
            Method::GET,
            "/v1/devices/{id}",
            "/v1/devices/d1",
            None,
            "VOAvoa",
        ),
        (
            Method::GET,
            "/v1/devices/{id}",
            "/v1/devices/d2",
            None,
            "VOA",
        ),
        (
            Method::DELETE,
            "/v1/devices/{id}",
            "/v1/devices/d1",
            None,
            "OAoa",
        ),
        (
            Method::DELETE,
            "/v1/devices/{id}",
            "/v1/devices/d2",
            None,
            "OA",
        ),
        (
            Method::POST,
            "/v1/devices/{id}/report-requests",
            "/v1/devices/d1/report-requests",
            None,
            "OAoa",
        ),
        (
            Method::POST,
            "/v1/devices/{id}/report-requests",
            "/v1/devices/d2/report-requests",
            None,
            "OA",
        ),
        (
            Method::POST,
            "/v1/flags",
            "/v1/flags",
            Some(json!({"name": "other"})),
            "OAoa",
        ),
        (
            Method::DELETE,
            "/v1/flags/{name}",
            "/v1/flags/new-radio",
            None,
            "OA",
        ),
        (
            Method::PUT,
            "/v1/flags/{name}/limits",
            "/v1/flags/new-radio/limits",
            Some(json!({"hardware": ["A"]})),
            "OA",
        ),
        (
            Method::PUT,
            "/v1/flags/{name}/settings/all",
            "/v1/flags/new-radio/settings/all",
            on(),
            "OA",
        ),
        (
            Method::PUT,
            "/v1/flags/{name}/settings/groups/{group}",
            "/v1/flags/new-radio/settings/groups/lab",
            on(),
            "OAoa",
        ),
        (
            Method::PUT,
            "/v1/flags/{name}/settings/groups/{group}",
            "/v1/flags/new-radio/settings/groups/beta",
            on(),
            "OA",
        ),
        (
            Method::PUT,
            "/v1/flags/{name}/settings/devices/{device}",
            "/v1/flags/new-radio/settings/devices/d1",
            on(),
            "OAoa",
        ),
        (
            Method::PUT,
            "/v1/flags/{name}/settings/devices/{device}",
            "/v1/flags/new-radio/settings/devices/d2",
            on(),
            "OA",
        ),
        (
            Method::PUT,
            "/v1/flags/{name}/kill",
            "/v1/flags/new-radio/kill",
            None,
            "OA",
        ),
        (
            Method::DELETE,
            "/v1/flags/{name}/kill",
            "/v1/flags/new-radio/kill",
            None,
            "OA",
        ),
        (
            Method::POST,
            "/v1/flags/{name}/retries",
            "/v1/flags/new-radio/retries",
            Some(json!({"device": "d1"})),
            "OAoa",
        ),
        (
            Method::POST,
            "/v1/flags/{name}/retries",
            "/v1/flags/new-radio/retries",
            Some(json!({"device": "d2"})),
            "OA",
        ),
        (
            Method::POST,
            "/v1/flags/{name}/retries",
            "/v1/flags/new-radio/retries",
            Some(json!({})),
            "OAoa",
        ),
        (
            Method::POST,
            "/v1/groups",
            "/v1/groups",
            Some(json!({"name": "new"})),
            "OA",
        ),
        (
            Method::PUT,
            "/v1/groups/{group}/devices",
            "/v1/groups/lab/devices",
            Some(json!({"devices": ["d1"]})),
            "OA",
        ),
        (Method::GET, "/v1/keys", "/v1/keys", None, "Aa"),
        (
            Method::POST,
            "/v1/keys",
            "/v1/keys",
            Some(json!({"name": "new", "kind": "operator", "role": "viewer", "groups": ["lab"]})),
            "Aa",
        ),
        (
            Method::PUT,
            "/v1/keys/{id}/access",
            "/v1/keys/{target}/access",
            Some(json!({"role": "operator", "groups": ["lab"]})),
            "Aa",
        ),
        (
            Method::DELETE,
            "/v1/keys/{id}",
            "/v1/keys/{target}",
            None,
            "Aa",
        ),
    ]
}

#[tokio::test]
async fn the_role_table_has_a_row_for_every_documented_route() {
    let document: Value = serde_json::from_str(api::OPENAPI).unwrap();
    let mut documented: Vec<String> = document["paths"]
        .as_object()
        .unwrap()
        .iter()
        .flat_map(|(path, item)| {
            item.as_object()
                .unwrap()
                .keys()
                .map(move |method| format!("{} {path}", method.to_uppercase()))
        })
        .collect();
    let mut table: Vec<String> = role_table()
        .into_iter()
        .map(|(method, route, ..)| format!("{method} {route}"))
        .collect();
    documented.sort();
    table.sort();
    table.dedup();

    assert_eq!(table, documented);
}

#[tokio::test]
async fn each_route_allows_only_the_roles_and_groups_the_design_names() {
    let (fixture, tokens, target) = roles_fixture().await;
    let mut outcomes = Vec::new();
    for (method, _, path, body, allows) in role_table() {
        for (letter, caller) in CALLERS {
            // Each call gets its own copy, so an allowed change can't spoil the next call.
            let api = fixture.copy().await;
            if path.ends_with("/kill") && method == Method::DELETE {
                api.expect(Method::PUT, path, None, StatusCode::NO_CONTENT)
                    .await;
            }
            let path = path.replace("{target}", &target.to_string());
            let (status, answer) = api
                .call_as(Some(&tokens[&letter]), method.clone(), &path, body.clone())
                .await;
            let allowed = allows.contains(letter);
            let fits = if allowed {
                status.is_success()
            } else {
                status == StatusCode::FORBIDDEN
            };
            outcomes.push((
                format!("{method} {path} as {caller}"),
                allowed,
                status,
                answer,
                fits,
            ));
        }
    }

    let wrong: Vec<String> = outcomes
        .into_iter()
        .filter(|(.., fits)| !fits)
        .map(|(call, allowed, status, answer, _)| {
            let wanted = if allowed { "allowed" } else { "refused" };
            format!("{call}: wanted {wanted}, got {status} {answer}")
        })
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[tokio::test]
async fn a_refusal_says_which_role_or_group_it_needed() {
    let (api, tokens, target) = roles_fixture().await;
    let cases = [
        (
            'O',
            Method::GET,
            "/v1/keys".to_owned(),
            None,
            "this needs the admin role, and the key \"operator\" has the operator role",
        ),
        (
            'V',
            Method::PUT,
            "/v1/flags/new-radio/kill".to_owned(),
            None,
            "this needs the operator role, and the key \"viewer\" has the viewer role",
        ),
        (
            'o',
            Method::PUT,
            "/v1/flags/new-radio/settings/all".to_owned(),
            Some(json!({"value": "on"})),
            "this needs a role not limited to groups, and the key \"lab operator\" is limited to \"lab\"",
        ),
        (
            'o',
            Method::PUT,
            "/v1/flags/new-radio/settings/groups/beta".to_owned(),
            Some(json!({"value": "on"})),
            "this needs the group \"beta\", and the key \"lab operator\" is limited to \"lab\"",
        ),
        (
            'v',
            Method::GET,
            "/v1/devices/d2".to_owned(),
            None,
            "this needs a group that holds the device \"d2\", and the key \"lab viewer\" is limited to \"lab\"",
        ),
        (
            'a',
            Method::DELETE,
            "/v1/keys/1".to_owned(),
            None,
            "this needs the key 1 to be within the groups \"lab\" that the key \"lab admin\" is limited to",
        ),
        (
            'a',
            Method::POST,
            "/v1/keys".to_owned(),
            Some(json!({"name": "wide", "kind": "operator", "role": "admin"})),
            "this needs the new access to be within the groups \"lab\" that the key \"lab admin\" is limited to",
        ),
        (
            'a',
            Method::PUT,
            format!("/v1/keys/{target}/access"),
            Some(json!({"role": "viewer", "groups": ["lab", "beta"]})),
            "this needs the new access to be within the groups \"lab\" that the key \"lab admin\" is limited to",
        ),
    ];

    for (letter, method, path, body, sentence) in cases {
        let (status, answer) = api
            .call_as(Some(&tokens[&letter]), method.clone(), &path, body)
            .await;
        assert_eq!(
            (status, answer),
            (StatusCode::FORBIDDEN, json!({"error": sentence})),
            "{method} {path}"
        );
    }
}

#[tokio::test]
async fn an_admin_limited_to_groups_cannot_set_access_for_a_person_outside_them_or_widen_it() {
    let (api, tokens, _) = roles_fixture().await;
    // Person 2 is an admin for every device, so outside the group "lab".
    let wide = api.person("Ann", "iof-admins").await;

    let cases = [
        (
            wide,
            json!({"role": "viewer", "groups": ["lab"]}),
            "this needs the person 2 to be within the groups \"lab\" that the key \"lab admin\" is limited to",
        ),
        (
            1,
            json!({"role": "viewer", "groups": ["lab", "beta"]}),
            "this needs the new access to be within the groups \"lab\" that the key \"lab admin\" is limited to",
        ),
    ];

    for (id, body, sentence) in cases {
        let (status, answer) = api
            .call_as(
                Some(&tokens[&'a']),
                Method::PUT,
                &format!("/v1/people/{id}/access"),
                Some(body),
            )
            .await;
        assert_eq!(
            (status, answer),
            (StatusCode::FORBIDDEN, json!({"error": sentence})),
            "person {id}"
        );
    }
}

#[tokio::test]
async fn a_refusal_does_not_say_whether_a_device_exists() {
    let (api, tokens, _) = roles_fixture().await;

    let (known, _) = api
        .call_as(Some(&tokens[&'v']), Method::GET, "/v1/devices/d2", None)
        .await;
    let (unknown, _) = api
        .call_as(
            Some(&tokens[&'v']),
            Method::GET,
            "/v1/devices/nowhere",
            None,
        )
        .await;

    assert_eq!(
        (known, unknown),
        (StatusCode::FORBIDDEN, StatusCode::FORBIDDEN)
    );
}

#[tokio::test]
async fn a_limited_caller_lists_only_the_devices_and_keys_it_reaches() {
    let (api, tokens, _) = roles_fixture().await;

    let devices = api
        .call_as(Some(&tokens[&'v']), Method::GET, "/v1/devices", None)
        .await
        .1;
    let keys = api
        .call_as(Some(&tokens[&'a']), Method::GET, "/v1/keys", None)
        .await
        .1;

    let ids: Vec<&Value> = devices["devices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|device| &device["id"])
        .collect();
    assert_eq!(ids, [&json!("d1")]);
    let names: Vec<&Value> = keys["keys"]
        .as_array()
        .unwrap()
        .iter()
        .map(|key| &key["name"])
        .collect();
    assert_eq!(
        names,
        [
            &json!("lab viewer"),
            &json!("lab operator"),
            &json!("lab admin"),
            &json!("target")
        ]
    );
}

#[tokio::test]
async fn the_key_list_shows_each_keys_role_and_groups() {
    let (api, _, target) = roles_fixture().await;

    let keys = api
        .expect(Method::GET, "/v1/keys", None, StatusCode::OK)
        .await;

    let listed = |id: i64| {
        keys["keys"]
            .as_array()
            .unwrap()
            .iter()
            .find(|key| key["id"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(
        listed(target),
        json!({
            "id": target,
            "name": "target",
            "kind": "operator",
            "role": "viewer",
            "groups": ["lab"],
            "created_by": "alice",
            "created_at": START,
            "revoked_at": null,
        })
    );
    assert_eq!(listed(8)["kind"], "connector");
    assert_eq!(listed(8)["role"], Value::Null);
}

#[tokio::test]
async fn a_limited_retry_reaches_only_the_callers_devices() {
    let (api, tokens, _) = roles_fixture().await;

    let (_, answer) = api
        .call_as(
            Some(&tokens[&'o']),
            Method::POST,
            "/v1/flags/new-radio/retries",
            Some(json!({})),
        )
        .await;

    assert_eq!(answer, json!({"retried": 1}));
    assert_eq!(api.flag_on_device("d1", "new-radio").await["retry"], 1);
    assert_eq!(
        api.flag_on_device("d2", "new-radio").await["retry"],
        Value::Null
    );
}

#[tokio::test]
async fn any_role_revokes_its_own_key_and_no_other() {
    let (api, tokens, target) = roles_fixture().await;

    let (other, _) = api
        .call_as(
            Some(&tokens[&'v']),
            Method::DELETE,
            &format!("/v1/keys/{target}"),
            None,
        )
        .await;
    // The lab viewer is the fourth key: alice, viewer, operator, lab viewer.
    let (own, _) = api
        .call_as(Some(&tokens[&'v']), Method::DELETE, "/v1/keys/5", None)
        .await;
    let (after, _) = api
        .call_as(Some(&tokens[&'v']), Method::GET, "/v1/devices", None)
        .await;

    assert_eq!(
        (other, own, after),
        (
            StatusCode::FORBIDDEN,
            StatusCode::NO_CONTENT,
            StatusCode::UNAUTHORIZED
        )
    );
}

#[tokio::test]
async fn a_key_made_before_roles_is_refused_until_an_admin_gives_it_one() {
    let api = Api::new().await;
    let old = api
        .expect(
            Method::POST,
            "/v1/keys",
            Some(json!({"name": "old", "kind": "operator", "role": "admin"})),
            StatusCode::CREATED,
        )
        .await;
    let (id, token) = (old["id"].as_i64().unwrap(), old["key"].as_str().unwrap());
    sqlx::query("UPDATE api_keys SET role = NULL WHERE id = ?")
        .bind(id)
        .execute(&api.pool)
        .await
        .unwrap();

    let before = api
        .call_as(Some(token), Method::GET, "/v1/devices", None)
        .await;
    api.expect(
        Method::PUT,
        &format!("/v1/keys/{id}/access"),
        Some(json!({"role": "viewer"})),
        StatusCode::NO_CONTENT,
    )
    .await;
    let (after, _) = api
        .call_as(Some(token), Method::GET, "/v1/devices", None)
        .await;

    assert_eq!(
        before,
        (
            StatusCode::FORBIDDEN,
            json!({"error": "this needs the viewer role, and the key \"old\" has no role: an admin gives it one"})
        )
    );
    assert_eq!(after, StatusCode::OK);
}

#[tokio::test]
async fn a_key_with_access_that_does_not_fit_is_refused() {
    let api = Api::new().await;
    let cases = [
        (
            json!({"name": "k", "kind": "operator"}),
            StatusCode::BAD_REQUEST,
            "an operator key needs a role: viewer, operator or admin",
        ),
        (
            json!({"name": "k", "kind": "operator", "groups": ["lab"]}),
            StatusCode::BAD_REQUEST,
            "an operator key needs a role: viewer, operator or admin",
        ),
        (
            json!({"name": "k", "kind": "connector", "role": "viewer"}),
            StatusCode::BAD_REQUEST,
            "a connector key has no role and no groups: it reaches only the check-in call",
        ),
        (
            json!({"name": "k", "kind": "operator", "role": "viewer", "groups": []}),
            StatusCode::BAD_REQUEST,
            "a key limited to groups needs at least one; leave groups out for every device",
        ),
        (
            json!({"name": "k", "kind": "operator", "role": "viewer", "groups": ["nowhere"]}),
            StatusCode::NOT_FOUND,
            "no group is named \"nowhere\"",
        ),
    ];

    for (body, status, sentence) in cases {
        let answer = api
            .expect(Method::POST, "/v1/keys", Some(body), status)
            .await;
        assert_eq!(answer, json!({"error": sentence}));
    }
    api.create_key("gateway", "connector").await;
    let (status, answer) = api
        .call(
            Method::PUT,
            "/v1/keys/2/access",
            Some(json!({"role": "viewer"})),
        )
        .await;
    assert_eq!(
        (status, answer),
        (
            StatusCode::BAD_REQUEST,
            json!({"error": "a connector key has no role and no groups: it reaches only the check-in call"})
        )
    );
}

#[tokio::test]
async fn a_change_of_access_is_logged() {
    let (api, _, target) = roles_fixture().await;
    api.expect(
        Method::PUT,
        &format!("/v1/keys/{target}/access"),
        Some(json!({"role": "operator", "groups": ["lab", "beta"]})),
        StatusCode::NO_CONTENT,
    )
    .await;

    let mut entry = api.last_logged().await;
    entry.as_object_mut().unwrap().remove("id");

    assert_eq!(
        entry,
        json!({
            "at": START,
            "by": "alice",
            "by_kind": "key",
            "by_id": 1,
            "action": "set_key_access",
            "detail": {"id": target, "role": "operator", "groups": ["beta", "lab"]},
        })
    );
}

// The reads the web UI shows (IOF-59): flags and groups.

#[tokio::test]
async fn the_flag_list_shows_each_flags_kill_limits_and_settings() {
    let api = Api::new().await;
    api.create_flag("new-radio").await;
    api.create_flag("dark-mode").await;
    api.expect(
        Method::POST,
        "/v1/groups",
        Some(json!({"name": "lab"})),
        StatusCode::CREATED,
    )
    .await;
    api.set("/v1/flags/new-radio/settings/all", "off").await;
    api.set("/v1/flags/new-radio/settings/groups/lab", "on")
        .await;
    api.set("/v1/flags/new-radio/settings/devices/d1", "off")
        .await;
    api.expect(
        Method::PUT,
        "/v1/flags/new-radio/limits",
        Some(json!({"firmware": [{"exact": "2.0.0-rc1"}, {"min": "2.1.0"}], "hardware": ["B"]})),
        StatusCode::NO_CONTENT,
    )
    .await;
    api.expect(
        Method::PUT,
        "/v1/flags/dark-mode/kill",
        None,
        StatusCode::NO_CONTENT,
    )
    .await;

    let listed = api
        .expect(Method::GET, "/v1/flags", None, StatusCode::OK)
        .await;

    assert_eq!(
        listed,
        json!({"flags": [
            {
                "name": "dark-mode",
                "description": "",
                "created_at": START,
                "killed": {"by": "alice", "at": START},
                "limits": {"firmware": [], "hardware": []},
                "settings": {"all_devices": null, "groups": {}, "devices": {}},
            },
            {
                "name": "new-radio",
                "description": "",
                "created_at": START,
                "killed": null,
                "limits": {
                    "firmware": [{"exact": "2.0.0-rc1"}, {"min": "2.1.0"}],
                    "hardware": ["B"],
                },
                "settings": {
                    "all_devices": "off",
                    "groups": {"lab": "on"},
                    "devices": {"d1": "off"},
                },
            },
        ]})
    );
}

#[tokio::test]
async fn the_group_list_shows_each_groups_devices() {
    let api = Api::new().await;
    for group in ["lab", "beta"] {
        api.expect(
            Method::POST,
            "/v1/groups",
            Some(json!({"name": group})),
            StatusCode::CREATED,
        )
        .await;
    }
    api.expect(
        Method::PUT,
        "/v1/groups/lab/devices",
        Some(json!({"devices": ["d2", "d1"]})),
        StatusCode::NO_CONTENT,
    )
    .await;

    let listed = api
        .expect(Method::GET, "/v1/groups", None, StatusCode::OK)
        .await;

    assert_eq!(
        listed,
        json!({"groups": [
            {"name": "beta", "created_at": START, "devices": []},
            {"name": "lab", "created_at": START, "devices": ["d1", "d2"]},
        ]})
    );
}

#[tokio::test]
async fn a_limited_caller_sees_only_its_groups_and_the_settings_it_reaches() {
    let (api, tokens, _) = roles_fixture().await;
    api.set("/v1/flags/new-radio/settings/all", "on").await;
    api.set("/v1/flags/new-radio/settings/groups/lab", "on")
        .await;
    api.set("/v1/flags/new-radio/settings/groups/beta", "off")
        .await;
    api.set("/v1/flags/new-radio/settings/devices/d1", "on")
        .await;
    api.set("/v1/flags/new-radio/settings/devices/d2", "off")
        .await;

    let (_, flags) = api
        .call_as(Some(&tokens[&'v']), Method::GET, "/v1/flags", None)
        .await;
    let (_, groups) = api
        .call_as(Some(&tokens[&'v']), Method::GET, "/v1/groups", None)
        .await;

    assert_eq!(
        flags["flags"][0]["settings"],
        json!({"all_devices": "on", "groups": {"lab": "on"}, "devices": {"d1": "on"}})
    );
    assert_eq!(
        groups,
        json!({"groups": [{"name": "lab", "created_at": START, "devices": ["d1"]}]})
    );
}

// People: IOF-68, IOF-164. A signed-in person calls the API as the web UI does.

#[tokio::test]
async fn an_admin_lists_the_people_who_signed_in() {
    let (api, tokens, _) = roles_fixture().await;
    api.person("Ann", "iof-admins").await;

    let (_, all) = api
        .call_as(Some(&tokens[&'A']), Method::GET, "/v1/people", None)
        .await;
    let (_, limited) = api
        .call_as(Some(&tokens[&'a']), Method::GET, "/v1/people", None)
        .await;

    assert_eq!(
        all["people"],
        json!([
            {
                "id": 1, "issuer": "https://id.example", "subject": "sub-Pat", "name": "Pat",
                "role": "viewer", "groups": ["lab"], "access_from": "provider",
                "first_sign_in": START, "last_sign_in": START,
            },
            {
                "id": 2, "issuer": "https://id.example", "subject": "sub-Ann", "name": "Ann",
                "role": "admin", "groups": null, "access_from": "provider",
                "first_sign_in": START, "last_sign_in": START,
            },
        ])
    );
    assert_eq!(limited["people"].as_array().unwrap().len(), 1);
    assert_eq!(limited["people"][0]["name"], "Pat");
}

#[tokio::test]
async fn an_admin_sets_a_persons_access_in_iof_and_it_is_logged() {
    let (api, _, _) = roles_fixture().await;

    api.expect(
        Method::PUT,
        "/v1/people/1/access",
        Some(json!({"role": "operator"})),
        StatusCode::NO_CONTENT,
    )
    .await;
    // Sign-in no longer takes the access from the provider.
    api.person("Pat", "lab-team").await;

    let (_, people) = api.call(Method::GET, "/v1/people", None).await;
    assert_eq!(people["people"][0]["role"], "operator");
    assert_eq!(people["people"][0]["groups"], Value::Null);
    assert_eq!(people["people"][0]["access_from"], "iof");
    let logged = api.last_logged().await;
    assert_eq!(logged["action"], "set_person_access");
    assert_eq!(
        logged["detail"],
        json!({"id": 1, "role": "operator", "groups": null})
    );
}

#[tokio::test]
async fn setting_the_access_of_a_person_who_does_not_exist_is_refused() {
    let api = Api::new().await;

    let (status, answer) = api
        .call(
            Method::PUT,
            "/v1/people/9/access",
            Some(json!({"role": "viewer"})),
        )
        .await;

    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(answer["error"], "no person has the ID 9");
}

#[tokio::test]
async fn a_persons_change_is_logged_as_the_person() {
    let api = Api::new().await;
    api.create_flag("new-radio").await;
    let ann = api.person("Ann", "iof-admins").await;
    let caller = api.session_of(ann).await;

    let (status, _) = api
        .call_for(&caller, Method::PUT, "/v1/flags/new-radio/kill", None)
        .await;

    assert_eq!(status, StatusCode::NO_CONTENT);
    let logged = api.last_logged().await;
    assert_eq!(
        (&logged["by"], &logged["by_kind"], &logged["by_id"]),
        (&json!("Ann"), &json!("person"), &json!(ann))
    );
}

#[tokio::test]
async fn a_person_is_refused_as_a_key_would_be_and_named_as_a_person() {
    let (api, ..) = roles_fixture().await;
    let pat = api.session_of(1).await;

    let (status, answer) = api
        .call_for(&pat, Method::PUT, "/v1/flags/new-radio/kill", None)
        .await;

    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(
        answer["error"],
        "this needs the operator role, and the person \"Pat\" has the viewer role"
    );
}

#[tokio::test]
async fn a_person_cannot_revoke_the_key_that_shares_their_id() {
    let api = Api::new().await;
    // alice's key has ID 1; so does the first person, a viewer.
    let pat = api.person("Pat", "lab-team").await;
    assert_eq!(pat, 1);
    let caller = api.session_of(pat).await;

    let (status, _) = api
        .call_for(&caller, Method::DELETE, "/v1/keys/1", None)
        .await;

    assert_eq!(status, StatusCode::FORBIDDEN);
    api.expect(Method::GET, "/v1/change-log", None, StatusCode::OK)
        .await;
}

// The OpenAPI document checked against the server's answers, so the web UI and the Rust
// client, both built from the document, read what the server sends.

/// Adds to `errors` each way `value`, at `at`, does not fit `schema`. It knows the parts of
/// JSON Schema the document uses: `$ref`, `oneOf`, `enum`, `type`, `required`,
/// `properties`, `additionalProperties`, `items`, `minItems` and `maxItems`.
fn misfits(document: &Value, schema: &Value, value: &Value, at: &str, errors: &mut Vec<String>) {
    if let Some(reference) = schema["$ref"].as_str() {
        let name = reference.trim_start_matches("#/components/schemas/");
        let target = &document["components"]["schemas"][name];
        assert!(!target.is_null(), "{at}: no schema {reference}");
        return misfits(document, target, value, at, errors);
    }
    if let Some(options) = schema["oneOf"].as_array() {
        let fitting = options
            .iter()
            .filter(|option| {
                let mut inner = Vec::new();
                misfits(document, option, value, at, &mut inner);
                inner.is_empty()
            })
            .count();
        if fitting != 1 {
            errors.push(format!("{at}: {value} fits {fitting} of oneOf"));
        }
        return;
    }
    if let Some(allowed) = schema["enum"].as_array()
        && !allowed.contains(value)
    {
        errors.push(format!("{at}: {value} is not one of {allowed:?}"));
    }
    let types: Vec<&str> = match &schema["type"] {
        Value::String(one) => vec![one.as_str()],
        Value::Array(many) => many.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    let is = |kind: &str| match kind {
        "null" => value.is_null(),
        "boolean" => value.is_boolean(),
        "integer" => value.is_i64() || value.is_u64(),
        "number" => value.is_number(),
        "string" => value.is_string(),
        "array" => value.is_array(),
        "object" => value.is_object(),
        _ => panic!("{at}: unknown type {kind}"),
    };
    if !types.is_empty() && !types.iter().any(|kind| is(kind)) {
        errors.push(format!("{at}: {value} is not of type {types:?}"));
        return;
    }
    if let Some(object) = value.as_object() {
        for name in schema["required"].as_array().into_iter().flatten() {
            let name = name.as_str().unwrap();
            if !object.contains_key(name) {
                errors.push(format!("{at}: lacks {name}"));
            }
        }
        for (name, member) in object {
            let at = format!("{at}.{name}");
            match (&schema["properties"][name], &schema["additionalProperties"]) {
                (Value::Null, Value::Bool(false)) => {
                    errors.push(format!("{at}: not in the schema"))
                }
                (Value::Null, Value::Object(_)) => misfits(
                    document,
                    &schema["additionalProperties"],
                    member,
                    &at,
                    errors,
                ),
                (Value::Null, _) => {
                    if schema["properties"].is_object() {
                        errors.push(format!("{at}: not in the schema"));
                    }
                }
                (property, _) => misfits(document, property, member, &at, errors),
            }
        }
    }
    if let Some(items) = value.as_array() {
        let length = items.len() as u64;
        if schema["minItems"].as_u64().is_some_and(|min| length < min)
            || schema["maxItems"].as_u64().is_some_and(|max| length > max)
        {
            errors.push(format!("{at}: {length} items"));
        }
        if !schema["items"].is_null() {
            for (index, item) in items.iter().enumerate() {
                misfits(
                    document,
                    &schema["items"],
                    item,
                    &format!("{at}[{index}]"),
                    errors,
                );
            }
        }
    }
}

#[tokio::test]
async fn each_read_answers_as_the_document_describes() {
    let (api, tokens, _) = roles_fixture().await;
    api.set("/v1/flags/new-radio/settings/all", "on").await;
    api.set("/v1/flags/new-radio/settings/groups/lab", "off")
        .await;
    api.set("/v1/flags/new-radio/settings/devices/d1", "on")
        .await;
    api.expect(
        Method::PUT,
        "/v1/flags/new-radio/limits",
        Some(json!({"firmware": [{"exact": "2.0.0-rc1"}, {"min": "1.0.0", "max": "2.0.0"}], "hardware": ["A"]})),
        StatusCode::NO_CONTENT,
    )
    .await;
    api.expect(
        Method::PUT,
        "/v1/flags/new-radio/kill",
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    let document: Value = serde_json::from_str(api::OPENAPI).unwrap();

    let mut errors = Vec::new();
    for (method, route, path, ..) in role_table() {
        if method != Method::GET {
            continue;
        }
        let (status, answer) = api.call_as(Some(&tokens[&'A']), method, path, None).await;
        assert_eq!(status, StatusCode::OK, "GET {path}: {answer}");
        let schema = &document["paths"][route]["get"]["responses"]["200"]["content"]["application/json"]
            ["schema"];
        assert!(!schema.is_null(), "GET {route} documents no answer");
        misfits(
            &document,
            schema,
            &answer,
            &format!("GET {path}"),
            &mut errors,
        );
    }

    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

#[test]
fn the_check_finds_an_answer_that_does_not_fit() {
    let document: Value = serde_json::from_str(api::OPENAPI).unwrap();
    let schema = json!({"$ref": "#/components/schemas/GroupDetail"});
    let mut errors = Vec::new();

    misfits(
        &document,
        &schema,
        &json!({"name": 3, "created_at": 1, "devices": ["d1"], "extra": true}),
        "group",
        &mut errors,
    );

    assert_eq!(
        errors,
        [
            "group.extra: not in the schema",
            "group.name: 3 is not of type [\"string\"]"
        ]
    );
}
