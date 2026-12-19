//! The operator API, called the way an operator's script calls it: JSON over HTTP with a
//! bearer key. Each test builds its own database and clock.

use iof_server_test_support::database as test_database;

#[path = "support/schema.rs"]
mod schema;
use schema::misfits;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use serde_json::{Value, json};
use sqlx::AnyPool;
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
    own_flags: false,
};

/// The clock's reading when a test starts, in Unix milliseconds.
const START: i64 = 1_764_633_600_000;

struct Api {
    _dir: tempfile::TempDir,
    pool: AnyPool,
    clock: Arc<AtomicI64>,
    restore_on_enable: bool,
    /// The key of the operator "alice".
    alice: String,
}

impl Api {
    async fn new() -> Self {
        Self::with_restore_on_enable(false).await
    }

    async fn with_restore_on_enable(restore_on_enable: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = test_database::database(dir.path());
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
            restore_on_enable,
            alice,
        }
    }

    /// A copy of this API's data, with its own database, clock and alice. No request is
    /// running, so the database file is whole and a plain copy of it is a copy of the data.
    async fn copy(&self) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let url = &self.pool.connect_options().database_url;
        let source = match url.scheme() {
            "sqlite" => test_database::database(self._dir.path()),
            _ => database::Location::Postgres(url.to_string()),
        };
        let path = test_database::copy_of(&source, dir.path()).await;
        Self {
            pool: database::pool(&path).await.unwrap(),
            _dir: dir,
            clock: Arc::new(AtomicI64::new(self.clock.load(Ordering::SeqCst))),
            restore_on_enable: self.restore_on_enable,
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
            self.restore_on_enable,
            Arc::new(move || clock.load(Ordering::SeqCst)),
            Vec::new(),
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
        self.device_at((1, 0), id, firmware, hardware, declared, states)
            .await;
    }

    /// A device as `device` makes it, whose agent reports protocol version `version`.
    async fn device_at(
        &self,
        version: (u64, u64),
        id: &str,
        firmware: &str,
        hardware: &str,
        declared: &[&str],
        states: Vec<State>,
    ) {
        let report = Report {
            version,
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
            fields: None,
            take: None,
        };
        let mut connection = self.pool.acquire().await.unwrap();
        reports::apply(&mut connection, "default", id, Some(&report), START)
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
                own_flags: false,
                project: None,
            },
            Mapping {
                provider_group: "iof-admins".to_owned(),
                role: Role::Admin,
                groups: None,
                own_flags: false,
                project: None,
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
            self.restore_on_enable,
            Arc::new(move || clock.load(Ordering::SeqCst)),
            Vec::new(),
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
        confirmed_by_condition: false,
    }
}

fn reverted(name: &str, number: u64) -> State {
    State {
        name: name.to_owned(),
        state: FlagState::Reverted,
        waiting_for_restart: false,
        revert_reason: Some(RevertReason::Failure),
        revert_number: Some(number),
        confirmed_by_condition: false,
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

/// "costarring" and "liquid" share their 32-bit FNV-1a hash (IOF-253).
#[tokio::test]
async fn a_flag_whose_identifier_another_has_is_refused_naming_it() {
    let api = Api::new().await;
    api.create_flag("costarring").await;

    let (status, body) = api
        .call(Method::POST, "/v1/flags", Some(json!({"name": "liquid"})))
        .await;

    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        body,
        json!({"error": "the flags \"costarring\" and \"liquid\" have one identifier: choose another name"})
    );
    let flags = api
        .expect(Method::GET, "/v1/flags", None, StatusCode::OK)
        .await;
    assert_eq!(flags["flags"].as_array().unwrap().len(), 1);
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
    let router = api::router(api.pool.clone(), false, Arc::new(|| START), Vec::new());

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
async fn a_setting_other_than_on_off_unset_or_a_percentage_is_refused() {
    let api = Api::new().await;
    api.create_flag("new-radio").await;

    for value in [
        json!("maybe"),
        json!("101%"),
        json!("-1%"),
        json!("5.5%"),
        json!("050%"),
        json!("50"),
        json!(50),
    ] {
        let (status, answer) = api
            .call(
                Method::PUT,
                "/v1/flags/new-radio/settings/all",
                Some(json!({"value": value})),
            )
            .await;

        assert_eq!(status, StatusCode::BAD_REQUEST, "{value}: {answer}");
    }
    let listed = api
        .expect(Method::GET, "/v1/flags", None, StatusCode::OK)
        .await;
    assert_eq!(listed["flags"][0]["settings"]["all_devices"], Value::Null);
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

/// IOF-98: a range's ends are versions of any number of numbers, kept as written, and a
/// device's version is compared with them number by number, a missing number counting as 0.
#[tokio::test]
async fn limits_take_versions_of_any_number_of_numbers() {
    let api = Api::new().await;
    api.create_flag("new-radio").await;
    api.set("/v1/flags/new-radio/settings/all", "on").await;
    let devices = [
        ("below", "38.29.9"),
        ("at", "38.30.0"),
        ("top", "38.40"),
        ("above", "38.40.0.1"),
        ("four", "1.2.3.5"),
        ("rc", "1.2.3.5-rc.1"),
    ];
    for (device, version) in devices {
        api.device_at((2, 1), device, version, "A", &["new-radio"], vec![])
            .await;
    }
    let limits = json!({
        "firmware": [{"min": "38.30", "max": "38.40"}, {"min": "1.2.3.4", "max": "1.2.3.9"}]
    });
    api.expect(
        Method::PUT,
        "/v1/flags/new-radio/limits",
        Some(limits.clone()),
        StatusCode::NO_CONTENT,
    )
    .await;

    let flag = api
        .expect(Method::GET, "/v1/flags/new-radio", None, StatusCode::OK)
        .await;
    assert_eq!(flag["limits"]["firmware"], limits["firmware"]);
    let mut shown = Vec::new();
    for (device, _) in devices {
        shown.push(api.flag_on_device(device, "new-radio").await["resolution"].clone());
    }
    let (on, off) = (json!("on"), json!("outside_firmware_limits"));
    assert_eq!(
        shown,
        [off.clone(), on.clone(), on.clone(), off.clone(), on, off]
    );
}

/// IOF-81, IOF-98: a device whose agent predates [2, 1] is shown off, and counted off, for
/// a flag whose limits it can't be sent, and for a range its firmware version of other than
/// three numbers can't match, as it runs the flag off there; one at [2, 1] is shown on.
#[tokio::test]
async fn an_older_agent_is_shown_off_where_it_runs_a_limited_flag_off() {
    let api = Api::new().await;
    for flag in ["long-end", "short-end"] {
        api.create_flag(flag).await;
        api.set(&format!("/v1/flags/{flag}/settings/all"), "on")
            .await;
    }
    let flags = ["long-end", "short-end"];
    api.device_at((2, 0), "older", "2.0.0", "A", &flags, vec![])
        .await;
    api.device_at((2, 0), "older-dotted", "38.30", "A", &flags, vec![])
        .await;
    api.device_at((2, 1), "newer", "2.0.0", "A", &flags, vec![])
        .await;
    api.device_at((2, 1), "newer-dotted", "38.30", "A", &flags, vec![])
        .await;
    for (flag, min) in [("long-end", "1.2.3.4"), ("short-end", "2.0")] {
        api.expect(
            Method::PUT,
            &format!("/v1/flags/{flag}/limits"),
            Some(json!({"firmware": [{"min": min}]})),
            StatusCode::NO_CONTENT,
        )
        .await;
    }

    let (on, off) = (json!("on"), json!("outside_firmware_limits"));
    for (device, long, short) in [
        ("older", &off, &on),
        ("older-dotted", &off, &off),
        ("newer", &on, &on),
        ("newer-dotted", &on, &on),
    ] {
        for (flag, expected) in [("long-end", long), ("short-end", short)] {
            let shown = api.flag_on_device(device, flag).await;
            assert_eq!(&shown["resolution"], expected, "{device} {flag}");
            assert_eq!(shown["pending"], *expected == on, "{device} {flag}");
        }
    }
    for (flag, on_for) in [("long-end", 2), ("short-end", 3)] {
        let status = api
            .expect(
                Method::GET,
                &format!("/v1/flags/{flag}/status"),
                None,
                StatusCode::OK,
            )
            .await;
        assert_eq!(status["on_for"], on_for, "{flag}");
        let preview = api
            .expect(
                Method::POST,
                &format!("/v1/flags/{flag}/preview"),
                Some(json!({"change": "set", "value": "off"})),
                StatusCode::OK,
            )
            .await;
        assert_eq!(preview["effect"]["turns_off"], on_for, "{flag}");
    }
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
        json!({"firmware": [{"min": "1.0-rc1"}]}),
        json!({"firmware": [{"max": "1..0"}]}),
        json!({"firmware": [{"min": "18446744073709551616"}]}),
        json!({"firmware": [{"min": "38.30", "max": "38.29.9"}]}),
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

    assert_eq!(statuses, [StatusCode::BAD_REQUEST; 8]);
}

// Disable and enable: IOF-34, IOF-70, IOF-71, IOF-72.

/// A flag set on at every level on d1, through the group "lab", then disabled.
async fn disabled_everywhere(api: &Api) {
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
        "/v1/flags/new-radio/disable",
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
}

#[tokio::test]
async fn disabling_turns_a_flag_off_whatever_its_settings_say() {
    let api = Api::new().await;

    disabled_everywhere(&api).await;

    let shown = api.flag_on_device("d1", "new-radio").await;
    assert_eq!(shown["resolution"], "disabled");
    assert_eq!(shown["pending"], true);
}

#[tokio::test]
async fn enabling_a_flag_clears_the_settings_by_default() {
    let api = Api::new().await;
    disabled_everywhere(&api).await;

    api.expect(
        Method::DELETE,
        "/v1/flags/new-radio/disable",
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
async fn enabling_a_flag_keeps_the_limits() {
    let api = Api::new().await;
    disabled_everywhere(&api).await;
    api.expect(
        Method::PUT,
        "/v1/flags/new-radio/limits",
        Some(json!({"hardware": ["B"]})),
        StatusCode::NO_CONTENT,
    )
    .await;

    api.expect(
        Method::DELETE,
        "/v1/flags/new-radio/disable",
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
async fn enabling_a_flag_with_restore_on_enable_keeps_the_settings() {
    let api = Api::with_restore_on_enable(true).await;
    disabled_everywhere(&api).await;

    api.expect(
        Method::DELETE,
        "/v1/flags/new-radio/disable",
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
async fn enabling_a_flag_that_is_not_disabled_is_refused_and_keeps_its_settings() {
    let api = Api::new().await;
    api.create_flag("new-radio").await;
    api.set("/v1/flags/new-radio/settings/all", "on").await;
    api.device("d1", "1.0.0", "A", &["new-radio"], vec![]).await;

    let (status, body) = api
        .call(Method::DELETE, "/v1/flags/new-radio/disable", None)
        .await;

    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        body,
        json!({"error": "the flag \"new-radio\" is not disabled"})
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
async fn a_flag_its_condition_confirmed_is_shown_beside_one_the_firmware_did() {
    let api = Api::new().await;
    api.create_flag("by-firmware").await;
    api.create_flag("soaked").await;
    let soaked = State {
        confirmed_by_condition: true,
        ..state("soaked", FlagState::Confirmed)
    };
    api.device(
        "d1",
        "1.0.0",
        "A",
        &["by-firmware", "soaked"],
        vec![state("by-firmware", FlagState::Confirmed), soaked],
    )
    .await;

    let shown = api
        .expect(Method::GET, "/v1/devices/d1", None, StatusCode::OK)
        .await;
    let by: Vec<_> = shown["flags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|flag| {
            (
                flag["name"].clone(),
                flag["state"].clone(),
                flag["confirmed_by_condition"].clone(),
            )
        })
        .collect();
    assert_eq!(
        by,
        [
            (json!("by-firmware"), json!("confirmed"), json!(false)),
            (json!("soaked"), json!("confirmed"), json!(true)),
        ]
    );
}

#[tokio::test]
async fn only_a_confirmed_flag_is_shown_as_confirmed_by_its_condition() {
    let api = Api::new().await;
    api.create_flag("soaked").await;
    api.device("d1", "1.0.0", "A", &["soaked"], vec![]).await;
    let mut shown = Vec::new();
    // Changes only, so that each report updates the flag the one before left.
    for (sequence, reported, by_condition) in [
        (2, FlagState::OnTrial, true),
        (3, FlagState::Confirmed, true),
        // After a firmware update, the firmware itself confirmed it.
        (4, FlagState::Confirmed, false),
    ] {
        let flag = State {
            confirmed_by_condition: by_condition,
            ..state("soaked", reported)
        };
        let report = Report {
            version: (1, 0),
            device_id: "d1".to_owned(),
            sequence,
            held_set: None,
            full: None,
            states: vec![flag],
            refusal: None,
            key_ids: None,
            fields: None,
            take: None,
        };
        let mut connection = api.pool.acquire().await.unwrap();
        reports::apply(&mut connection, "default", "d1", Some(&report), START)
            .await
            .unwrap();
        drop(connection);
        let flag = api.flag_on_device("d1", "soaked").await;
        shown.push(flag["confirmed_by_condition"].clone());
    }

    assert_eq!(shown, [json!(false), json!(true), json!(false)]);
}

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
                 "confirmed_by_condition": false, "waiting_for_restart": false, "revert_reason": null, "revert_number": null,
                 "retry": null, "pending": true},
                {"name": "new-radio", "resolution": "on", "level": "all_devices",
                 "state": "confirmed", "confirmed_by_condition": false,
                 "waiting_for_restart": false, "revert_reason": null, "revert_number": null,
                 "retry": null, "pending": false},
                {"name": "unused", "resolution": "unsupported", "level": null, "state": null,
                 "confirmed_by_condition": false, "waiting_for_restart": false, "revert_reason": null, "revert_number": null,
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
            "/v1/flags/new-radio/disable",
            None,
            json!({"action": "disable_flag", "detail": {"flag": "new-radio"}}),
        ),
        (
            "alice",
            Method::DELETE,
            "/v1/flags/new-radio/disable",
            None,
            json!({"action": "enable_flag", "detail": {"flag": "new-radio", "settings_kept": false, "settings_cleared": 2}}),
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
            json!({"action": "delete_device", "detail": {"device": "d1"}}),
        ),
        (
            "alice",
            Method::DELETE,
            "/v1/flags/new-radio",
            None,
            json!({"action": "delete_flag", "detail": {"flag": "new-radio", "forced": false, "devices": 0}}),
        ),
        (
            "alice",
            Method::POST,
            "/v1/keys",
            Some(json!({"name": "gateway", "kind": "connector"})),
            json!({"action": "create_key", "detail": {"id": 3, "name": "gateway", "kind": "connector", "role": null, "groups": null, "own_flags": false}}),
        ),
        (
            "bob",
            Method::DELETE,
            "/v1/keys/3",
            None,
            json!({"action": "revoke_key", "detail": {"id": 3, "name": "gateway"}}),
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
    api.call(Method::DELETE, "/v1/flags/new-radio/disable", None)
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
            .replace("{id}", "1")
            .replace("{kind}", "key")
            .replace("{on}", "device")
            .replace("{action}", "start")
            .replace("{plugin}", "new-radio")
            .replace("{attachment}", "start");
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
            "GET /v1/decision-hooks",
            "POST /v1/decision-hooks",
            "DELETE /v1/decision-hooks/1",
            "PUT /v1/decision-hooks/1",
            "GET /v1/devices",
            "DELETE /v1/devices/1",
            "GET /v1/devices/1",
            "PUT /v1/devices/1/fields",
            "POST /v1/devices/1/report-requests",
            "GET /v1/export",
            "GET /v1/fields",
            "POST /v1/fields",
            "DELETE /v1/fields/device/new-radio",
            "PUT /v1/fields/device/new-radio/choices",
            "PUT /v1/fields/device/new-radio/makes-groups",
            "POST /v1/flag-batches",
            "POST /v1/flag-limits/narrowing",
            "POST /v1/flag-limits/narrowing/preview",
            "POST /v1/flag-settings",
            "POST /v1/flag-settings/preview",
            "GET /v1/flag-template-requirement",
            "PUT /v1/flag-template-requirement",
            "GET /v1/flag-templates",
            "POST /v1/flag-templates",
            "DELETE /v1/flag-templates/new-radio",
            "GET /v1/flag-templates/new-radio",
            "PUT /v1/flag-templates/new-radio",
            "DELETE /v1/flag-templates/new-radio/attachments/new-radio/start",
            "PUT /v1/flag-templates/new-radio/attachments/new-radio/start",
            "POST /v1/flag-templates/new-radio/preview",
            "GET /v1/flags",
            "POST /v1/flags",
            "DELETE /v1/flags/new-radio",
            "GET /v1/flags/new-radio",
            "DELETE /v1/flags/new-radio/attachments/new-radio/start",
            "PUT /v1/flags/new-radio/attachments/new-radio/start",
            "DELETE /v1/flags/new-radio/disable",
            "PUT /v1/flags/new-radio/disable",
            "PUT /v1/flags/new-radio/fields",
            "DELETE /v1/flags/new-radio/freeze",
            "PUT /v1/flags/new-radio/freeze",
            "PUT /v1/flags/new-radio/limits",
            "DELETE /v1/flags/new-radio/owners/key/1",
            "PUT /v1/flags/new-radio/owners/key/1",
            "POST /v1/flags/new-radio/preview",
            "POST /v1/flags/new-radio/retries",
            "GET /v1/flags/new-radio/reverts",
            "PUT /v1/flags/new-radio/settings/all",
            "PUT /v1/flags/new-radio/settings/devices/d1",
            "PUT /v1/flags/new-radio/settings/groups/lab",
            "PUT /v1/flags/new-radio/state",
            "GET /v1/flags/new-radio/status",
            "GET /v1/groups",
            "POST /v1/groups",
            "DELETE /v1/groups/lab",
            "GET /v1/groups/lab/devices",
            "PATCH /v1/groups/lab/devices",
            "PUT /v1/groups/lab/devices",
            "PUT /v1/groups/lab/match",
            "GET /v1/guides",
            "GET /v1/guides/new-radio",
            "POST /v1/import",
            "POST /v1/import/preview",
            "POST /v1/import/preview/counts",
            "GET /v1/install/change-log",
            "GET /v1/keys",
            "POST /v1/keys",
            "DELETE /v1/keys/1",
            "PUT /v1/keys/1/access",
            "GET /v1/openapi.json",
            "GET /v1/people",
            "PUT /v1/people/1/access",
            "PUT /v1/people/1/install-admin",
            "GET /v1/plugin-actions",
            "GET /v1/plugin-attachments",
            "GET /v1/plugin-guides/new-radio",
            "GET /v1/plugins",
            "POST /v1/plugins",
            "DELETE /v1/plugins/new-radio",
            "GET /v1/plugins/new-radio",
            "POST /v1/plugins/new-radio/actions/start",
            "PUT /v1/plugins/new-radio/enabled",
            "PUT /v1/plugins/new-radio/grant",
            "PUT /v1/plugins/new-radio/limits",
            "PUT /v1/plugins/new-radio/settings",
            "POST /v1/plugins/new-radio/upgrade",
            "GET /v1/project",
            "GET /v1/projects",
            "POST /v1/projects",
            "PUT /v1/projects/new-radio/name",
            "GET /v1/publishers",
            "POST /v1/publishers",
            "DELETE /v1/publishers/new-radio",
            "GET /v1/roles",
            "POST /v1/roles",
            "DELETE /v1/roles/new-radio",
            "PUT /v1/roles/new-radio",
            "GET /v1/stale-flags",
            "GET /v1/standing-exclusions",
            "DELETE /v1/standing-exclusions/lab",
            "PUT /v1/standing-exclusions/lab",
            "POST /v1/standing-exclusions/lab/preview",
            "GET /v1/teams",
            "POST /v1/teams",
            "DELETE /v1/teams/1",
            "PUT /v1/teams/1",
            "PUT /v1/teams/1/members",
            "GET /v1/webhooks",
            "POST /v1/webhooks",
            "DELETE /v1/webhooks/1",
            "PUT /v1/webhooks/1",
            "GET /v1/webhooks/1/deliveries",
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
        // IoF's own guides are read with no key: tests/guides.rs.
        if operation.starts_with("GET /v1/guides") {
            continue;
        }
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

/// The Rust files under `directory`, at any depth.
fn sources(directory: std::path::PathBuf) -> Vec<std::path::PathBuf> {
    let mut found = vec![directory];
    let mut files = Vec::new();
    while let Some(path) = found.pop() {
        if path.is_dir() {
            let held = std::fs::read_dir(path).unwrap();
            found.extend(held.map(|entry| entry.unwrap().path()));
        } else if path.extension().is_some_and(|kind| kind == "rs") {
            files.push(path);
        }
    }
    files
}

/// The web UI's tests take the routes that change something from the document (`tests/ui`),
/// so it must leave none out: neither a path the API's source routes, nor a method one of its
/// paths answers.
#[tokio::test]
async fn the_openapi_document_leaves_out_no_route_that_changes_something() {
    let document: Value = serde_json::from_str(api::OPENAPI).unwrap();
    let paths = document["paths"].as_object().unwrap();
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = sources(source.join("api"));
    files.push(source.join("api.rs"));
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

    let api = Api::new().await;
    let router = api::router(api.pool.clone(), false, Arc::new(|| START), Vec::new());
    for (path, item) in paths {
        for method in [Method::POST, Method::PUT, Method::PATCH, Method::DELETE] {
            if item.get(method.as_str().to_lowercase()).is_some() {
                continue;
            }
            let request = Request::builder()
                .method(method.clone())
                .uri(path.replace(['{', '}'], ""))
                .header(header::AUTHORIZATION, format!("Bearer {}", api.alice))
                .body(Body::empty())
                .unwrap();
            let status = router.clone().oneshot(request).await.unwrap().status();
            assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "{method} {path}");
        }
    }
}

/// The web UI has words for each action the document names, so it must name every one the
/// source logs.
#[test]
fn the_openapi_document_names_every_action_the_change_logs_hold() {
    let document: Value = serde_json::from_str(api::OPENAPI).unwrap();
    let named: BTreeSet<&str> =
        document["components"]["schemas"]["LogEntry"]["properties"]["action"]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .map(|action| action.as_str().unwrap())
            .collect();
    let files = sources(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"));
    let mut logged = BTreeSet::new();
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        // The first text a call that logs is given, the entries `log_hooks` makes, and the
        // import's, which has a name of its own.
        for call in [".log(", "log_install(", "(project, ", "LOGGED: &str = "] {
            for given in text.split(call).skip(1) {
                let mut quoted = given.split(';').next().unwrap().split('"');
                let before = quoted.next().unwrap_or_default();
                let action = quoted.next().unwrap_or_default();
                // A closure's body is no argument, and a detail's member has a colon after it.
                let is_argument = !before.contains('{')
                    && quoted
                        .next()
                        .is_some_and(|after| after.is_empty() || after.starts_with(','));
                if is_argument && action.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
                    logged.insert(action.to_owned());
                }
            }
        }
    }

    let logged: BTreeSet<&str> = logged.iter().map(String::as_str).collect();
    assert_eq!(logged, named);
}

/// The operations and the change log's entries are named with the verbs of the web UI
/// design's "One set of verbs" (IOF-406): what a list holds is added and removed, a thing with
/// a page of its own is created, edited and deleted, and no name starts with a verb the list
/// replaces.
#[test]
fn the_openapi_document_names_nothing_with_a_replaced_verb() {
    let document: Value = serde_json::from_str(api::OPENAPI).unwrap();
    let operations: Vec<&str> = document["paths"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|methods| methods.as_object().unwrap().values())
        .filter_map(|operation| operation["operationId"].as_str())
        .collect();
    let actions: Vec<&str> = document["components"]["schemas"]["LogEntry"]["properties"]["action"]
        ["enum"]
        .as_array()
        .unwrap()
        .iter()
        .map(|action| action.as_str().unwrap())
        .collect();
    for old in [
        "removeDevice",
        "removeGroup",
        "removePlugin",
        "changeGroupDevices",
        "setFlagTemplate",
        "setRole",
        "updateDecisionHook",
        "updatePlugin",
        "updateTeam",
        "updateWebhook",
    ] {
        assert!(!operations.contains(&old), "{old}");
    }
    for old in [
        "remove_device",
        "remove_group",
        "remove_plugin",
        "update_plugin",
        "update_team",
        "set_webhook",
        "set_decision_hook",
        "set_role",
        "set_flag_template",
    ] {
        assert!(!actions.contains(&old), "{old}");
    }
    for operation in &operations {
        for verb in ["new", "update", "start"] {
            assert!(!operation.starts_with(verb), "{operation}");
        }
    }
    for action in &actions {
        for verb in ["new_", "update_", "start_", "change_"] {
            assert!(!action.starts_with(verb), "{action}");
        }
    }
    assert!(
        !document["paths"]
            .as_object()
            .unwrap()
            .contains_key("/v1/plugins/{name}/update")
    );
}

// Roles and group scope: IOF-233, IOF-120, IOF-158 to IOF-162. See "Each route" in
// design/roles.md.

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
/// to "lab"; a key "target", a viewer limited to "lab"; a custom role "spare" with no
/// permissions; a team 1, "radio"; and a device field "spare". Returns the tokens by caller letter, and the
/// target's ID.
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
    api.expect(
        Method::POST,
        "/v1/roles",
        Some(json!({"name": "spare", "permissions": []})),
        StatusCode::CREATED,
    )
    .await;
    api.expect(
        Method::POST,
        "/v1/teams",
        Some(json!({"name": "radio"})),
        StatusCode::CREATED,
    )
    .await;
    api.expect(
        Method::POST,
        "/v1/webhooks",
        Some(json!({"url": "https://hooks.example.net", "events": ["flag.disabled"]})),
        StatusCode::CREATED,
    )
    .await;
    api.expect(
        Method::POST,
        "/v1/fields",
        Some(json!({"on": "device", "name": "spare"})),
        StatusCode::CREATED,
    )
    .await;
    api.expect(
        Method::POST,
        "/v1/flag-templates",
        Some(json!({"name": "spare"})),
        StatusCode::CREATED,
    )
    .await;
    (api, tokens, target["id"].as_i64().unwrap())
}

/// A decision hook at `url`.
fn decision_hook(url: &str) -> Value {
    json!({"url": url, "timeout_ms": 1000, "on_no_answer": "deny"})
}

/// What the row undoes, or previews undoing, and so must have been done to the flag first.
fn undoes(method: &Method, path: &str, body: &Option<Value>) -> Option<&'static str> {
    let undone = |change: &str, route: &'static str| {
        let is = (*method == Method::DELETE && path == route)
            || body.as_ref().is_some_and(|body| body["change"] == change);
        is.then_some(route)
    };
    undone("enable", "/v1/flags/new-radio/disable")
        .or_else(|| undone("unfreeze", "/v1/flags/new-radio/freeze"))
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
        (Method::GET, "/v1/guides", "/v1/guides", None, "VOAvoa"),
        (
            Method::GET,
            "/v1/guides/{name}",
            "/v1/guides/firmware",
            None,
            "VOAvoa",
        ),
        (
            Method::GET,
            "/v1/plugin-guides/{plugin}",
            "/v1/plugin-guides/p",
            None,
            "VOAvoa",
        ),
        (Method::GET, "/v1/export", "/v1/export", None, "VOA"),
        (
            Method::POST,
            "/v1/import",
            "/v1/import",
            Some(json!({"version": 1, "groups": [{"name": "imported"}]})),
            "OA",
        ),
        (
            Method::POST,
            "/v1/import/preview",
            "/v1/import/preview",
            Some(json!({"version": 1, "groups": [{"name": "imported"}]})),
            "OA",
        ),
        (
            Method::POST,
            "/v1/import/preview/counts",
            "/v1/import/preview/counts",
            Some(json!({"version": 1, "groups": [{"name": "imported"}]})),
            "OA",
        ),
        (Method::GET, "/v1/project", "/v1/project", None, "VOAvoa"),
        // No caller here is an install admin.
        (Method::GET, "/v1/projects", "/v1/projects", None, "VOAvoa"),
        (
            Method::POST,
            "/v1/projects",
            "/v1/projects",
            Some(json!({"name": "other"})),
            "",
        ),
        (
            Method::PUT,
            "/v1/projects/{name}/name",
            "/v1/projects/default/name",
            Some(json!({"name": "other"})),
            "",
        ),
        (
            Method::GET,
            "/v1/install/change-log",
            "/v1/install/change-log",
            None,
            "",
        ),
        (
            Method::PUT,
            "/v1/people/{id}/install-admin",
            "/v1/people/1/install-admin",
            Some(json!({"install_admin": true})),
            "",
        ),
        (
            Method::GET,
            "/v1/plugin-actions",
            "/v1/plugin-actions",
            None,
            "VOAvoa",
        ),
        (
            Method::GET,
            "/v1/plugin-attachments",
            "/v1/plugin-attachments",
            None,
            "VOAvoa",
        ),
        (Method::GET, "/v1/plugins", "/v1/plugins", None, ""),
        (
            Method::POST,
            "/v1/plugins",
            "/v1/plugins",
            Some(json!({"name": "p", "component": "", "memory_bytes": 1, "call_timeout_ms": 1})),
            "",
        ),
        (Method::GET, "/v1/plugins/{name}", "/v1/plugins/p", None, ""),
        (
            Method::DELETE,
            "/v1/plugins/{name}",
            "/v1/plugins/p",
            None,
            "",
        ),
        (
            Method::POST,
            "/v1/plugins/{name}/actions/{action}",
            "/v1/plugins/p/actions/start",
            Some(json!({})),
            "",
        ),
        (
            Method::POST,
            "/v1/plugins/{name}/upgrade",
            "/v1/plugins/p/upgrade",
            Some(json!({})),
            "",
        ),
        (
            Method::PUT,
            "/v1/plugins/{name}/enabled",
            "/v1/plugins/p/enabled",
            Some(json!({"enabled": true})),
            "",
        ),
        (
            Method::PUT,
            "/v1/plugins/{name}/grant",
            "/v1/plugins/p/grant",
            Some(json!({})),
            "",
        ),
        (
            Method::PUT,
            "/v1/plugins/{name}/limits",
            "/v1/plugins/p/limits",
            Some(json!({"memory_bytes": 1, "call_timeout_ms": 1})),
            "",
        ),
        (
            Method::PUT,
            "/v1/plugins/{name}/settings",
            "/v1/plugins/p/settings",
            Some(json!({"settings": {}})),
            "",
        ),
        (Method::GET, "/v1/publishers", "/v1/publishers", None, ""),
        (
            Method::POST,
            "/v1/publishers",
            "/v1/publishers",
            Some(json!({"name": "p", "key": "k", "fingerprint": "f"})),
            "",
        ),
        (
            Method::DELETE,
            "/v1/publishers/{name}",
            "/v1/publishers/p",
            None,
            "",
        ),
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
            Method::POST,
            "/v1/flag-batches",
            "/v1/flag-batches",
            Some(json!({"flags": [{"name": "batched"}]})),
            "OAoa",
        ),
        (
            Method::GET,
            "/v1/flags/{name}",
            "/v1/flags/new-radio",
            None,
            "VOAvoa",
        ),
        (
            Method::GET,
            "/v1/flags/{name}/status",
            "/v1/flags/new-radio/status",
            None,
            "VOAvoa",
        ),
        (
            Method::GET,
            "/v1/flags/{name}/reverts",
            "/v1/flags/new-radio/reverts",
            None,
            "VOAvoa",
        ),
        (
            Method::DELETE,
            "/v1/flags/{name}",
            "/v1/flags/new-radio?force=true",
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
            Method::POST,
            "/v1/flag-limits/narrowing/preview",
            "/v1/flag-limits/narrowing/preview",
            Some(json!({"flags": {"names": ["new-radio"]}, "limits": {"hardware": ["A"]}})),
            "OA",
        ),
        (
            Method::POST,
            "/v1/flag-limits/narrowing",
            "/v1/flag-limits/narrowing",
            Some(json!({"flags": {"names": ["new-radio"]}, "limits": {"hardware": ["A"]}})),
            "OA",
        ),
        (
            Method::POST,
            "/v1/flag-settings/preview",
            "/v1/flag-settings/preview",
            Some(json!({"flags": {"names": ["new-radio"]}, "group": "lab", "value": "on"})),
            "OAoa",
        ),
        (
            Method::POST,
            "/v1/flag-settings/preview",
            "/v1/flag-settings/preview",
            Some(json!({"flags": {"names": ["new-radio"]}, "value": "on"})),
            "OA",
        ),
        (
            Method::POST,
            "/v1/flag-settings",
            "/v1/flag-settings",
            Some(json!({"flags": {"names": ["new-radio"]}, "group": "lab", "value": "on"})),
            "OAoa",
        ),
        (
            Method::POST,
            "/v1/flag-settings",
            "/v1/flag-settings",
            Some(json!({"flags": {"names": ["new-radio"]}, "group": "beta", "value": "on"})),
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
            "/v1/flags/{name}/disable",
            "/v1/flags/new-radio/disable",
            None,
            "OA",
        ),
        (
            Method::DELETE,
            "/v1/flags/{name}/disable",
            "/v1/flags/new-radio/disable",
            None,
            "OA",
        ),
        (
            Method::PUT,
            "/v1/flags/{name}/freeze",
            "/v1/flags/new-radio/freeze",
            None,
            "OA",
        ),
        (
            Method::DELETE,
            "/v1/flags/{name}/freeze",
            "/v1/flags/new-radio/freeze",
            None,
            "OA",
        ),
        (
            Method::PUT,
            "/v1/flags/{name}/state",
            "/v1/flags/new-radio/state",
            Some(json!({"state": "dropped"})),
            "OA",
        ),
        (
            Method::POST,
            "/v1/flags/{name}/preview",
            "/v1/flags/new-radio/preview",
            Some(json!({"change": "set", "value": "on"})),
            "OA",
        ),
        (
            Method::POST,
            "/v1/flags/{name}/preview",
            "/v1/flags/new-radio/preview",
            Some(json!({"change": "set", "value": "on", "group": "lab"})),
            "OAoa",
        ),
        (
            Method::POST,
            "/v1/flags/{name}/preview",
            "/v1/flags/new-radio/preview",
            Some(json!({"change": "set", "value": "on", "group": "beta"})),
            "OA",
        ),
        (
            Method::POST,
            "/v1/flags/{name}/preview",
            "/v1/flags/new-radio/preview",
            Some(json!({"change": "set", "value": "on", "device": "d1"})),
            "OAoa",
        ),
        (
            Method::POST,
            "/v1/flags/{name}/preview",
            "/v1/flags/new-radio/preview",
            Some(json!({"change": "set", "value": "on", "device": "d2"})),
            "OA",
        ),
        (
            Method::POST,
            "/v1/flags/{name}/preview",
            "/v1/flags/new-radio/preview",
            Some(json!({"change": "disable"})),
            "OA",
        ),
        (
            Method::POST,
            "/v1/flags/{name}/preview",
            "/v1/flags/new-radio/preview",
            Some(json!({"change": "enable"})),
            "OA",
        ),
        (
            Method::POST,
            "/v1/flags/{name}/preview",
            "/v1/flags/new-radio/preview",
            Some(json!({"change": "freeze"})),
            "OA",
        ),
        (
            Method::POST,
            "/v1/flags/{name}/preview",
            "/v1/flags/new-radio/preview",
            Some(json!({"change": "unfreeze"})),
            "OA",
        ),
        (
            Method::POST,
            "/v1/flags/{name}/preview",
            "/v1/flags/new-radio/preview",
            Some(json!({"change": "limits", "hardware": ["A"]})),
            "OA",
        ),
        (
            Method::POST,
            "/v1/flags/{name}/preview",
            "/v1/flags/new-radio/preview",
            Some(json!({"change": "retry"})),
            "OAoa",
        ),
        (
            Method::POST,
            "/v1/flags/{name}/preview",
            "/v1/flags/new-radio/preview",
            Some(json!({"change": "retry", "device": "d1"})),
            "OAoa",
        ),
        (
            Method::POST,
            "/v1/flags/{name}/preview",
            "/v1/flags/new-radio/preview",
            Some(json!({"change": "retry", "device": "d2"})),
            "OA",
        ),
        (
            Method::POST,
            "/v1/flags/{name}/preview",
            "/v1/flags/new-radio/preview",
            Some(json!({"change": "close", "outcome": "dropped"})),
            "OA",
        ),
        (
            Method::POST,
            "/v1/flags/{name}/preview",
            "/v1/flags/new-radio/preview",
            Some(json!({"change": "delete", "force": true})),
            "OA",
        ),
        (
            Method::GET,
            "/v1/stale-flags",
            "/v1/stale-flags",
            None,
            "VOAvoa",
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
        // Nothing names "beta": "lab" has keys limited to it.
        (
            Method::DELETE,
            "/v1/groups/{group}",
            "/v1/groups/beta",
            None,
            "OA",
        ),
        (
            Method::PUT,
            "/v1/groups/{group}/devices",
            "/v1/groups/lab/devices",
            Some(json!({"devices": ["d1"]})),
            "OA",
        ),
        (
            Method::PATCH,
            "/v1/groups/{group}/devices",
            "/v1/groups/lab/devices",
            Some(json!({"add": ["d1"]})),
            "OA",
        ),
        (
            Method::GET,
            "/v1/groups/{group}/devices",
            "/v1/groups/lab/devices",
            None,
            "VOAvoa",
        ),
        (
            Method::GET,
            "/v1/groups/{group}/devices",
            "/v1/groups/beta/devices",
            None,
            "VOA",
        ),
        (Method::GET, "/v1/roles", "/v1/roles", None, "VOAvoa"),
        (
            Method::POST,
            "/v1/roles",
            "/v1/roles",
            Some(json!({"name": "new", "permissions": []})),
            "A",
        ),
        (
            Method::PUT,
            "/v1/roles/{name}",
            "/v1/roles/spare",
            Some(json!({"permissions": []})),
            "A",
        ),
        (
            Method::DELETE,
            "/v1/roles/{name}",
            "/v1/roles/spare",
            None,
            "A",
        ),
        (
            Method::PUT,
            "/v1/flags/{name}/owners/{kind}/{id}",
            "/v1/flags/new-radio/owners/team/1",
            None,
            "OA",
        ),
        (
            Method::DELETE,
            "/v1/flags/{name}/owners/{kind}/{id}",
            "/v1/flags/new-radio/owners/key/1",
            None,
            "OA",
        ),
        (Method::GET, "/v1/teams", "/v1/teams", None, "VOAvoa"),
        (
            Method::POST,
            "/v1/teams",
            "/v1/teams",
            Some(json!({"name": "new"})),
            "A",
        ),
        (
            Method::PUT,
            "/v1/teams/{id}",
            "/v1/teams/1",
            Some(json!({"name": "renamed"})),
            "A",
        ),
        (Method::DELETE, "/v1/teams/{id}", "/v1/teams/1", None, "A"),
        (
            Method::PUT,
            "/v1/teams/{id}/members",
            "/v1/teams/1/members",
            Some(json!({"members": []})),
            "A",
        ),
        (
            Method::GET,
            "/v1/decision-hooks",
            "/v1/decision-hooks",
            None,
            "A",
        ),
        (
            Method::POST,
            "/v1/decision-hooks",
            "/v1/decision-hooks",
            Some(decision_hook("https://decide.example.net/new")),
            "A",
        ),
        (
            Method::PUT,
            "/v1/decision-hooks/{id}",
            "/v1/decision-hooks/1",
            Some(decision_hook("https://decide.example.net")),
            "A",
        ),
        (
            Method::DELETE,
            "/v1/decision-hooks/{id}",
            "/v1/decision-hooks/1",
            None,
            "A",
        ),
        (Method::GET, "/v1/webhooks", "/v1/webhooks", None, "A"),
        (
            Method::POST,
            "/v1/webhooks",
            "/v1/webhooks",
            Some(json!({"url": "https://hooks.example.net/new", "events": ["flag.disabled"]})),
            "A",
        ),
        (
            Method::PUT,
            "/v1/webhooks/{id}",
            "/v1/webhooks/1",
            Some(json!({"url": "https://hooks.example.net", "events": ["flag.disabled"]})),
            "A",
        ),
        (
            Method::DELETE,
            "/v1/webhooks/{id}",
            "/v1/webhooks/1",
            None,
            "A",
        ),
        (
            Method::GET,
            "/v1/webhooks/{id}/deliveries",
            "/v1/webhooks/1/deliveries",
            None,
            "A",
        ),
        // Fields: no caller limited to groups changes one or reads the definitions.
        (Method::GET, "/v1/fields", "/v1/fields", None, "VOA"),
        (
            Method::POST,
            "/v1/fields",
            "/v1/fields",
            Some(json!({"on": "flag", "name": "ticket"})),
            "A",
        ),
        (
            Method::DELETE,
            "/v1/fields/{on}/{name}",
            "/v1/fields/device/spare",
            None,
            "A",
        ),
        (
            Method::PUT,
            "/v1/fields/{on}/{name}/makes-groups",
            "/v1/fields/device/spare/makes-groups",
            Some(json!({"makes_groups": false})),
            "A",
        ),
        (
            Method::PUT,
            "/v1/fields/{on}/{name}/choices",
            "/v1/fields/device/spare/choices",
            Some(json!({"choices": []})),
            "A",
        ),
        (
            Method::PUT,
            "/v1/devices/{id}/fields",
            "/v1/devices/d1/fields",
            Some(json!({"fields": {}})),
            "OA",
        ),
        (
            Method::PUT,
            "/v1/devices/{id}/fields",
            "/v1/devices/d2/fields",
            Some(json!({"fields": {}})),
            "OA",
        ),
        (
            Method::PUT,
            "/v1/flags/{name}/fields",
            "/v1/flags/new-radio/fields",
            Some(json!({"fields": {}})),
            "OA",
        ),
        (
            Method::PUT,
            "/v1/flags/{name}/attachments/{plugin}/{attachment}",
            "/v1/flags/new-radio/attachments/watch/note",
            Some(json!({})),
            "OA",
        ),
        (
            Method::DELETE,
            "/v1/flags/{name}/attachments/{plugin}/{attachment}",
            "/v1/flags/new-radio/attachments/watch/note",
            None,
            "OA",
        ),
        (
            Method::PUT,
            "/v1/flag-templates/{name}/attachments/{plugin}/{attachment}",
            "/v1/flag-templates/radio/attachments/watch/note",
            Some(json!({})),
            "A",
        ),
        (
            Method::DELETE,
            "/v1/flag-templates/{name}/attachments/{plugin}/{attachment}",
            "/v1/flag-templates/radio/attachments/watch/note",
            None,
            "A",
        ),
        (
            Method::PUT,
            "/v1/groups/{group}/match",
            "/v1/groups/lab/match",
            Some(json!({"match": {}})),
            "OA",
        ),
        (
            Method::GET,
            "/v1/flag-template-requirement",
            "/v1/flag-template-requirement",
            None,
            "VOAvoa",
        ),
        (
            Method::GET,
            "/v1/standing-exclusions",
            "/v1/standing-exclusions",
            None,
            "VOAvoa",
        ),
        (
            Method::PUT,
            "/v1/standing-exclusions/{group}",
            "/v1/standing-exclusions/beta",
            Some(json!({"why": "held off"})),
            "A",
        ),
        (
            Method::DELETE,
            "/v1/standing-exclusions/{group}",
            "/v1/standing-exclusions/beta",
            None,
            "A",
        ),
        (
            Method::POST,
            "/v1/standing-exclusions/{group}/preview",
            "/v1/standing-exclusions/beta/preview",
            Some(json!({"change": "remove"})),
            "A",
        ),
        (
            Method::PUT,
            "/v1/flag-template-requirement",
            "/v1/flag-template-requirement",
            Some(json!({"required": false})),
            "A",
        ),
        (
            Method::GET,
            "/v1/flag-templates",
            "/v1/flag-templates",
            None,
            "VOAvoa",
        ),
        (
            Method::GET,
            "/v1/flag-templates/{name}",
            "/v1/flag-templates/spare",
            None,
            "VOAvoa",
        ),
        (
            Method::POST,
            "/v1/flag-templates",
            "/v1/flag-templates",
            Some(json!({"name": "new"})),
            "A",
        ),
        (
            Method::PUT,
            "/v1/flag-templates/{name}",
            "/v1/flag-templates/spare",
            Some(json!({})),
            "A",
        ),
        (
            Method::POST,
            "/v1/flag-templates/{name}/preview",
            "/v1/flag-templates/spare/preview",
            Some(json!({"flag": "previewed"})),
            "OAoa",
        ),
        (
            Method::DELETE,
            "/v1/flag-templates/{name}",
            "/v1/flag-templates/spare",
            None,
            "A",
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

impl Api {
    /// Registers the hook that a row of the role table changes or removes. Only for those
    /// rows, or the hook would be asked about the other rows' changes.
    async fn hook_to_change(&self, path: &str) {
        // A removal, and its preview, need the exclusion there first.
        if path.starts_with("/v1/standing-exclusions/") {
            let exclusion = Some(json!({"why": "held off"}));
            let path = "/v1/standing-exclusions/beta";
            self.expect(Method::PUT, path, exclusion, StatusCode::CREATED)
                .await;
        }
        if path.starts_with("/v1/decision-hooks/") {
            let registered = Some(decision_hook("https://decide.example.net"));
            self.expect(
                Method::POST,
                "/v1/decision-hooks",
                registered,
                StatusCode::CREATED,
            )
            .await;
        }
    }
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
    for (method, route, path, body, allows) in role_table() {
        // What an action needs is what the plugin says it needs: tests/plugins.rs. Whose
        // plugins' guides a caller reads: tests/guides.rs.
        // Who sets an attachment: tests/attachments.rs.
        if route.contains("/actions/")
            || route.contains("/attachments/")
            || route.starts_with("/v1/plugin-guides/")
        {
            continue;
        }
        for (letter, caller) in CALLERS {
            // Each call gets its own copy, so an allowed change can't spoil the next call.
            let api = fixture.copy().await;
            if let Some(done) = undoes(&method, path, &body) {
                let (status, answer) = api.call(Method::PUT, done, None).await;
                assert!(status.is_success(), "{answer}");
            }
            api.hook_to_change(path).await;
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
            "this needs the permission keys.manage, and the key \"operator\" has the role \"operator\"",
        ),
        (
            'V',
            Method::PUT,
            "/v1/flags/new-radio/disable".to_owned(),
            None,
            "this needs the permission flags.disable, and the key \"viewer\" has the role \"viewer\"",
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
            "own_flags": false,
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
    sqlx::query("UPDATE api_keys SET role = NULL WHERE id = $1")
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
            json!({"error": "this needs the permission devices.read, and the key \"old\" has no role: an admin gives it one"})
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
            "an operator key needs a role: viewer, operator, admin or a custom one",
        ),
        (
            json!({"name": "k", "kind": "operator", "groups": ["lab"]}),
            StatusCode::BAD_REQUEST,
            "an operator key needs a role: viewer, operator, admin or a custom one",
        ),
        (
            json!({"name": "k", "kind": "connector", "role": "viewer"}),
            StatusCode::BAD_REQUEST,
            "a connector key has no role and no limits: it reaches only the check-in call",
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
            json!({"error": "a connector key has no role and no limits: it reaches only the check-in call"})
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
            "detail": {"id": target, "name": "target", "role": "operator", "groups": ["beta", "lab"], "own_flags": false},
        })
    );
}

// The reads the web UI shows (IOF-59): flags and groups.

#[tokio::test]
async fn the_flag_list_shows_each_flags_disable_limits_and_settings() {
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
        "/v1/flags/dark-mode/disable",
        None,
        StatusCode::NO_CONTENT,
    )
    .await;

    let listed = api
        .expect(Method::GET, "/v1/flags", None, StatusCode::OK)
        .await;
    let log = api.get("/v1/change-log?sort=-id").await;

    assert_eq!(
        listed,
        json!({"flags": [
            {
                "name": "dark-mode",
                "owners": [{"kind": "key", "id": 1, "name": "alice"}],
                "owned": true,
                "description": "",
                "created_at": START,
                "state": "active",
                "state_since": START,
                "disabled": {"by": "alice", "at": START},
                "frozen": null,
                "limits": {"firmware": [], "hardware": []},
                "settings": {"all_devices": null, "groups": {}, "devices": {}},
                "last_change": log["entries"][0],
            },
            {
                "name": "new-radio",
                "owners": [{"kind": "key", "id": 1, "name": "alice"}],
                "owned": true,
                "description": "",
                "created_at": START,
                "state": "active",
                "state_since": START,
                "disabled": null,
                "frozen": null,
                "limits": {
                    "firmware": [{"exact": "2.0.0-rc1"}, {"min": "2.1.0"}],
                    "hardware": ["B"],
                },
                "settings": {
                    "all_devices": "off",
                    "groups": {"lab": "on"},
                    "devices": {"d1": "off"},
                },
                "last_change": log["entries"][1],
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
async fn devices_are_added_to_and_removed_from_a_group_and_listed_whether_or_not_they_checked_in() {
    let api = Api::new().await;
    api.device("d1", "1.0.0", "A", &["new-radio"], vec![]).await;
    let new = Some(json!({"name": "lab"}));
    api.expect(Method::POST, "/v1/groups", new, StatusCode::CREATED)
        .await;
    let members = "/v1/groups/lab/devices";
    api.expect(
        Method::PUT,
        members,
        Some(json!({"devices": ["d1"]})),
        StatusCode::NO_CONTENT,
    )
    .await;

    let body = json!({"add": ["unseen", "d1", "unseen", "d0"]});
    let answer = api
        .expect(Method::PATCH, members, Some(body), StatusCode::OK)
        .await;
    assert_eq!(answer, json!({"added": 2, "removed": 0}));
    let logged = api.last_logged().await;
    assert_eq!(logged["action"], "add_group_devices");
    // Only the devices that joined, each once, in the order given.
    assert_eq!(
        logged["detail"],
        json!({"group": "lab", "devices": ["unseen", "d0"]})
    );

    let listed = api.get(&format!("{members}?limit=2")).await;
    assert_eq!(listed["total"], 3);
    let devices = listed["devices"].as_array().unwrap();
    assert_eq!(devices[0], json!({"id": "d0", "device": null}));
    assert_eq!(devices[1]["id"], "d1");
    assert_eq!(devices[1]["device"]["firmware_version"], "1.0.0");
    let pages = api
        .pages(
            &format!("{members}?limit=1&q=SEE&sort=-id"),
            "devices",
            "id",
            1,
        )
        .await;
    assert_eq!(pages, [[json!("unseen")]]);

    let body = json!({"remove": ["d0", "unseen", "never-there"], "add": []});
    let answer = api
        .expect(Method::PATCH, members, Some(body), StatusCode::OK)
        .await;
    assert_eq!(answer, json!({"added": 0, "removed": 2}));
    let logged = api.last_logged().await;
    assert_eq!(logged["action"], "remove_group_devices");
    assert_eq!(
        logged["detail"],
        json!({"group": "lab", "devices": ["d0", "unseen"]})
    );
    let groups = api.get("/v1/groups").await;
    assert_eq!(groups["groups"][0]["devices"], json!(["d1"]));

    // What changes nothing logs nothing.
    let before = api.get("/v1/change-log").await["entries"]
        .as_array()
        .unwrap()
        .len();
    let body = json!({"add": ["d1"], "remove": ["d9"]});
    let answer = api
        .expect(Method::PATCH, members, Some(body), StatusCode::OK)
        .await;
    assert_eq!(answer, json!({"added": 0, "removed": 0}));
    let after = api.get("/v1/change-log").await["entries"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(after, before);

    for (body, status, error) in [
        (
            json!({"add": ["d2"], "remove": ["d2"]}),
            StatusCode::BAD_REQUEST,
            "the device \"d2\" cannot be both added and removed",
        ),
        (
            json!({"add": [""]}),
            StatusCode::BAD_REQUEST,
            "a device ID cannot be empty",
        ),
    ] {
        let answer = api.expect(Method::PATCH, members, Some(body), status).await;
        assert_eq!(answer["error"], error);
    }
    let body = Some(json!({"add": ["d2"]}));
    let answer = api
        .expect(
            Method::PATCH,
            "/v1/groups/none/devices",
            body,
            StatusCode::NOT_FOUND,
        )
        .await;
    assert_eq!(answer["error"], "no group is named \"none\"");
    let answer = api
        .expect(
            Method::GET,
            "/v1/groups/none/devices",
            None,
            StatusCode::NOT_FOUND,
        )
        .await;
    assert_eq!(answer["error"], "no group is named \"none\"");

    // A group its conditions define lists no devices of its own.
    api.expect(
        Method::PUT,
        members,
        Some(json!({"devices": []})),
        StatusCode::NO_CONTENT,
    )
    .await;
    api.expect(
        Method::POST,
        "/v1/fields",
        Some(json!({"on": "device", "name": "site"})),
        StatusCode::CREATED,
    )
    .await;
    api.expect(
        Method::PUT,
        "/v1/groups/lab/match",
        Some(json!({"conditions": ["site=oslo"]})),
        StatusCode::NO_CONTENT,
    )
    .await;
    let body = Some(json!({"add": ["d2"]}));
    api.expect(Method::PATCH, members, body, StatusCode::CONFLICT)
        .await;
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
                "role": "viewer", "groups": ["lab"], "own_flags": false, "access_from": "provider",
                "first_sign_in": START, "last_sign_in": START,
            },
            {
                "id": 2, "issuer": "https://id.example", "subject": "sub-Ann", "name": "Ann",
                "role": "admin", "groups": null, "own_flags": false, "access_from": "provider",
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
        json!({"id": 1, "name": "Pat", "role": "operator", "groups": null, "own_flags": false})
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
        .call_for(&caller, Method::PUT, "/v1/flags/new-radio/disable", None)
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
        .call_for(&pat, Method::PUT, "/v1/flags/new-radio/disable", None)
        .await;

    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(
        answer["error"],
        "this needs the permission flags.disable, and the person \"Pat\" has the role \"viewer\""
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

#[tokio::test]
async fn each_read_answers_as_the_document_describes() {
    let (api, tokens, _) = roles_fixture().await;
    api.set("/v1/flags/new-radio/settings/all", "on").await;
    api.set("/v1/flags/new-radio/settings/groups/lab", "25%")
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
        "/v1/flags/new-radio/disable",
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    for (method, path, body) in [
        (
            Method::POST,
            "/v1/fields",
            json!({"on": "flag", "name": "ticket"}),
        ),
        (
            Method::PUT,
            "/v1/flags/new-radio/fields",
            json!({"fields": {"ticket": "1"}}),
        ),
        (
            Method::PUT,
            "/v1/devices/d1/fields",
            json!({"fields": {"spare": "x"}}),
        ),
        (Method::POST, "/v1/groups", json!({"name": "labelled"})),
        (
            Method::PUT,
            "/v1/groups/labelled/match",
            json!({"match": {"spare": "x"}}),
        ),
    ] {
        let (status, answer) = api.call(method, path, Some(body)).await;
        assert!(status.is_success(), "{path}: {answer}");
    }
    let document: Value = serde_json::from_str(api::OPENAPI).unwrap();

    let mut errors = Vec::new();
    for (method, route, path, _, allows) in role_table() {
        // A route no project role reaches is read by the project tests, and a plugin's guide,
        // of the schema IoF's guides have, by tests/guides.rs.
        if method != Method::GET || allows.is_empty() || route.starts_with("/v1/plugin-guides/") {
            continue;
        }
        // With all it can answer.
        let path = match path {
            "/v1/flags" => "/v1/flags?counts=true",
            path => path,
        };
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

// One flag and its state across devices: IOF-319.

/// A device that declares "new-radio" on firmware `firmware` and hardware "A".
async fn radio_device(api: &Api, id: &str, firmware: &str, states: Vec<State>) {
    api.device(id, firmware, "A", &["new-radio"], states).await;
}

async fn status(api: &Api) -> Value {
    api.expect(
        Method::GET,
        "/v1/flags/new-radio/status",
        None,
        StatusCode::OK,
    )
    .await
}

fn reverted_for(reason: Option<RevertReason>) -> State {
    State {
        revert_reason: reason,
        ..reverted("new-radio", 1)
    }
}

#[tokio::test]
async fn one_flag_is_read_as_the_list_has_it() {
    let api = Api::new().await;
    api.create_flag("new-radio").await;
    api.create_flag("other").await;
    api.set("/v1/flags/new-radio/settings/all", "on").await;
    api.set("/v1/flags/other/settings/all", "off").await;
    api.expect(
        Method::PUT,
        "/v1/flags/new-radio/limits",
        Some(json!({"hardware": ["A"]})),
        StatusCode::NO_CONTENT,
    )
    .await;

    let one = api
        .expect(Method::GET, "/v1/flags/new-radio", None, StatusCode::OK)
        .await;
    let listed = api
        .expect(Method::GET, "/v1/flags", None, StatusCode::OK)
        .await;

    assert_eq!(one["name"], "new-radio");
    assert_eq!(one["settings"]["all_devices"], "on");
    assert_eq!(one["limits"]["hardware"], json!(["A"]));
    // The single read alone says how large the flag's groups are: it has none.
    let mut one = one;
    assert_eq!(
        one.as_object_mut().unwrap().remove("group_sizes"),
        Some(json!({}))
    );
    assert_eq!(one, listed["flags"][0]);
}

#[tokio::test]
async fn one_flag_says_how_many_devices_each_of_its_groups_holds() {
    let api = Api::new().await;
    api.create_flag("new-radio").await;
    for (group, devices) in [
        ("lab", json!(["d1", "d2", "never-seen"])),
        ("empty", json!([])),
        ("unset", json!(["d1"])),
    ] {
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
            Some(json!({"devices": devices})),
            StatusCode::NO_CONTENT,
        )
        .await;
    }
    // A group defined by a field holds the devices whose value meets it.
    sqlx::query(
        "INSERT INTO devices (id, first_check_in, last_check_in)
         VALUES ('d1', 1, 1), ('d2', 1, 1), ('d3', 1, 1)",
    )
    .execute(&api.pool)
    .await
    .unwrap();
    let file = json!({
        "version": 1,
        "fields": [{"on": "device", "name": "site"}],
        "groups": [{"name": "oslo", "match": {"site": "oslo"}}],
        "devices": [
            {"id": "d1", "fields": {"site": "oslo"}},
            {"id": "d2", "fields": {"site": "oslo"}},
            {"id": "d3", "fields": {"site": "bergen"}},
        ],
    });
    api.expect(Method::POST, "/v1/import", Some(file), StatusCode::OK)
        .await;
    for group in ["lab", "empty", "oslo"] {
        api.set(
            &format!("/v1/flags/new-radio/settings/groups/{group}"),
            "on",
        )
        .await;
    }

    let one = api.get("/v1/flags/new-radio").await;
    // Members count whether or not they have checked in, and no ID is read out.
    assert_eq!(one["group_sizes"], json!({"empty": 0, "lab": 3, "oslo": 2}));

    let key = async |body: Value| {
        api.expect(Method::POST, "/v1/keys", Some(body), StatusCode::CREATED)
            .await["key"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let limited = key(
        json!({"name": "lab admin", "kind": "operator", "role": "admin",
                             "groups": ["lab"]}),
    )
    .await;
    let (_, answer) = api
        .call_as(Some(&limited), Method::GET, "/v1/flags/new-radio", None)
        .await;
    assert_eq!(answer["group_sizes"], json!({"lab": 3}));
    api.expect(
        Method::POST,
        "/v1/roles",
        Some(json!({"name": "blind", "permissions": ["flags.set"]})),
        StatusCode::CREATED,
    )
    .await;
    let blind = key(json!({"name": "blind", "kind": "operator", "role": "blind"})).await;
    let (_, answer) = api
        .call_as(Some(&blind), Method::GET, "/v1/flags/new-radio", None)
        .await;
    assert_eq!(answer.get("group_sizes"), None, "{answer}");
}

#[tokio::test]
async fn a_missing_flag_is_not_found_and_neither_is_its_status() {
    let api = Api::new().await;

    for path in ["/v1/flags/nothing", "/v1/flags/nothing/status"] {
        let answer = api
            .expect(Method::GET, path, None, StatusCode::NOT_FOUND)
            .await;
        assert_eq!(answer["error"], "no flag is named \"nothing\"", "{path}");
    }
}

/// Whatever holds the database's turn, such as a check-in, and these reads do not wait for
/// each other.
#[tokio::test]
async fn reads_of_the_whole_fleet_take_no_turn_of_the_database() {
    let api = Api::new().await;
    api.create_flag("new-radio").await;
    api.set("/v1/flags/new-radio/settings/all", "on").await;
    radio_device(&api, "d1", "1.0.0", Vec::new()).await;
    let person = api.person("bob", "iof-admins").await;
    let bob = api.session_of(person).await;
    let read = async |method, path, body| {
        let called = api.call_for(&bob, method, path, body);
        tokio::time::timeout(Duration::from_secs(20), called)
            .await
            .unwrap_or_else(|_| panic!("{path} waits for the turn"))
    };

    // A change under way, not yet committed.
    let mut turn = api.pool.begin().await.unwrap();
    sqlx::query("DELETE FROM devices")
        .execute(&mut *turn)
        .await
        .unwrap();
    let (code, counts) = read(Method::GET, "/v1/flags/new-radio/status", None).await;
    let disable = Some(json!({"change": "disable"}));
    let (previewed, preview) = read(Method::POST, "/v1/flags/new-radio/preview", disable).await;
    let (reported, stale) = read(Method::GET, "/v1/stale-flags?on_at_most=0", None).await;
    turn.commit().await.unwrap();

    assert_eq!((code, &counts["on_for"]), (StatusCode::OK, &json!(1)));
    assert_eq!(
        (previewed, &preview["devices"]),
        (StatusCode::OK, &json!(1))
    );
    assert_eq!(
        (reported, &stale["flags"][0]["declaring"]),
        (StatusCode::OK, &json!(1))
    );
    // A change that has been answered is counted.
    assert_eq!(status(&api).await["on_for"], 0);
}

#[tokio::test]
async fn a_flag_with_no_device_counts_none() {
    let api = Api::new().await;
    api.create_flag("new-radio").await;

    assert_eq!(
        status(&api).await,
        json!({
            "on_for": 0,
            "on_trial": 0,
            "confirmed": 0,
            "reverted": {"devices": 0, "reset": 0, "failure": 0, "lost_contact": 0},
            "not_yet_reported": 0,
            "turning_off": 0
        })
    );
}

#[tokio::test]
async fn devices_in_each_state_are_counted() {
    let api = Api::new().await;
    api.create_flag("new-radio").await;
    api.set("/v1/flags/new-radio/settings/all", "on").await;
    let on_trial = || vec![state("new-radio", FlagState::OnTrial)];
    let confirmed = || vec![state("new-radio", FlagState::Confirmed)];
    for id in ["trial-1", "trial-2"] {
        radio_device(&api, id, "1.0.0", on_trial()).await;
    }
    for id in ["done-1", "done-2", "done-3"] {
        radio_device(&api, id, "1.0.0", confirmed()).await;
    }
    // Reverted devices are no longer ones the flag is on for.
    for (id, reason) in [
        ("reset-1", Some(RevertReason::Reset)),
        ("failed-1", Some(RevertReason::Failure)),
        ("failed-2", Some(RevertReason::Failure)),
        ("lost-1", Some(RevertReason::LostContact)),
        ("lost-2", Some(RevertReason::LostContact)),
        ("lost-3", Some(RevertReason::LostContact)),
        ("unsaid-1", None),
    ] {
        radio_device(&api, id, "1.0.0", vec![reverted_for(reason)]).await;
    }
    // On for these, and they have said nothing of it, or that it is still off.
    radio_device(&api, "quiet-1", "1.0.0", Vec::new()).await;
    radio_device(
        &api,
        "quiet-2",
        "1.0.0",
        vec![state("new-radio", FlagState::Off)],
    )
    .await;
    // A device that does not declare the flag is not one it is on for.
    api.device("other-1", "1.0.0", "A", &[], Vec::new()).await;

    assert_eq!(
        status(&api).await,
        json!({
            "on_for": 7,
            "on_trial": 2,
            "confirmed": 3,
            "reverted": {"devices": 7, "reset": 1, "failure": 2, "lost_contact": 3},
            "not_yet_reported": 2,
            "turning_off": 0
        })
    );
}

#[tokio::test]
async fn on_for_follows_the_rules_that_resolve_a_device() {
    let api = Api::new().await;
    api.create_flag("new-radio").await;
    for id in [
        "all",
        "grouped-off",
        "own-on",
        "old",
        "other-board",
        "retried",
    ] {
        let firmware = if id == "old" { "0.9.0" } else { "1.0.0" };
        let hardware = if id == "other-board" { "B" } else { "A" };
        let states = match id {
            "retried" => vec![reverted("new-radio", 1)],
            _ => Vec::new(),
        };
        api.device(id, firmware, hardware, &["new-radio"], states)
            .await;
    }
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
        Some(json!({"devices": ["grouped-off", "own-on"]})),
        StatusCode::NO_CONTENT,
    )
    .await;
    api.set("/v1/flags/new-radio/settings/all", "on").await;
    api.set("/v1/flags/new-radio/settings/groups/lab", "off")
        .await;
    api.set("/v1/flags/new-radio/settings/devices/own-on", "on")
        .await;
    api.expect(
        Method::PUT,
        "/v1/flags/new-radio/limits",
        Some(json!({"firmware": [{"min": "1.0.0"}], "hardware": ["A"]})),
        StatusCode::NO_CONTENT,
    )
    .await;

    // "all" and "own-on". "grouped-off" is off by its group, "old" and "other-board" are
    // outside the limits, and "retried" keeps it off until it is retried.
    assert_eq!(status(&api).await["on_for"], 2);

    api.expect(
        Method::POST,
        "/v1/flags/new-radio/retries",
        Some(json!({})),
        StatusCode::OK,
    )
    .await;
    // Retried, it is on for the device, which still reports the revert.
    let retried = status(&api).await;
    assert_eq!(retried["on_for"], 3);
    assert_eq!(retried["reverted"]["devices"], 1);
    assert_eq!(retried["not_yet_reported"], 2);

    api.expect(
        Method::PUT,
        "/v1/flags/new-radio/disable",
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    assert_eq!(status(&api).await["on_for"], 0);
}

/// A report says what a device last ran, so after a change it can still run what the rules
/// now turn off.
#[tokio::test]
async fn devices_that_still_run_a_flag_now_off_for_them_are_turning_off() {
    let api = Api::new().await;
    api.create_flag("new-radio").await;
    api.set("/v1/flags/new-radio/settings/all", "on").await;
    for (id, reported) in [
        ("done", FlagState::Confirmed),
        ("trial", FlagState::OnTrial),
        ("quiet", FlagState::Off),
        ("own", FlagState::Confirmed),
    ] {
        radio_device(&api, id, "1.0.0", vec![state("new-radio", reported)]).await;
    }
    radio_device(&api, "gone", "1.0.0", vec![reverted("new-radio", 1)]).await;
    assert_eq!(status(&api).await["turning_off"], 0);

    api.set("/v1/flags/new-radio/settings/devices/own", "on")
        .await;
    api.set("/v1/flags/new-radio/settings/all", "off").await;
    let narrowed = status(&api).await;
    api.expect(
        Method::PUT,
        "/v1/flags/new-radio/disable",
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    let disabled = status(&api).await;

    let said = |counts: &Value| (counts["on_for"].clone(), counts["turning_off"].clone());
    assert_eq!(said(&narrowed), (json!(1), json!(2)));
    assert_eq!(said(&disabled), (json!(0), json!(3)));
    assert_eq!(disabled["confirmed"], 2, "it still counts what they report");
}

#[tokio::test]
async fn a_closed_flag_counts_the_devices_its_outcome_turns_it_on_for() {
    let api = Api::new().await;
    api.create_flag("new-radio").await;
    api.set("/v1/flags/new-radio/settings/all", "on").await;
    api.set("/v1/flags/new-radio/settings/devices/d1", "off")
        .await;
    radio_device(&api, "d1", "1.0.0", Vec::new()).await;
    radio_device(&api, "d2", "1.0.0", Vec::new()).await;
    assert_eq!(status(&api).await["on_for"], 1);

    for (state, on_for) in [("dropped", 0), ("active", 1), ("kept", 2)] {
        api.expect(
            Method::PUT,
            "/v1/flags/new-radio/state",
            Some(json!({"state": state})),
            StatusCode::NO_CONTENT,
        )
        .await;

        assert_eq!(status(&api).await["on_for"], on_for, "{state}");
    }
}

#[tokio::test]
async fn a_percentage_counts_the_devices_it_takes_in() {
    let api = Api::new().await;
    api.create_flag("new-radio").await;
    for number in 0..20 {
        radio_device(&api, &format!("d{number}"), "1.0.0", Vec::new()).await;
    }
    api.set("/v1/flags/new-radio/settings/all", "50%").await;

    let flag = api
        .expect(Method::GET, "/v1/flags/new-radio", None, StatusCode::OK)
        .await;
    let taken = flag["rollouts"]["all_devices"]["in"].as_u64().unwrap();
    assert!((1..20).contains(&taken), "{taken}");
    let counted = status(&api).await;
    assert_eq!(counted["on_for"], taken);
    assert_eq!(counted["not_yet_reported"], taken);
}

#[tokio::test]
async fn a_caller_limited_to_groups_is_counted_only_the_devices_it_reaches() {
    let (api, tokens, _) = roles_fixture().await;
    radio_device(
        &api,
        "d3",
        "1.0.0",
        vec![state("new-radio", FlagState::Confirmed)],
    )
    .await;
    api.set("/v1/flags/new-radio/settings/all", "on").await;

    // It reaches "d1" of the group "lab", which reverted the flag, and not "d2" or "d3".
    let (code, counted) = api
        .call_as(
            Some(&tokens[&'v']),
            Method::GET,
            "/v1/flags/new-radio/status",
            None,
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{counted}");
    assert_eq!(
        counted,
        json!({
            "on_for": 0,
            "on_trial": 0,
            "confirmed": 0,
            "reverted": {"devices": 1, "reset": 0, "failure": 1, "lost_contact": 0},
            "not_yet_reported": 0,
            "turning_off": 0
        })
    );
    assert_eq!(status(&api).await["confirmed"], 1);
    assert_eq!(status(&api).await["reverted"]["devices"], 2);
}

// The flag list's counts and last changes: IOF-318, IOF-319.

/// Three flags, "a" to "c", that differ in each thing that decides a flag, on devices that
/// differ in what they run and report.
async fn mixed_fleet() -> Api {
    let api = Api::new().await;
    for flag in ["a", "b", "c"] {
        api.create_flag(flag).await;
    }
    for number in 0..30 {
        let firmware = ["1.0.0", "2.0.0"][number % 2];
        let hardware = ["A", "B", "C"][number % 3];
        let declared: &[&str] = [&["a", "b", "c"][..], &["c", "a"], &["b"]][number % 3];
        let states = declared
            .iter()
            .enumerate()
            .filter_map(|(at, flag)| match (number + at) % 5 {
                0 => Some(state(flag, FlagState::Confirmed)),
                1 => Some(state(flag, FlagState::OnTrial)),
                2 => Some(reverted(flag, 1)),
                3 => Some(state(flag, FlagState::Off)),
                _ => None,
            })
            .collect();
        let id = format!("d{number:02}");
        api.device(&id, firmware, hardware, declared, states).await;
    }
    for (group, devices) in [
        ("lab", json!(["d00", "d01", "d02", "d03", "d04", "unseen"])),
        ("field", json!(["d03", "d04", "d05", "d06", "d07", "d08"])),
    ] {
        let new = Some(json!({"name": group}));
        api.expect(Method::POST, "/v1/groups", new, StatusCode::CREATED)
            .await;
        let path = format!("/v1/groups/{group}/devices");
        let devices = Some(json!({"devices": devices}));
        api.expect(Method::PUT, &path, devices, StatusCode::NO_CONTENT)
            .await;
    }
    for (flag, target, value) in [
        ("a", "all", "on"),
        ("a", "groups/lab", "off"),
        ("a", "devices/d01", "on"),
        ("b", "all", "40%"),
        ("b", "groups/lab", "70%"),
        ("b", "groups/field", "on"),
        ("c", "groups/field", "50%"),
    ] {
        api.set(&format!("/v1/flags/{flag}/settings/{target}"), value)
            .await;
    }
    api.expect(
        Method::PUT,
        "/v1/flags/a/limits",
        Some(json!({"firmware": [{"min": "2.0.0"}], "hardware": ["A", "B"]})),
        StatusCode::NO_CONTENT,
    )
    .await;
    api
}

/// Holds each flag of the list to what its own routes answer.
async fn counted_as_alone(api: &Api, token: &str, listed: &Value) {
    let flags = listed["flags"].as_array().unwrap();
    assert!(!flags.is_empty());
    for flag in flags {
        let path = format!("/v1/flags/{}", flag["name"].as_str().unwrap());
        let status = format!("{path}/status");
        let (_, alone) = api.call_as(Some(token), Method::GET, &path, None).await;
        let (_, counts) = api.call_as(Some(token), Method::GET, &status, None).await;
        assert_eq!(flag["counts"], counts, "{path}");
        assert_eq!(flag["rollouts"], alone["rollouts"], "{path}");
    }
}

/// How many devices run the flag, by what the route of every device says.
async fn resolved_on(api: &Api, flag: &str) -> usize {
    let listed = api.get("/v1/devices").await;
    let devices = listed["devices"].as_array().unwrap();
    let on = devices.iter().filter(|device| {
        let flags = device["flags"].as_array().unwrap();
        flags
            .iter()
            .any(|one| one["name"] == flag && one["resolution"] == "on")
    });
    on.count()
}

#[tokio::test]
async fn the_flag_list_counts_each_flags_devices_when_asked() {
    let api = mixed_fleet().await;

    let listed = api.get("/v1/flags?counts=true").await;

    counted_as_alone(&api, &api.alice, &listed).await;
    for flag in listed["flags"].as_array().unwrap() {
        let name = flag["name"].as_str().unwrap();
        let on = resolved_on(&api, name).await;
        assert!(on > 0, "{name}");
        assert_eq!(flag["counts"]["on_for"], on, "{name}");
    }
    let counted = &listed["flags"][1]["rollouts"]["groups"]["lab"]["devices"];
    assert_eq!(counted, 6, "a member that never checked in counts");
    // A page counts its own flags.
    let page = api.get("/v1/flags?counts=true&limit=1&sort=-name").await;
    assert_eq!(page["flags"], json!([listed["flags"][2]]));
    // Counting takes time, so it is only done when asked.
    for query in ["", "?counts=false"] {
        let plain = api.get(&format!("/v1/flags{query}")).await;
        assert_eq!(plain["flags"][1].get("counts"), None, "{query}");
        assert_eq!(plain["flags"][1].get("rollouts"), None, "{query}");
    }
    let refused = api
        .expect(
            Method::GET,
            "/v1/flags?counts=yes",
            None,
            StatusCode::BAD_REQUEST,
        )
        .await;
    assert_eq!(refused["error"], "counts is true or false");
}

/// The database joins a device's reports into one text, whatever a flag's name holds.
#[tokio::test]
async fn flags_with_any_characters_in_their_names_are_counted() {
    let api = Api::new().await;
    let names = ["3:a", "été:2c!", "a", "!. ⚑"];
    for name in names {
        api.create_flag(name).await;
    }
    let reported = vec![
        state(names[0], FlagState::Confirmed),
        state(names[1], FlagState::OnTrial),
        state(names[3], FlagState::Confirmed),
    ];
    api.device("d1", "1.0.0", "A", &names, reported).await;

    let listed = api.get("/v1/flags?counts=true").await;

    for flag in listed["flags"].as_array().unwrap() {
        let name = flag["name"].as_str().unwrap();
        let of = |state: &str| flag["counts"][state].as_u64().unwrap();
        let expected = match name {
            "a" => (0, 0),
            "été:2c!" => (0, 1),
            _ => (1, 0),
        };
        assert_eq!((of("confirmed"), of("on_trial")), expected, "{name}");
    }
}

/// SQLite's `length` of a text stops at a NUL.
#[tokio::test]
async fn a_nul_in_a_flags_name_spoils_no_count() {
    if std::env::var_os("IOF_TEST_POSTGRES").is_some() {
        eprintln!("skipped: PostgreSQL stores no NUL");
        return;
    }
    let api = Api::new().await;
    let names = ["a\0b", "a", "b"];
    for name in names {
        api.create_flag(name).await;
    }
    let reported = vec![
        state(names[0], FlagState::Confirmed),
        state(names[1], FlagState::OnTrial),
        state(names[2], FlagState::Confirmed),
    ];
    api.device("d1", "1.0.0", "A", &names, reported).await;

    let listed = api.get("/v1/flags?counts=true").await;

    for flag in listed["flags"].as_array().unwrap() {
        let of = |state: &str| flag["counts"][state].as_u64().unwrap();
        let expected = if flag["name"] == "a" { (0, 1) } else { (1, 0) };
        assert_eq!((of("confirmed"), of("on_trial")), expected, "{flag}");
    }
}

/// More devices than one slice of a count holds, written straight into the database.
#[tokio::test]
async fn the_flag_list_counts_a_fleet_of_several_slices_once_each() {
    let api = mixed_fleet().await;
    let mut transaction = api.pool.begin().await.unwrap();
    for number in 0..10_100 {
        sqlx::query(
            "INSERT INTO devices (id, first_check_in, last_check_in, firmware_version,
                 hardware_revision, declared_flags)
             VALUES ($1, 1, 1, '2.0.0', 'A', '[[\"a\",false],[\"b\",false]]')",
        )
        .bind(format!("bulk-{number}"))
        .execute(&mut *transaction)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO device_flags (device_id, flag, state)
         SELECT id, 'a', 'confirmed' FROM devices WHERE id LIKE 'bulk-%'",
    )
    .execute(&mut *transaction)
    .await
    .unwrap();
    transaction.commit().await.unwrap();

    let listed = api.get("/v1/flags?counts=true").await;

    counted_as_alone(&api, &api.alice, &listed).await;
    let flags = &listed["flags"];
    assert!(flags[0]["counts"]["confirmed"].as_u64().unwrap() >= 10_100);
    // Lab and field decide b for the 9 of their members that have checked in.
    assert_eq!(flags[1]["rollouts"]["all_devices"]["devices"], 10_121);
    assert_eq!(flags[1]["rollouts"]["groups"]["lab"]["devices"], 6);
}

/// A change is in every count asked for after it, however long a count is shared.
#[tokio::test]
async fn the_flag_lists_counts_follow_a_change_at_once_and_a_report_soon() {
    let api = Api::new().await;
    api.create_flag("new-radio").await;
    radio_device(&api, "d1", "1.0.0", Vec::new()).await;
    let counts = async || api.get("/v1/flags?counts=true").await["flags"][0]["counts"].clone();
    assert_eq!(counts().await["on_for"], 0);

    api.set("/v1/flags/new-radio/settings/all", "on").await;
    assert_eq!(counts().await["not_yet_reported"], 1);
    api.expect(
        Method::PUT,
        "/v1/flags/new-radio/disable",
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    assert_eq!(counts().await["on_for"], 0);

    let confirmed = vec![state("new-radio", FlagState::Confirmed)];
    radio_device(&api, "d1", "1.0.0", confirmed).await;
    for _ in 0..600 {
        if counts().await["confirmed"] == 1 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the report is never counted");
}

#[tokio::test]
async fn the_flag_list_counts_only_the_devices_the_caller_reaches_and_reads() {
    let api = mixed_fleet().await;
    api.role("setter", &["flags.set"]).await;
    let mut tokens = Vec::new();
    for key in [
        json!({"name": "lab", "kind": "operator", "role": "viewer", "groups": ["lab"]}),
        json!({"name": "blind", "kind": "operator", "role": "setter"}),
    ] {
        let created = api
            .expect(Method::POST, "/v1/keys", Some(key), StatusCode::CREATED)
            .await;
        tokens.push(created["key"].as_str().unwrap().to_owned());
    }
    // The answer for every device is the one that may be kept, and is no one else's.
    let every = api.get("/v1/flags?counts=true").await;

    let (_, lab) = api
        .call_as(Some(&tokens[0]), Method::GET, "/v1/flags?counts=true", None)
        .await;
    counted_as_alone(&api, &tokens[0], &lab).await;
    let b = &lab["flags"][1];
    // Lab's own setting decides b for each of its devices.
    assert_eq!(b["rollouts"]["all_devices"]["devices"], 0);
    assert_eq!(b["rollouts"]["groups"].get("field"), None);
    assert_ne!(b["counts"], every["flags"][1]["counts"]);

    let (code, blind) = api
        .call_as(Some(&tokens[1]), Method::GET, "/v1/flags?counts=true", None)
        .await;
    assert_eq!(code, StatusCode::OK);
    for flag in blind["flags"].as_array().unwrap() {
        assert_eq!(flag.get("counts"), None);
        assert_eq!(flag.get("rollouts"), None);
    }
}

#[tokio::test]
async fn a_listed_flag_has_its_last_change_for_those_who_may_read_the_log() {
    let (api, tokens, _) = roles_fixture().await;
    api.create_flag("quiet").await;
    api.set("/v1/flags/new-radio/settings/all", "on").await;
    api.set("/v1/flags/new-radio/settings/all", "25%").await;

    for path in ["/v1/flags", "/v1/flags?limit=10"] {
        let listed = api.get(path).await;
        for flag in listed["flags"].as_array().unwrap() {
            let name = flag["name"].as_str().unwrap();
            let log = api
                .get(&format!("/v1/change-log?flag={name}&sort=-id&limit=1"))
                .await;
            assert_eq!(flag["last_change"], log["entries"][0], "{name}");
        }
    }
    let one = api.get("/v1/flags/new-radio").await;
    assert_eq!(one["last_change"]["action"], "set_setting");
    assert_eq!(one["last_change"]["detail"]["value"], "25%");
    let quiet = api.get("/v1/flags/quiet").await;
    assert_eq!(quiet["last_change"]["action"], "create_flag");

    // One import changes both, and its entry is the last of each until the next change.
    let file = json!({
        "version": 1,
        "flags": [
            {"name": "new-radio", "settings": {"all_devices": "on"}},
            {"name": "quiet", "settings": {"all_devices": "on"}},
        ],
    });
    let (status, answer) = api.call(Method::POST, "/v1/import", Some(file)).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    api.set("/v1/flags/quiet/settings/all", "off").await;
    let one = api.get("/v1/flags/new-radio").await;
    assert_eq!(one["last_change"]["action"], "import");
    assert_eq!(
        one["last_change"]["detail"],
        json!({"flags": ["new-radio"]})
    );
    let quiet = api.get("/v1/flags/quiet").await;
    assert_eq!(quiet["last_change"]["action"], "set_setting");

    // The log names groups and devices, so a caller limited to groups is refused it.
    let (_, limited) = api
        .call_as(Some(&tokens[&'v']), Method::GET, "/v1/flags", None)
        .await;
    for flag in limited["flags"].as_array().unwrap() {
        assert_eq!(flag.get("last_change"), None);
    }
}

/// An import's entry can be as large as a fleet, so what asks about a flag goes by the flags
/// kept beside the entry. Here the entry itself no longer names them.
#[tokio::test]
async fn an_import_is_found_by_its_flags_without_reading_its_entry() {
    let api = Api::new().await;
    for name in ["a", "b"] {
        api.create_flag(name).await;
    }
    let file = json!({
        "version": 1,
        "flags": [{"name": "a", "settings": {"all_devices": "on"}}],
    });
    let (status, answer) = api.call(Method::POST, "/v1/import", Some(file)).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    sqlx::query("UPDATE change_log SET detail = '{}' WHERE action = 'import'")
        .execute(&api.pool)
        .await
        .unwrap();

    let listed = api.get("/v1/flags").await;
    assert_eq!(listed["flags"][0]["last_change"]["action"], "import");
    assert_eq!(listed["flags"][1]["last_change"]["action"], "create_flag");
    let actions = async |flag: &str| -> Vec<Value> {
        let log = api.get(&format!("/v1/change-log?flag={flag}")).await;
        let entries = log["entries"].as_array().unwrap();
        entries
            .iter()
            .map(|entry| entry["action"].clone())
            .collect()
    };
    assert_eq!(actions("a").await, ["create_flag", "import"]);
    assert_eq!(actions("b").await, ["create_flag"]);
}

// Custom roles: IOF-171, IOF-172, IOF-175. See design/roles.md.

/// The permission each row of the role table needs, or `None` where any role may call it.
/// A preview needs what the change it previews needs.
fn needs(method: &Method, route: &str, body: Option<&Value>) -> Option<&'static str> {
    let get = *method == Method::GET;
    if let Some(body) = body.filter(|_| route.starts_with("/v1/flag-settings")) {
        let all = body["group"].is_null() && body["device"].is_null();
        return Some(if all { "flags.set-all" } else { "flags.set" });
    }
    if let Some(body) = body.filter(|_| route == "/v1/flags/{name}/preview") {
        return Some(match body["change"].as_str().unwrap() {
            "set" if body["group"].is_null() && body["device"].is_null() => "flags.set-all",
            "set" => "flags.set",
            "disable" | "enable" | "freeze" => "flags.disable",
            "unfreeze" => "flags.set-all",
            "limits" => "flags.limits",
            "retry" => "flags.retry",
            // As kept, and reopening, need flags.set-all too: tests/lifecycle.rs.
            "close" => "flags.close",
            "delete" => "flags.delete",
            other => panic!("no permission listed for the change {other}"),
        });
    }
    Some(match route {
        "/v1/openapi.json" | "/v1/guides" | "/v1/guides/{name}" | "/v1/plugin-guides/{plugin}" => {
            return None;
        }
        "/v1/project" | "/v1/projects" if get => return None,
        "/v1/plugin-actions" | "/v1/plugin-attachments" => return None,
        // No permission reaches these: they are for install admins (IOF-239).
        "/v1/projects"
        | "/v1/projects/{name}/name"
        | "/v1/install/change-log"
        | "/v1/people/{id}/install-admin" => "install admin",
        route if route == "/v1/plugins" || route.starts_with("/v1/plugins/") => "install admin",
        "/v1/publishers" | "/v1/publishers/{name}" => "install admin",
        "/v1/roles" | "/v1/teams" if get => return None,
        "/v1/export" => "devices.read",
        // The file of the table makes a group. tests/import.rs has each other change.
        "/v1/import" | "/v1/import/preview" => "groups.manage",
        // One of the two is not enough: tests/import_counts.rs.
        "/v1/import/preview/counts" => "groups.manage and devices.read",
        "/v1/flags" if get => return None,
        "/v1/flags" | "/v1/flag-batches" => "flags.create",
        "/v1/flag-templates/{name}/preview" => "flags.create",
        "/v1/flags/{name}" if get => return None,
        "/v1/flags/{name}/status" | "/v1/flags/{name}/reverts" => "devices.read",
        "/v1/flags/{name}" => "flags.delete",
        "/v1/flags/{name}/state" => "flags.close",
        "/v1/stale-flags" => "devices.read",
        "/v1/flags/{name}/limits" => "flags.limits",
        "/v1/flag-limits/narrowing" | "/v1/flag-limits/narrowing/preview" => "flags.limits",
        "/v1/flags/{name}/settings/all" => "flags.set-all",
        "/v1/flags/{name}/settings/groups/{group}"
        | "/v1/flags/{name}/settings/devices/{device}" => "flags.set",
        "/v1/flags/{name}/disable" => "flags.disable",
        "/v1/flags/{name}/freeze" if *method == Method::DELETE => "flags.set-all",
        "/v1/flags/{name}/freeze" => "flags.disable",
        "/v1/flags/{name}/retries" => "flags.retry",
        "/v1/flags/{name}/owners/{kind}/{id}" => "flags.owners",
        "/v1/groups" if get => "devices.read",
        "/v1/groups/{group}/devices" if get => "devices.read",
        "/v1/groups"
        | "/v1/groups/{group}"
        | "/v1/groups/{group}/devices"
        | "/v1/groups/{group}/match" => "groups.manage",
        "/v1/devices/{id}/fields" => "groups.manage",
        "/v1/flags/{name}/fields" | "/v1/flags/{name}/attachments/{plugin}/{attachment}" => {
            "flags.create"
        }
        "/v1/flag-templates/{name}/attachments/{plugin}/{attachment}" => "flag-templates.manage",
        "/v1/fields" if get => return None,
        "/v1/flag-templates" | "/v1/flag-templates/{name}" | "/v1/flag-template-requirement"
            if get =>
        {
            return None;
        }
        "/v1/flag-templates" | "/v1/flag-templates/{name}" | "/v1/flag-template-requirement" => {
            "flag-templates.manage"
        }
        "/v1/standing-exclusions" if get => return None,
        "/v1/standing-exclusions/{group}" => "standing-exclusions.manage",
        "/v1/standing-exclusions/{group}/preview" => "standing-exclusions.manage and devices.read",
        // No permission reaches these: they are for a project's admins (IOF-237).
        "/v1/fields"
        | "/v1/fields/{on}/{name}"
        | "/v1/fields/{on}/{name}/makes-groups"
        | "/v1/fields/{on}/{name}/choices" => "the admin role",
        "/v1/devices" => "devices.read",
        "/v1/devices/{id}" if get => "devices.read",
        "/v1/devices/{id}" => "devices.remove",
        "/v1/devices/{id}/report-requests" => "devices.request-report",
        "/v1/change-log" => "change-log.read",
        "/v1/keys" | "/v1/keys/{id}" | "/v1/keys/{id}/access" => "keys.manage",
        "/v1/people" | "/v1/people/{id}/access" => "people.manage",
        "/v1/roles" | "/v1/roles/{name}" => "roles.manage",
        "/v1/teams" | "/v1/teams/{id}" | "/v1/teams/{id}/members" => "teams.manage",
        // No permission reaches these: they need the admin role itself (IOF-216, IOF-221).
        "/v1/decision-hooks" | "/v1/decision-hooks/{id}" => "admin role",
        "/v1/webhooks" | "/v1/webhooks/{id}" | "/v1/webhooks/{id}/deliveries" => "admin role",
        other => panic!("no permission listed for {other}"),
    })
}

/// Every permission, as design/roles.md lists them.
const PERMISSIONS: [&str; 20] = [
    "devices.read",
    "change-log.read",
    "flags.create",
    "flags.close",
    "flags.delete",
    "flags.limits",
    "flags.set",
    "flags.set-all",
    "flags.disable",
    "flags.retry",
    "flags.owners",
    "groups.manage",
    "devices.remove",
    "devices.request-report",
    "keys.manage",
    "people.manage",
    "roles.manage",
    "teams.manage",
    "flag-templates.manage",
    "standing-exclusions.manage",
];

impl Api {
    /// Makes the custom role `name` with `permissions`.
    async fn role(&self, name: &str, permissions: &[&str]) {
        self.expect(
            Method::POST,
            "/v1/roles",
            Some(json!({"name": name, "permissions": permissions})),
            StatusCode::CREATED,
        )
        .await;
    }

    /// Makes an operator key with `access` (`role`, `groups`, `own_flags`) and returns its
    /// ID and token.
    async fn key(&self, name: &str, access: Value) -> (i64, String) {
        let mut body = access;
        body["name"] = json!(name);
        body["kind"] = json!("operator");
        let created = self
            .expect(Method::POST, "/v1/keys", Some(body), StatusCode::CREATED)
            .await;
        (
            created["id"].as_i64().unwrap(),
            created["key"].as_str().unwrap().to_owned(),
        )
    }

    /// Calls the API with `token` and expects a 403 with `sentence`.
    async fn refused(
        &self,
        token: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
        sentence: &str,
    ) {
        let (status, answer) = self.call_as(Some(token), method.clone(), path, body).await;
        assert_eq!(
            (status, answer),
            (StatusCode::FORBIDDEN, json!({"error": sentence})),
            "{method} {path}"
        );
    }

    /// Calls the API with `token` and expects it to succeed.
    async fn allowed(&self, token: &str, method: Method, path: &str, body: Option<Value>) {
        let (status, answer) = self.call_as(Some(token), method.clone(), path, body).await;
        assert!(status.is_success(), "{method} {path}: {status} {answer}");
    }
}

#[tokio::test]
async fn the_built_in_roles_hold_todays_powers() {
    let api = Api::new().await;

    let listed = api
        .expect(Method::GET, "/v1/roles", None, StatusCode::OK)
        .await;

    let operator = &PERMISSIONS[..14];
    assert_eq!(
        listed,
        json!({"roles": [
            {"name": "viewer", "built_in": true,
             "permissions": ["devices.read", "change-log.read"]},
            {"name": "operator", "built_in": true, "permissions": operator},
            {"name": "admin", "built_in": true, "permissions": PERMISSIONS},
        ]})
    );
}

#[tokio::test]
async fn a_custom_role_gets_exactly_its_permissions() {
    let (fixture, _, target) = roles_fixture().await;
    let mut wrong = Vec::new();
    for permission in PERMISSIONS {
        let base = fixture.copy().await;
        base.role("one", &[permission]).await;
        let (_, token) = base.key("one", json!({"role": "one"})).await;
        for (method, route, path, mut body, _) in role_table() {
            // The fixture has no plugin, so no plugin's guide: tests/guides.rs.
            if route.contains("/actions/")
                || route.contains("/attachments/")
                || route.starts_with("/v1/plugin-guides/")
            {
                continue;
            }
            // The keys and people the table hands out get the empty role, so that only
            // the route's own permission is in question.
            if let Some(role) = body.as_mut().and_then(|body| body.get_mut("role")) {
                *role = json!("spare");
            }
            let api = base.copy().await;
            if let Some(done) = undoes(&method, path, &body) {
                let (status, answer) = api.call(Method::PUT, done, None).await;
                assert!(status.is_success(), "{answer}");
            }
            api.hook_to_change(path).await;
            let path = path.replace("{target}", &target.to_string());
            let needed = needs(&method, route, body.as_ref());
            let (status, answer) = api.call_as(Some(&token), method.clone(), &path, body).await;
            let allowed = needed.is_none_or(|needed| needed == permission);
            let fits = if allowed {
                status.is_success()
            } else {
                status == StatusCode::FORBIDDEN
            };
            if !fits {
                wrong.push(format!("{permission}: {method} {path}: {status} {answer}"));
            }
        }
    }

    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A key with no role reaches no route that needs no permission, apart from the list of
/// the projects it may choose and IoF's guides, which need no key. A plugin's guide is found
/// as the list finds it, which finds none with no role.
#[tokio::test]
async fn a_key_with_no_role_reaches_no_route_any_role_may_call() {
    let (fixture, _, target) = roles_fixture().await;
    let (id, token) = fixture.key("none", json!({"role": "viewer"})).await;
    sqlx::query("UPDATE api_keys SET role = NULL WHERE id = $1")
        .bind(id)
        .execute(&fixture.pool)
        .await
        .unwrap();
    let mut wrong = Vec::new();
    for (method, route, path, body, _) in role_table() {
        if needs(&method, route, body.as_ref()).is_some() {
            continue;
        }
        let path = path.replace("{target}", &target.to_string());
        let (status, answer) = fixture
            .copy()
            .await
            .call_as(Some(&token), method.clone(), &path, body)
            .await;
        let open = matches!(route, "/v1/projects" | "/v1/guides" | "/v1/guides/{name}");
        let fits = if open {
            status.is_success()
        } else if route == "/v1/plugin-guides/{plugin}" {
            status == StatusCode::NOT_FOUND
        } else {
            status == StatusCode::FORBIDDEN
        };
        if !fits {
            wrong.push(format!("{method} {path}: {status} {answer}"));
        }
    }

    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[tokio::test]
async fn an_edit_to_a_role_applies_at_once_to_its_keys_and_is_logged() {
    let api = Api::new().await;
    api.create_flag("new-radio").await;
    api.role("rollout", &[]).await;
    let (_, token) = api.key("dev", json!({"role": "rollout"})).await;
    let disable = "/v1/flags/new-radio/disable";
    api.refused(
        &token,
        Method::PUT,
        disable,
        None,
        "this needs the permission flags.disable, and the key \"dev\" has the role \"rollout\"",
    )
    .await;

    api.expect(
        Method::PUT,
        "/v1/roles/rollout",
        Some(json!({"permissions": ["flags.disable", "devices.read", "flags.disable"]})),
        StatusCode::NO_CONTENT,
    )
    .await;

    let logged = api.last_logged().await;
    assert_eq!(logged["action"], "edit_role");
    assert_eq!(
        logged["detail"],
        json!({"name": "rollout", "permissions": ["devices.read", "flags.disable"]})
    );
    api.allowed(&token, Method::PUT, disable, None).await;
}

#[tokio::test]
async fn a_role_in_use_or_built_in_cannot_be_deleted_or_edited() {
    let api = Api::new().await;
    api.role("rollout", &[]).await;
    api.role("mapped", &[]).await;
    api.key("one", json!({"role": "rollout"})).await;
    let (revoked, _) = api.key("gone", json!({"role": "rollout"})).await;
    api.expect(
        Method::DELETE,
        &format!("/v1/keys/{revoked}"),
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    api.person("Pat", "lab-team").await;
    api.person("Ann", "iof-admins").await;
    for id in [1, 2] {
        api.expect(
            Method::PUT,
            &format!("/v1/people/{id}/access"),
            Some(json!({"role": "rollout"})),
            StatusCode::NO_CONTENT,
        )
        .await;
    }

    let in_use = api
        .expect(
            Method::DELETE,
            "/v1/roles/rollout",
            None,
            StatusCode::CONFLICT,
        )
        .await;
    assert_eq!(
        in_use["error"],
        "the role \"rollout\" is in use by 1 key, 2 people and 0 OIDC mapping entries"
    );

    // A server whose `[[oidc.map]]` names the role.
    let router = api::router(
        api.pool.clone(),
        false,
        Arc::new(|| START),
        vec![(None, Role::Custom("mapped".to_owned()))],
    );
    let request = Request::delete("/v1/roles/mapped")
        .header("authorization", format!("Bearer {}", api.alice))
        .body(Body::empty())
        .unwrap();
    let response = router.oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap()["error"],
        "the role \"mapped\" is in use by 0 keys, 0 people and 1 OIDC mapping entry"
    );

    for name in ["viewer", "operator", "admin"] {
        let path = format!("/v1/roles/{name}");
        let sentence = format!("the role \"{name}\" is built in and can't be edited or deleted");
        let edited = api
            .expect(
                Method::PUT,
                &path,
                Some(json!({"permissions": []})),
                StatusCode::CONFLICT,
            )
            .await;
        let deleted = api
            .expect(Method::DELETE, &path, None, StatusCode::CONFLICT)
            .await;
        assert_eq!(
            [&edited["error"], &deleted["error"]],
            [&json!(sentence), &json!(sentence)]
        );
    }
    api.expect(
        Method::DELETE,
        "/v1/roles/mapped",
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    assert_eq!(api.last_logged().await["action"], "delete_role");
}

#[tokio::test]
async fn a_role_that_does_not_fit_is_refused() {
    let api = Api::new().await;
    api.role("rollout", &[]).await;
    let new = |name: &str| Some(json!({"name": name, "permissions": []}));
    let cases = [
        (
            Method::POST,
            "/v1/roles",
            new(" "),
            StatusCode::BAD_REQUEST,
            "a role needs a name",
        ),
        (
            Method::POST,
            "/v1/roles",
            new("connector"),
            StatusCode::BAD_REQUEST,
            "\"connector\" is a kind of key, not a role",
        ),
        (
            Method::POST,
            "/v1/roles",
            new("install-admin"),
            StatusCode::BAD_REQUEST,
            "\"install-admin\" is a kind of key, not a role",
        ),
        (
            Method::POST,
            "/v1/roles",
            new("admin"),
            StatusCode::CONFLICT,
            "a role named \"admin\" already exists",
        ),
        (
            Method::POST,
            "/v1/roles",
            new("rollout"),
            StatusCode::CONFLICT,
            "a role named \"rollout\" already exists",
        ),
        (
            Method::PUT,
            "/v1/roles/nowhere",
            Some(json!({"permissions": []})),
            StatusCode::NOT_FOUND,
            "no role is named \"nowhere\"",
        ),
        (
            Method::DELETE,
            "/v1/roles/nowhere",
            None,
            StatusCode::NOT_FOUND,
            "no role is named \"nowhere\"",
        ),
        (
            Method::POST,
            "/v1/keys",
            Some(json!({"name": "k", "kind": "operator", "role": "nowhere"})),
            StatusCode::NOT_FOUND,
            "no role is named \"nowhere\"",
        ),
    ];
    for (method, path, body, status, sentence) in cases {
        let answer = api.expect(method.clone(), path, body, status).await;
        assert_eq!(answer["error"], sentence, "{method} {path}");
    }
    api.expect(
        Method::POST,
        "/v1/roles",
        Some(json!({"name": "r", "permissions": ["flags.paint"]})),
        StatusCode::BAD_REQUEST,
    )
    .await;
}

#[tokio::test]
async fn nobody_gives_out_a_permission_or_a_reach_they_do_not_hold() {
    let api = Api::new().await;
    api.role(
        "keeper",
        &[
            "keys.manage",
            "people.manage",
            "roles.manage",
            "devices.read",
        ],
    )
    .await;
    api.role("reader", &["devices.read"]).await;
    api.role("stopper", &["flags.disable"]).await;
    let (_, keeper) = api.key("keeper", json!({"role": "keeper"})).await;
    let (target, _) = api.key("target", json!({"role": "reader"})).await;
    api.person("Pat", "lab-team").await;
    let gives = "this needs the permission flags.disable to give the role \"stopper\", and the key \"keeper\" does not hold it";
    let puts = "this needs the permission flags.disable to put it in a role, and the key \"keeper\" does not hold it";

    for (method, path, body, sentence) in [
        (
            Method::POST,
            "/v1/keys".to_owned(),
            json!({"name": "k", "kind": "operator", "role": "stopper"}),
            gives,
        ),
        (
            Method::PUT,
            format!("/v1/keys/{target}/access"),
            json!({"role": "stopper"}),
            gives,
        ),
        (
            Method::PUT,
            "/v1/people/1/access".to_owned(),
            json!({"role": "stopper"}),
            gives,
        ),
        (
            Method::POST,
            "/v1/roles".to_owned(),
            json!({"name": "r", "permissions": ["flags.disable"]}),
            puts,
        ),
        (
            Method::PUT,
            "/v1/roles/reader".to_owned(),
            json!({"permissions": ["devices.read", "flags.disable"]}),
            puts,
        ),
    ] {
        api.refused(&keeper, method, &path, Some(body), sentence)
            .await;
    }
    api.allowed(
        &keeper,
        Method::POST,
        "/v1/keys",
        Some(json!({"name": "k", "kind": "operator", "role": "reader"})),
    )
    .await;
    api.allowed(
        &keeper,
        Method::POST,
        "/v1/roles",
        Some(json!({"name": "r", "permissions": ["devices.read"]})),
    )
    .await;
}

#[tokio::test]
async fn a_caller_limited_to_its_own_flags_cannot_reach_beyond_them_through_access() {
    let api = Api::new().await;
    let (_, lead) = api
        .key("lead", json!({"role": "admin", "own_flags": true}))
        .await;
    let (wide, _) = api.key("wide", json!({"role": "viewer"})).await;
    api.person("Pat", "iof-admins").await;
    let new = "this needs the new access to be limited to its own flags, as the key \"lead\" is";

    api.refused(
        &lead,
        Method::POST,
        "/v1/keys",
        Some(json!({"name": "k", "kind": "operator", "role": "viewer"})),
        new,
    )
    .await;
    api.refused(
        &lead,
        Method::POST,
        "/v1/keys",
        Some(json!({"name": "c", "kind": "connector"})),
        new,
    )
    .await;
    api.refused(
        &lead,
        Method::PUT,
        &format!("/v1/keys/{wide}/access"),
        Some(json!({"role": "viewer", "own_flags": true})),
        &format!(
            "this needs the key {wide} to be limited to its own flags, as the key \"lead\" is"
        ),
    )
    .await;
    api.refused(
        &lead,
        Method::PUT,
        "/v1/people/1/access",
        Some(json!({"role": "viewer", "own_flags": true})),
        "this needs the person 1 to be limited to its own flags, as the key \"lead\" is",
    )
    .await;
    api.allowed(
        &lead,
        Method::POST,
        "/v1/keys",
        Some(json!({"name": "k", "kind": "operator", "role": "operator", "own_flags": true})),
    )
    .await;
    let (_, listed) = api
        .call_as(Some(&lead), Method::GET, "/v1/keys", None)
        .await;
    let names: Vec<&str> = listed["keys"]
        .as_array()
        .unwrap()
        .iter()
        .map(|key| key["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["lead", "k"]);

    // Roles and teams reach every flag, so the limit refuses them.
    let every =
        "this needs access to every flag, and the key \"lead\" is limited to the flags it owns";
    api.refused(
        &lead,
        Method::POST,
        "/v1/roles",
        Some(json!({"name": "r", "permissions": []})),
        every,
    )
    .await;
    api.refused(
        &lead,
        Method::POST,
        "/v1/teams",
        Some(json!({"name": "mine"})),
        every,
    )
    .await;
    // Reading is not limited.
    api.allowed(&lead, Method::GET, "/v1/change-log", None)
        .await;
}

// Flag owners and teams: IOF-173, IOF-176 to IOF-179.

/// Every change to a flag, each on `flag`. Enabling follows disabling, and unfreezing
/// follows freezing.
fn flag_changes(flag: &str) -> [(Method, String, Option<Value>); 13] {
    let path = |rest: &str| format!("/v1/flags/{flag}{rest}");
    let on = || Some(json!({"value": "on"}));
    [
        (Method::PUT, path("/settings/all"), on()),
        (Method::PUT, path("/settings/groups/lab"), on()),
        (Method::PUT, path("/settings/devices/d1"), on()),
        (
            Method::PUT,
            path("/limits"),
            Some(json!({"hardware": ["A"]})),
        ),
        (Method::PUT, path("/freeze"), None),
        (Method::DELETE, path("/freeze"), None),
        (Method::PUT, path("/disable"), None),
        (Method::DELETE, path("/disable"), None),
        (Method::POST, path("/retries"), Some(json!({}))),
        (
            Method::POST,
            path("/retries"),
            Some(json!({"device": "d1"})),
        ),
        (Method::PUT, path("/owners/team/1"), None),
        (Method::DELETE, path("/owners/team/1"), None),
        (Method::DELETE, path("?force=true"), None),
    ]
}

/// The roles fixture with an operator "dev" limited to its own flags. It owns no flag yet.
async fn dev_fixture() -> (Api, i64, String) {
    let (api, ..) = roles_fixture().await;
    let (id, token) = api
        .key("dev", json!({"role": "operator", "own_flags": true}))
        .await;
    (api, id, token)
}

#[tokio::test]
async fn the_flag_limit_allows_changes_only_on_owned_flags() {
    let (api, dev, token) = dev_fixture().await;
    let not_owned = "this needs ownership of the flag \"new-radio\", and the key \"dev\" is limited to the flags it owns";
    for (method, path, body) in flag_changes("new-radio") {
        api.refused(&token, method, &path, body, not_owned).await;
    }

    // A flag it makes is its own, to roll out and to remove.
    api.allowed(
        &token,
        Method::POST,
        "/v1/flags",
        Some(json!({"name": "mine"})),
    )
    .await;
    for (method, path, body) in flag_changes("mine") {
        api.allowed(&token, method, &path, body).await;
    }

    // An owner added to an old flag may change it.
    api.expect(
        Method::PUT,
        &format!("/v1/flags/new-radio/owners/key/{dev}"),
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    for (method, path, body) in flag_changes("new-radio") {
        api.allowed(&token, method, &path, body).await;
    }
}

#[tokio::test]
async fn a_flag_with_no_owners_is_changed_only_by_callers_allowed_every_flag() {
    let (api, _, token) = dev_fixture().await;
    api.expect(
        Method::DELETE,
        "/v1/flags/new-radio/owners/key/1",
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    let flags = api
        .expect(Method::GET, "/v1/flags", None, StatusCode::OK)
        .await;
    assert_eq!(flags["flags"][0]["owners"], json!([]));

    let disable = "/v1/flags/new-radio/disable";
    api.refused(
        &token,
        Method::PUT,
        disable,
        None,
        "this needs ownership of the flag \"new-radio\", and the key \"dev\" is limited to the flags it owns",
    )
    .await;
    api.expect(Method::PUT, disable, None, StatusCode::NO_CONTENT)
        .await;
}

#[tokio::test]
async fn the_flag_limit_does_not_limit_reading() {
    let (api, _, token) = dev_fixture().await;
    api.set("/v1/flags/new-radio/settings/all", "on").await;
    api.set("/v1/flags/new-radio/settings/groups/beta", "off")
        .await;
    api.set("/v1/flags/new-radio/settings/devices/d1", "on")
        .await;

    let (status, flags) = api
        .call_as(Some(&token), Method::GET, "/v1/flags", None)
        .await;
    assert_eq!(status, StatusCode::OK);
    let flag = &flags["flags"][0];
    assert_eq!(flag["name"], "new-radio");
    assert_eq!(flag["owned"], false);
    assert_eq!(
        flag["owners"],
        json!([{"kind": "key", "id": 1, "name": "alice"}])
    );
    assert_eq!(
        flag["settings"],
        json!({"all_devices": "on", "groups": {"beta": "off"}, "devices": {"d1": "on"}})
    );

    let (status, devices) = api
        .call_as(Some(&token), Method::GET, "/v1/devices", None)
        .await;
    assert_eq!(status, StatusCode::OK);
    let ids: Vec<&Value> = devices["devices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|device| &device["id"])
        .collect();
    assert_eq!(ids, ["d1", "d2"]);
}

#[tokio::test]
async fn a_flag_owned_by_a_team_is_owned_by_each_member() {
    let (api, dev, token) = dev_fixture().await;
    api.expect(
        Method::PUT,
        "/v1/flags/new-radio/owners/team/1",
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    let disable = "/v1/flags/new-radio/disable";
    api.refused(
        &token,
        Method::PUT,
        disable,
        None,
        "this needs ownership of the flag \"new-radio\", and the key \"dev\" is limited to the flags it owns",
    )
    .await;

    api.expect(
        Method::PUT,
        "/v1/teams/1/members",
        Some(json!({"members": [{"kind": "key", "id": dev}]})),
        StatusCode::NO_CONTENT,
    )
    .await;

    api.allowed(&token, Method::PUT, disable, None).await;
    // The log names who acted, not the team.
    let logged = api.last_logged().await;
    assert_eq!(
        (&logged["by"], &logged["by_kind"], &logged["by_id"]),
        (&json!("dev"), &json!("key"), &json!(dev))
    );
    let (_, flags) = api
        .call_as(Some(&token), Method::GET, "/v1/flags", None)
        .await;
    assert_eq!(
        flags["flags"][0]["owners"],
        json!([
            {"kind": "key", "id": 1, "name": "alice"},
            {"kind": "team", "id": 1, "name": "radio"},
        ])
    );
    assert_eq!(flags["flags"][0]["owned"], true);
}

#[tokio::test]
async fn a_person_limited_to_their_own_flags_owns_through_a_provider_group() {
    let (api, ..) = roles_fixture().await;
    api.expect(
        Method::PUT,
        "/v1/teams/1",
        Some(json!({"name": "radio", "provider_group": "lab-team"})),
        StatusCode::NO_CONTENT,
    )
    .await;
    api.expect(
        Method::PUT,
        "/v1/flags/new-radio/owners/team/1",
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    api.person("Pat", "lab-team").await;
    api.expect(
        Method::PUT,
        "/v1/people/1/access",
        Some(json!({"role": "operator", "own_flags": true})),
        StatusCode::NO_CONTENT,
    )
    .await;
    let pat = api.session_of(1).await;

    let (status, _) = api
        .call_for(&pat, Method::PUT, "/v1/flags/new-radio/disable", None)
        .await;

    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn the_group_and_flag_limits_combine() {
    let (api, ..) = roles_fixture().await;
    let (dev, token) = api
        .key(
            "dev",
            json!({"role": "operator", "groups": ["lab"], "own_flags": true}),
        )
        .await;
    api.create_flag("other").await;
    api.expect(
        Method::PUT,
        &format!("/v1/flags/new-radio/owners/key/{dev}"),
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    let on = || Some(json!({"value": "on"}));

    api.allowed(
        &token,
        Method::PUT,
        "/v1/flags/new-radio/settings/groups/lab",
        on(),
    )
    .await;
    api.refused(
        &token,
        Method::PUT,
        "/v1/flags/other/settings/groups/lab",
        on(),
        "this needs ownership of the flag \"other\", and the key \"dev\" is limited to the flags it owns",
    )
    .await;
    api.refused(
        &token,
        Method::PUT,
        "/v1/flags/new-radio/settings/groups/beta",
        on(),
        "this needs the group \"beta\", and the key \"dev\" is limited to \"lab\"",
    )
    .await;
    let beyond =
        "this needs a role not limited to groups, and the key \"dev\" is limited to \"lab\"";
    for (method, path, body) in [
        (Method::PUT, "/v1/flags/new-radio/settings/all", on()),
        (Method::PUT, "/v1/flags/new-radio/disable", None),
        (Method::PUT, "/v1/flags/new-radio/limits", Some(json!({}))),
        (Method::PUT, "/v1/flags/new-radio/owners/team/1", None),
        (Method::DELETE, "/v1/flags/new-radio", None),
    ] {
        api.refused(&token, method, path, body, beyond).await;
    }
}

#[tokio::test]
async fn an_owner_that_does_not_fit_is_refused_and_a_revoked_one_stays_listed() {
    let (api, ..) = roles_fixture().await;
    let (gone, _) = api.key("gone", json!({"role": "operator"})).await;
    let owners = "/v1/flags/new-radio/owners";
    // Key 8 is the connector key.
    for (method, path, status, sentence) in [
        (
            Method::PUT,
            format!("{owners}/key/8"),
            StatusCode::BAD_REQUEST,
            "the key 8 is a connector key, which can't own a flag or join a team",
        ),
        (
            Method::PUT,
            format!("{owners}/key/99"),
            StatusCode::NOT_FOUND,
            "no key has the ID 99",
        ),
        (
            Method::PUT,
            format!("{owners}/person/99"),
            StatusCode::NOT_FOUND,
            "no person has the ID 99",
        ),
        (
            Method::PUT,
            format!("{owners}/team/99"),
            StatusCode::NOT_FOUND,
            "no team has the ID 99",
        ),
        (
            Method::DELETE,
            format!("{owners}/team/1"),
            StatusCode::NOT_FOUND,
            "the team 1 does not own the flag \"new-radio\"",
        ),
        (
            Method::PUT,
            "/v1/flags/nowhere/owners/team/1".to_owned(),
            StatusCode::NOT_FOUND,
            "no flag is named \"nowhere\"",
        ),
    ] {
        let answer = api.expect(method.clone(), &path, None, status).await;
        assert_eq!(answer["error"], sentence, "{method} {path}");
    }

    // Adding twice changes nothing.
    for _ in 0..2 {
        api.expect(
            Method::PUT,
            &format!("{owners}/key/{gone}"),
            None,
            StatusCode::NO_CONTENT,
        )
        .await;
    }
    let logged = api.last_logged().await;
    assert_eq!(
        (&logged["action"], &logged["detail"]),
        (
            &json!("add_owner"),
            &json!({"flag": "new-radio", "kind": "key", "id": gone, "name": "gone"})
        )
    );
    api.expect(
        Method::DELETE,
        &format!("/v1/keys/{gone}"),
        None,
        StatusCode::NO_CONTENT,
    )
    .await;

    let flags = api
        .expect(Method::GET, "/v1/flags", None, StatusCode::OK)
        .await;
    assert_eq!(
        flags["flags"][0]["owners"],
        json!([
            {"kind": "key", "id": 1, "name": "alice"},
            {"kind": "key", "id": gone, "name": "gone"},
        ])
    );
    api.expect(
        Method::DELETE,
        &format!("{owners}/key/{gone}"),
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    assert_eq!(api.last_logged().await["action"], "remove_owner");
}

#[tokio::test]
async fn a_team_that_is_a_flags_only_owner_cannot_be_deleted() {
    let (api, ..) = roles_fixture().await;
    api.expect(
        Method::PUT,
        "/v1/flags/new-radio/owners/team/1",
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    api.expect(
        Method::DELETE,
        "/v1/flags/new-radio/owners/key/1",
        None,
        StatusCode::NO_CONTENT,
    )
    .await;

    let refused = api
        .expect(Method::DELETE, "/v1/teams/1", None, StatusCode::CONFLICT)
        .await;
    assert_eq!(
        refused["error"],
        "the team \"radio\" is the only owner of the flags \"new-radio\": give them other owners first"
    );

    api.expect(
        Method::PUT,
        "/v1/flags/new-radio/owners/key/1",
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    api.expect(Method::DELETE, "/v1/teams/1", None, StatusCode::NO_CONTENT)
        .await;
    assert_eq!(
        api.last_logged().await["detail"],
        json!({"id": 1, "name": "radio"})
    );
    let flags = api
        .expect(Method::GET, "/v1/flags", None, StatusCode::OK)
        .await;
    assert_eq!(
        flags["flags"][0]["owners"],
        json!([{"kind": "key", "id": 1, "name": "alice"}])
    );
}

#[tokio::test]
async fn teams_are_made_renamed_and_given_members_and_logged() {
    let api = Api::new().await;
    let created = api
        .expect(
            Method::POST,
            "/v1/teams",
            Some(json!({"name": "radio"})),
            StatusCode::CREATED,
        )
        .await;
    assert_eq!(
        created,
        json!({"id": 1, "name": "radio", "provider_group": null, "members": []})
    );
    api.person("Pat", "lab-team").await;

    api.expect(
        Method::PUT,
        "/v1/teams/1",
        Some(json!({"name": "modem", "provider_group": "modem-devs"})),
        StatusCode::NO_CONTENT,
    )
    .await;
    assert_eq!(api.last_logged().await["action"], "edit_team");
    api.expect(
        Method::PUT,
        "/v1/teams/1/members",
        Some(json!({"members": [{"kind": "key", "id": 1}, {"kind": "person", "id": 1}]})),
        StatusCode::NO_CONTENT,
    )
    .await;

    let logged = api.last_logged().await;
    assert_eq!(logged["action"], "set_team_members");
    assert_eq!(logged["detail"]["name"], "modem");
    let listed = api
        .expect(Method::GET, "/v1/teams", None, StatusCode::OK)
        .await;
    assert_eq!(
        listed,
        json!({"teams": [{
            "id": 1, "name": "modem", "provider_group": "modem-devs",
            "members": [
                {"kind": "key", "id": 1, "name": "alice", "by_hand": true, "from_provider": false},
                {"kind": "person", "id": 1, "name": "Pat", "by_hand": true, "from_provider": false},
            ],
        }]})
    );

    api.expect(
        Method::POST,
        "/v1/teams",
        Some(json!({"name": "lab"})),
        StatusCode::CREATED,
    )
    .await;
    let name = |name: &str| Some(json!({"name": name}));
    let members = |kind: &str, id: i64| Some(json!({"members": [{"kind": kind, "id": id}]}));
    for (method, path, body, status, sentence) in [
        (
            Method::POST,
            "/v1/teams",
            name(" "),
            StatusCode::BAD_REQUEST,
            "a team needs a name",
        ),
        (
            Method::POST,
            "/v1/teams",
            Some(json!({"name": "x", "provider_group": ""})),
            StatusCode::BAD_REQUEST,
            "a provider group needs a name; leave it out for a team linked to none",
        ),
        (
            Method::POST,
            "/v1/teams",
            name("modem"),
            StatusCode::CONFLICT,
            "a team named \"modem\" already exists",
        ),
        (
            Method::PUT,
            "/v1/teams/2",
            name("modem"),
            StatusCode::CONFLICT,
            "a team named \"modem\" already exists",
        ),
        (
            Method::PUT,
            "/v1/teams/9",
            name("x"),
            StatusCode::NOT_FOUND,
            "no team has the ID 9",
        ),
        (
            Method::DELETE,
            "/v1/teams/9",
            None,
            StatusCode::NOT_FOUND,
            "no team has the ID 9",
        ),
        (
            Method::PUT,
            "/v1/teams/9/members",
            members("key", 1),
            StatusCode::NOT_FOUND,
            "no team has the ID 9",
        ),
        (
            Method::PUT,
            "/v1/teams/1/members",
            members("team", 2),
            StatusCode::BAD_REQUEST,
            "a team's members are keys and people",
        ),
        (
            Method::PUT,
            "/v1/teams/1/members",
            members("key", 9),
            StatusCode::NOT_FOUND,
            "no key has the ID 9",
        ),
    ] {
        let answer = api.expect(method.clone(), path, body, status).await;
        assert_eq!(answer["error"], sentence, "{method} {path}");
    }
}

#[tokio::test]
async fn device_settings_in_the_flag_list_need_devices_read() {
    let (api, ..) = roles_fixture().await;
    api.set("/v1/flags/new-radio/settings/devices/d1", "on")
        .await;
    api.role("setter", &["flags.set"]).await;
    let (_, token) = api.key("setter", json!({"role": "setter"})).await;

    let (_, flags) = api
        .call_as(Some(&token), Method::GET, "/v1/flags", None)
        .await;

    assert_eq!(flags["flags"][0]["settings"]["devices"], json!({}));
}

#[tokio::test]
async fn a_person_mapped_to_a_role_that_does_not_exist_is_refused() {
    let api = Api::new().await;
    let identity = Identity {
        subject: "sub".to_owned(),
        name: "Sam".to_owned(),
        groups: vec!["devs".to_owned()],
    };
    let map = [Mapping {
        provider_group: "devs".to_owned(),
        role: Role::Custom("rollout".to_owned()),
        groups: None,
        own_flags: true,
        project: None,
    }];
    let mut connection = api.pool.acquire().await.unwrap();
    let sam = people::sign_in(
        &mut connection,
        "https://id.example",
        &identity,
        &map,
        START,
    )
    .await
    .unwrap();
    drop(connection);

    let caller = api.session_of(sam).await;
    let (status, answer) = api.call_for(&caller, Method::GET, "/v1/flags", None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(
        answer["error"],
        "this needs a role, and the person \"Sam\" has the role \"rollout\", which does not exist: an admin makes it or gives another"
    );

    // Once an admin makes the role, the person has it.
    api.role("rollout", &["flags.create"]).await;
    let caller = api.session_of(sam).await;
    let (status, _) = api
        .call_for(
            &caller,
            Method::POST,
            "/v1/flags",
            Some(json!({"name": "mine"})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert!(caller.own_flags);

    // The person who made the flag owns it, not the key that happens to share their ID.
    let flags = api
        .expect(Method::GET, "/v1/flags", None, StatusCode::OK)
        .await;
    assert_eq!(
        flags["flags"][0]["owners"],
        json!([{"kind": "person", "id": sam, "name": "Sam"}])
    );
}

// Percentage rollout: IOF-57, IOF-180 to IOF-185. See design/percentage.md.

const ALL: &str = "/v1/flags/new_ui/settings/all";
const LAB: &str = "/v1/flags/new_ui/settings/groups/lab";

/// The flag `new_ui` and the devices `d1` to `d10`, which all declare it, with `d1`, `d6`
/// and `d10` in the group `lab`. Their buckets of `new_ui` are 29, 13, 26, 28, 6, 66, 30,
/// 2, 14 and 73 (see tests/resolve.rs).
async fn fleet() -> Api {
    let api = Api::new().await;
    api.create_flag("new_ui").await;
    for n in 1..=10 {
        api.device(&format!("d{n}"), "1.0.0", "A", &["new_ui"], Vec::new())
            .await;
    }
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
        Some(json!({"devices": ["d1", "d6", "d10"]})),
        StatusCode::NO_CONTENT,
    )
    .await;
    api
}

/// The devices IoF wants to run `new_ui`, in ID order.
async fn on_devices(api: &Api) -> Vec<String> {
    let listed = api
        .expect(Method::GET, "/v1/devices", None, StatusCode::OK)
        .await;
    listed["devices"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|device| device["flags"][0]["resolution"] == "on")
        .map(|device| device["id"].as_str().unwrap().to_owned())
        .collect()
}

/// The one flag of the flag list with its counts, as `token` sees it.
async fn listed_flag(api: &Api, token: &str) -> Value {
    let (status, listed) = api
        .call_as(Some(token), Method::GET, "/v1/flags?counts=true", None)
        .await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    listed["flags"][0].clone()
}

/// IOF-57, IOF-181, IOF-182: set, raise and lower, for all devices.
#[tokio::test]
async fn a_percentage_for_all_devices_is_set_raised_and_lowered() {
    let api = fleet().await;

    api.set(ALL, "14%").await;
    assert_eq!(on_devices(&api).await, ["d2", "d5", "d8"]);

    api.set(ALL, "30%").await;
    assert_eq!(
        on_devices(&api).await,
        ["d1", "d2", "d3", "d4", "d5", "d8", "d9"]
    );
    let flag = listed_flag(&api, &api.alice).await;
    assert_eq!(flag["settings"]["all_devices"], "30%");
    assert_eq!(
        flag["rollouts"],
        json!({"all_devices": {"in": 7, "devices": 10}, "groups": {}})
    );
    // A group's setting decides for its devices, which the percentage then does not pick.
    api.set(LAB, "off").await;
    assert_eq!(
        listed_flag(&api, &api.alice).await["rollouts"]["all_devices"],
        json!({"in": 6, "devices": 7})
    );
    api.set(LAB, "unset").await;

    api.set(ALL, "7%").await;
    assert_eq!(on_devices(&api).await, ["d5", "d8"]);

    api.set(ALL, "100%").await;
    assert_eq!(on_devices(&api).await.len(), 10);
    api.set(ALL, "0%").await;
    assert!(on_devices(&api).await.is_empty());
}

/// IOF-57, IOF-9 to IOF-11: for each device of its target a percentage comes to on or
/// off, and that counts as the target's setting.
#[tokio::test]
async fn a_percentage_counts_as_its_targets_setting_at_each_level() {
    let api = fleet().await;

    // The group's 30% takes d1 and leaves d6 and d10 off, over all devices' on.
    api.set(ALL, "on").await;
    api.set(LAB, "30%").await;
    let d6 = api.flag_on_device("d6", "new_ui").await;
    assert_eq!(
        (&d6["resolution"], &d6["level"]),
        (&json!("off"), &json!("group"))
    );
    let d1 = api.flag_on_device("d1", "new_ui").await;
    assert_eq!(
        (&d1["resolution"], &d1["level"]),
        (&json!("on"), &json!("group"))
    );

    // A device's own setting overrides the percentage.
    api.set("/v1/flags/new_ui/settings/devices/d6", "on").await;
    assert_eq!(api.flag_on_device("d6", "new_ui").await["resolution"], "on");

    // A group's percentage that leaves d10 out leaves it to its other groups: beta's on.
    api.expect(
        Method::POST,
        "/v1/groups",
        Some(json!({"name": "beta"})),
        StatusCode::CREATED,
    )
    .await;
    api.expect(
        Method::PUT,
        "/v1/groups/beta/devices",
        Some(json!({"devices": ["d10"]})),
        StatusCode::NO_CONTENT,
    )
    .await;
    api.set("/v1/flags/new_ui/settings/groups/beta", "on").await;
    assert_eq!(
        api.flag_on_device("d10", "new_ui").await["resolution"],
        "on"
    );
    // Groups that disagree give off (IOF-11).
    api.set(LAB, "off").await;
    assert_eq!(
        api.flag_on_device("d10", "new_ui").await["resolution"],
        "off"
    );
    api.set(LAB, "74%").await;
    assert_eq!(
        api.flag_on_device("d10", "new_ui").await["resolution"],
        "on"
    );

    // All devices' percentage applies to a device no group or device setting covers.
    api.set(ALL, "14%").await;
    let d5 = api.flag_on_device("d5", "new_ui").await;
    assert_eq!(
        (&d5["resolution"], &d5["level"]),
        (&json!("on"), &json!("all_devices"))
    );
    assert_eq!(
        api.flag_on_device("d7", "new_ui").await["resolution"],
        "off"
    );
}

/// IOF-57: a group's percentage leaves a member it does not take in to its other groups, in
/// what the device list, the flag list's counts and a preview say. A member no group turns
/// the flag on for is off, whatever all devices say.
#[tokio::test]
async fn a_groups_percentage_leaves_the_members_it_does_not_take_in_to_their_other_groups() {
    let api = fleet().await;
    api.expect(
        Method::POST,
        "/v1/groups",
        Some(json!({"name": "employees"})),
        StatusCode::CREATED,
    )
    .await;
    api.expect(
        Method::PUT,
        "/v1/groups/employees/devices",
        Some(json!({"devices": ["d2", "d6"]})),
        StatusCode::NO_CONTENT,
    )
    .await;
    // Lab's 30% takes in d1 and leaves out d6 and d10.
    api.set(ALL, "on").await;
    api.set(LAB, "30%").await;

    // Turning employees on turns on d6, the member of lab its percentage leaves out.
    let change = json!({"change": "set", "value": "on", "group": "employees"});
    let previewed = api
        .expect(
            Method::POST,
            "/v1/flags/new_ui/preview",
            Some(change),
            StatusCode::OK,
        )
        .await;
    assert_eq!(previewed["effect"]["turns_on"], 1, "{previewed}");
    assert_eq!(previewed["effect"]["turns_off"], 0, "{previewed}");
    api.set("/v1/flags/new_ui/settings/groups/employees", "on")
        .await;

    // d10 is taken in by none of its groups, so all devices' on does not reach it.
    assert_eq!(
        on_devices(&api).await,
        ["d1", "d2", "d3", "d4", "d5", "d6", "d7", "d8", "d9"]
    );
    let d6 = api.flag_on_device("d6", "new_ui").await;
    assert_eq!(
        (&d6["resolution"], &d6["level"]),
        (&json!("on"), &json!("group"))
    );
    let d10 = api.flag_on_device("d10", "new_ui").await;
    assert_eq!(
        (&d10["resolution"], &d10["level"]),
        (&json!("off"), &json!("group"))
    );
    let flag = listed_flag(&api, &api.alice).await;
    assert_eq!(flag["counts"]["on_for"], 9, "{flag}");
    assert_eq!(
        flag["rollouts"]["groups"]["lab"],
        json!({"in": 1, "devices": 3})
    );

    // Lab at 0% is not off: employees still turn d6 on.
    api.set(LAB, "0%").await;
    let flag = listed_flag(&api, &api.alice).await;
    assert_eq!(flag["counts"]["on_for"], 8, "{flag}");
    assert_eq!(api.flag_on_device("d6", "new_ui").await["resolution"], "on");
}

/// A group's count is of its members, one that has not checked in included.
#[tokio::test]
async fn the_flag_list_counts_how_many_devices_a_percentage_takes_in() {
    let api = fleet().await;
    api.expect(
        Method::PUT,
        "/v1/groups/lab/devices",
        Some(json!({"devices": ["d1", "d6", "d10", "d5", "never-seen"]})),
        StatusCode::NO_CONTENT,
    )
    .await;
    api.set(LAB, "0%").await;
    assert_eq!(
        listed_flag(&api, &api.alice).await["rollouts"],
        json!({"all_devices": null, "groups": {"lab": {"in": 0, "devices": 5}}})
    );
    api.set(LAB, "100%").await;
    assert_eq!(
        listed_flag(&api, &api.alice).await["rollouts"]["groups"]["lab"],
        json!({"in": 5, "devices": 5})
    );
    // On and off are no percentage, so there is nothing to count.
    api.set(LAB, "on").await;
    assert_eq!(listed_flag(&api, &api.alice).await.get("rollouts"), None);
}

/// A percentage set before any device checked in counts none of none.
#[tokio::test]
async fn a_percentage_on_a_target_with_no_device_counts_none() {
    let api = Api::new().await;
    api.create_flag("new_ui").await;
    api.set(ALL, "50%").await;

    assert_eq!(
        listed_flag(&api, &api.alice).await["rollouts"],
        json!({"all_devices": {"in": 0, "devices": 0}, "groups": {}})
    );
}

/// A count says how many devices there are, so a caller counts only those it reads.
#[tokio::test]
async fn a_caller_counts_only_the_devices_it_reads() {
    let api = fleet().await;
    api.set(ALL, "30%").await;
    api.set(LAB, "30%").await;
    api.role("setter", &["flags.set"]).await;
    let mut tokens = Vec::new();
    for key in [
        json!({"name": "lab-viewer", "kind": "operator", "role": "viewer", "groups": ["lab"]}),
        json!({"name": "blind", "kind": "operator", "role": "setter"}),
    ] {
        let created = api
            .expect(Method::POST, "/v1/keys", Some(key), StatusCode::CREATED)
            .await;
        tokens.push(created["key"].as_str().unwrap().to_owned());
    }

    // Of lab's d1, d6 and d10, 30% takes in d1 alone.
    assert_eq!(
        listed_flag(&api, &tokens[0]).await["rollouts"],
        // Lab's setting decides for each of them, so all devices' percentage for none.
        json!({
            "all_devices": {"in": 0, "devices": 0},
            "groups": {"lab": {"in": 1, "devices": 3}},
        })
    );
    let blind = listed_flag(&api, &tokens[1]).await;
    assert_eq!(blind["settings"]["all_devices"], "30%");
    assert_eq!(blind.get("rollouts"), None);
}

/// A preview tells a caller limited to groups only of the devices it reaches (IOF-320).
#[tokio::test]
async fn a_preview_counts_only_the_devices_a_limited_caller_reaches() {
    let api = fleet().await;
    let key = json!({"name": "lab-operator", "kind": "operator", "role": "operator",
        "groups": ["lab"]});
    let created = api
        .expect(Method::POST, "/v1/keys", Some(key), StatusCode::CREATED)
        .await;
    let token = created["key"].as_str().unwrap();

    let change = json!({"change": "set", "value": "on", "group": "lab"});
    let (status, previewed) = api
        .call_as(
            Some(token),
            Method::POST,
            "/v1/flags/new_ui/preview",
            Some(change),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{previewed}");
    // Of the ten devices that declare it, the key reaches lab's d1, d6 and d10.
    assert_eq!(
        previewed["effect"],
        json!({"turns_on": 3, "turns_off": 0, "reverted": 0, "on_trial": 0,
            "not_yet_reported": 0, "declaring": 3,
            "versions": [{"firmware_version": "1.0.0", "devices": 3}],
            "kept_off_now": [{"by": "no_setting", "devices": 3}], "kept_off_after": []})
    );
}

/// A percentage is for all devices or a group (IOF-57).
#[tokio::test]
async fn a_percentage_for_one_device_is_refused() {
    let api = fleet().await;

    let (status, answer) = api
        .call(
            Method::PUT,
            "/v1/flags/new_ui/settings/devices/d1",
            Some(json!({"value": "50%"})),
        )
        .await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        answer["error"],
        "a percentage is for all devices or a group, not for one device"
    );
    assert_eq!(
        listed_flag(&api, &api.alice).await["settings"]["devices"],
        json!({})
    );
}

/// IOF-184: the permission and limits of setting the flag for that target.
#[tokio::test]
async fn a_percentage_needs_what_setting_the_flag_for_its_target_needs() {
    let api = fleet().await;
    api.expect(
        Method::POST,
        "/v1/groups",
        Some(json!({"name": "beta"})),
        StatusCode::CREATED,
    )
    .await;
    api.role("setter", &["flags.set"]).await;
    api.role("everyone", &["flags.set-all"]).await;
    let allowed = StatusCode::NO_CONTENT;
    let refused = StatusCode::FORBIDDEN;
    // The key's access, whether it owns new_ui, then the answers for the group lab, the
    // group beta and all devices.
    let cases = [
        (
            "a",
            json!({"role": "setter"}),
            false,
            [allowed, allowed, refused],
        ),
        (
            "b",
            json!({"role": "everyone"}),
            false,
            [refused, refused, allowed],
        ),
        (
            "c",
            json!({"role": "viewer"}),
            false,
            [refused, refused, refused],
        ),
        (
            "d",
            json!({"role": "operator", "groups": ["lab"]}),
            false,
            [allowed, refused, refused],
        ),
        (
            "e",
            json!({"role": "operator", "own_flags": true}),
            false,
            [refused, refused, refused],
        ),
        (
            "f",
            json!({"role": "operator", "own_flags": true}),
            true,
            [allowed, allowed, allowed],
        ),
        // Both limits: each one refuses what the other allows (IOF-174).
        (
            "g",
            json!({"role": "operator", "groups": ["lab"], "own_flags": true}),
            true,
            [allowed, refused, refused],
        ),
        (
            "h",
            json!({"role": "operator", "groups": ["lab"], "own_flags": true}),
            false,
            [refused, refused, refused],
        ),
    ];
    for (name, access, owns, expected) in cases {
        let (id, token) = api.key(name, access).await;
        if owns {
            api.expect(
                Method::PUT,
                &format!("/v1/flags/new_ui/owners/key/{id}"),
                None,
                StatusCode::NO_CONTENT,
            )
            .await;
        }
        for (path, status) in [LAB, "/v1/flags/new_ui/settings/groups/beta", ALL]
            .into_iter()
            .zip(expected)
        {
            let (got, answer) = api
                .call_as(
                    Some(&token),
                    Method::PUT,
                    path,
                    Some(json!({"value": "10%"})),
                )
                .await;
            assert_eq!(got, status, "{name} {path}: {answer}");
        }
    }
}

/// IOF-185: each change to a percentage is logged with who made it and when.
#[tokio::test]
async fn each_change_to_a_percentage_is_logged() {
    let api = fleet().await;
    for (path, value) in [
        (ALL, "10%"),
        (ALL, "50%"),
        (LAB, "20%"),
        (ALL, "5%"),
        (ALL, "unset"),
    ] {
        api.clock.fetch_add(1000, Ordering::SeqCst);
        api.set(path, value).await;
        let entry = api.last_logged().await;
        let scope = if path == ALL {
            json!({"flag": "new_ui", "scope": "all", "value": value})
        } else {
            json!({"flag": "new_ui", "scope": "group", "group": "lab", "value": value})
        };
        assert_eq!(entry["action"], "set_setting");
        assert_eq!(entry["detail"], scope);
        assert_eq!(entry["by"], "alice");
        assert_eq!(entry["at"], api.clock.load(Ordering::SeqCst));
    }
}

/// A percentage is a setting, so enabling the flag clears it as it clears on and off (IOF-71), and
/// keeps it when the operator keeps settings on enable (IOF-72).
#[tokio::test]
async fn enabling_treats_a_percentage_as_any_setting() {
    for (restore, expected) in [(false, Value::Null), (true, json!("100%"))] {
        let api = Api::with_restore_on_enable(restore).await;
        api.create_flag("new_ui").await;
        api.set(ALL, "100%").await;
        for method in [Method::PUT, Method::DELETE] {
            api.expect(
                method,
                "/v1/flags/new_ui/disable",
                None,
                StatusCode::NO_CONTENT,
            )
            .await;
        }
        assert_eq!(
            listed_flag(&api, &api.alice).await["settings"]["all_devices"],
            expected
        );
    }
}

/// The values `key` of the items of `list` in an answer.
fn column<'a>(answer: &'a Value, list: &str, key: &str) -> Vec<&'a Value> {
    let items = answer[list]
        .as_array()
        .unwrap_or_else(|| panic!("no {list}: {answer}"));
    items.iter().map(|item| &item[key]).collect()
}

impl Api {
    async fn get(&self, path: &str) -> Value {
        self.expect(Method::GET, path, None, StatusCode::OK).await
    }

    /// Reads every page of `path`, which holds a query, and returns each page's `key`s
    /// after checking that every page gives the same total.
    async fn pages(&self, path: &str, list: &str, key: &str, total: u64) -> Vec<Vec<Value>> {
        let mut pages = Vec::new();
        let mut cursor = String::new();
        loop {
            let answer = self.get(&format!("{path}{cursor}")).await;
            assert_eq!(answer["total"], total, "{path}: {answer}");
            pages.push(column(&answer, list, key).into_iter().cloned().collect());
            match answer["next_cursor"].as_str() {
                Some(next) => cursor = format!("&cursor={next}"),
                None => return pages,
            }
        }
    }
}

/// Five devices: d1 and d2 in "lab", d3 reverted a flag, d4 refused its set.
async fn listed_fleet() -> Api {
    let api = Api::new().await;
    api.create_flag("new_ui").await;
    api.device("d1", "1.0.0", "A", &["new_ui"], vec![]).await;
    api.device("d2", "2.0.0", "B", &["new_ui"], vec![]).await;
    let states = vec![reverted("new_ui", 1)];
    api.device("d3", "1.0.0", "B", &["new_ui"], states).await;
    api.device("d4", "2.0.0", "A", &["new_ui"], vec![]).await;
    api.device("e5", "3.0.0", "C", &[], vec![]).await;
    sqlx::query(
        "INSERT INTO device_sets (device_id, number, content_hash, bytes, key_id,
             refusal_reason, project)
         VALUES ('d4', 1, $1, $1, 1, 'signature', 'default')",
    )
    .bind(vec![0_u8; 32])
    .execute(&api.pool)
    .await
    .unwrap();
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
    api.expect(
        Method::POST,
        "/v1/fields",
        Some(json!({"on": "device", "name": "site"})),
        StatusCode::CREATED,
    )
    .await;
    api.expect(
        Method::PUT,
        "/v1/devices/d2/fields",
        Some(json!({"fields": {"site": "north=1"}})),
        StatusCode::NO_CONTENT,
    )
    .await;
    api
}

#[tokio::test]
async fn devices_are_read_a_page_at_a_time() {
    let api = listed_fleet().await;

    let pages = api.pages("/v1/devices?limit=2", "devices", "id", 5).await;
    assert_eq!(
        pages,
        [
            vec![json!("d1"), json!("d2")],
            vec![json!("d3"), json!("d4")],
            vec![json!("e5")],
        ]
    );
    let pages = api
        .pages("/v1/devices?limit=3&sort=-id", "devices", "id", 5)
        .await;
    assert_eq!(
        pages,
        [
            vec![json!("e5"), json!("d4"), json!("d3")],
            vec![json!("d2"), json!("d1")],
        ]
    );
    // Every device checked in at once, so the ID orders them across the pages.
    let pages = api
        .pages("/v1/devices?limit=4&sort=last_check_in", "devices", "id", 5)
        .await;
    assert_eq!(pages[1], [json!("e5")]);
    // A page holds each device as the whole list does.
    let page = api.get("/v1/devices?limit=1").await;
    let whole = api.get("/v1/devices").await;
    assert_eq!(page["devices"][0], whole["devices"][0]);
    assert_eq!(whole.get("total"), None);
    assert_eq!(whole.get("next_cursor"), None);
}

#[tokio::test]
async fn devices_are_searched_and_filtered() {
    let api = listed_fleet().await;

    let cases: &[(&str, &[&str])] = &[
        ("q=D", &["d1", "d2", "d3", "d4"]),
        ("q=3.0", &["e5"]),
        ("q=c", &["e5"]),
        ("q=%25", &[]),
        ("health=ok", &["d1", "d2", "e5"]),
        ("health=reverted", &["d3"]),
        ("health=refused", &["d4"]),
        ("firmware=1.0.0", &["d1", "d3"]),
        ("hardware=A", &["d1", "d4"]),
        ("group=lab", &["d1", "d2"]),
        ("field=site%3Dnorth%3D1", &["d2"]),
        ("field=site%3Dsouth", &[]),
        ("firmware=1.0.0&hardware=B", &["d3"]),
        // An empty parameter, as a form sends one, asks nothing.
        ("q=&health=&group=lab", &["d1", "d2"]),
    ];
    for (query, expected) in cases {
        let answer = api.get(&format!("/v1/devices?{query}")).await;
        let expected: Vec<Value> = expected.iter().map(|id| json!(id)).collect();
        let found: Vec<Value> = column(&answer, "devices", "id")
            .into_iter()
            .cloned()
            .collect();
        assert_eq!(found, expected, "{query}");
    }
}

/// Devices that revert two flags (IOF-318): r1, r2 and r4 reverted `a`, r3 and r4 `b`, and
/// c5 confirmed `a`. r1 and r3 are in "lab".
async fn reverted_fleet() -> Api {
    let api = Api::new().await;
    api.create_flag("a").await;
    api.create_flag("b").await;
    let why = |name: &str, reason: Option<RevertReason>| State {
        revert_reason: reason,
        ..reverted(name, 1)
    };
    let devices = [
        (
            "r1",
            "1.0.0",
            "A",
            vec![
                why("a", Some(RevertReason::Failure)),
                state("b", FlagState::Confirmed),
            ],
        ),
        (
            "r2",
            "1.0.0",
            "B",
            vec![why("a", Some(RevertReason::Reset))],
        ),
        (
            "r3",
            "2.0.0",
            "A",
            vec![why("b", Some(RevertReason::Failure))],
        ),
        (
            "r4",
            "1.0.0",
            "A",
            vec![why("a", None), why("b", Some(RevertReason::LostContact))],
        ),
        ("c5", "3.0.0", "C", vec![state("a", FlagState::Confirmed)]),
    ];
    for (id, firmware, hardware, states) in devices {
        api.device(id, firmware, hardware, &["a", "b"], states)
            .await;
    }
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
        Some(json!({"devices": ["r1", "r3"]})),
        StatusCode::NO_CONTENT,
    )
    .await;
    api
}

#[tokio::test]
async fn one_flags_reverted_devices_are_listed_without_another_flags() {
    let api = reverted_fleet().await;

    let cases: &[(&str, &[&str])] = &[
        ("flag=a&state=reverted", &["r1", "r2", "r4"]),
        ("flag=b&state=reverted", &["r3", "r4"]),
        ("flag=a&state=confirmed", &["c5"]),
        ("flag=a", &["c5", "r1", "r2", "r4"]),
        ("flag=a&state=reverted&hardware=A", &["r1", "r4"]),
        ("flag=a&state=reverted&q=r2", &["r2"]),
        ("flag=nothing&state=reverted", &[]),
    ];
    for (query, expected) in cases {
        let answer = api.get(&format!("/v1/devices?{query}")).await;
        let expected: Vec<Value> = expected.iter().map(|id| json!(id)).collect();
        let found: Vec<Value> = column(&answer, "devices", "id")
            .into_iter()
            .cloned()
            .collect();
        assert_eq!(found, expected, "{query}");
    }
    let pages = api
        .pages(
            "/v1/devices?flag=a&state=reverted&limit=2",
            "devices",
            "id",
            3,
        )
        .await;
    assert_eq!(pages, [vec![json!("r1"), json!("r2")], vec![json!("r4")]]);

    for (query, sentence) in [
        (
            "flag=a&state=sick",
            "state is off, on_trial, confirmed or reverted",
        ),
        ("state=reverted", "state needs a flag"),
    ] {
        let answer = api
            .expect(
                Method::GET,
                &format!("/v1/devices?{query}"),
                None,
                StatusCode::BAD_REQUEST,
            )
            .await;
        assert_eq!(answer["error"], sentence, "{query}");
    }
}

#[tokio::test]
async fn a_flags_reverts_are_counted_by_reason_firmware_and_hardware() {
    let api = reverted_fleet().await;

    assert_eq!(
        api.get("/v1/flags/a/reverts").await,
        json!({
            "devices": 3,
            "reasons": {"reset": 1, "failure": 1, "lost_contact": 0, "not_given": 1},
            "firmware": [{"value": "1.0.0", "devices": 3}],
            "hardware": [{"value": "A", "devices": 2}, {"value": "B", "devices": 1}],
        })
    );
    assert_eq!(
        api.get("/v1/flags/b/reverts").await,
        json!({
            "devices": 2,
            "reasons": {"reset": 0, "failure": 1, "lost_contact": 1, "not_given": 0},
            "firmware": [{"value": "1.0.0", "devices": 1}, {"value": "2.0.0", "devices": 1}],
            "hardware": [{"value": "A", "devices": 2}],
        })
    );
    // The counts agree with the flag's state across devices.
    let status = api.get("/v1/flags/a/status").await;
    assert_eq!(status["reverted"]["devices"], 3);
    api.expect(
        Method::GET,
        "/v1/flags/nothing/reverts",
        None,
        StatusCode::NOT_FOUND,
    )
    .await;

    // A caller limited to "lab" counts and lists only r1 and r3.
    let limited = api
        .expect(
            Method::POST,
            "/v1/keys",
            Some(
                json!({"name": "lab admin", "kind": "operator", "role": "admin",
                        "groups": ["lab"]}),
            ),
            StatusCode::CREATED,
        )
        .await["key"]
        .as_str()
        .unwrap()
        .to_owned();
    let get = async |path: &str| {
        let (got, answer) = api.call_as(Some(&limited), Method::GET, path, None).await;
        assert_eq!(got, StatusCode::OK, "{path}: {answer}");
        answer
    };
    let reverts = get("/v1/flags/a/reverts").await;
    assert_eq!(reverts["devices"], 1);
    assert_eq!(reverts["reasons"]["failure"], 1);
    assert_eq!(
        reverts["firmware"],
        json!([{"value": "1.0.0", "devices": 1}])
    );
    let listed = get("/v1/devices?flag=a&state=reverted&limit=5").await;
    assert_eq!(column(&listed, "devices", "id"), [&json!("r1")]);
    assert_eq!(listed["total"], 1);
}

#[tokio::test]
async fn a_list_query_that_cannot_be_read_is_refused() {
    let api = listed_fleet().await;
    let cursor = api.get("/v1/devices?limit=1").await["next_cursor"]
        .as_str()
        .unwrap()
        .to_owned();

    let cases = [
        ("limit=0".to_owned(), "limit is a whole number above 0"),
        ("limit=all".to_owned(), "limit is a whole number above 0"),
        (
            "firmwre=1".to_owned(),
            "this list takes no parameter \"firmwre\"",
        ),
        (
            "sort=name".to_owned(),
            "this list sorts by id, first_check_in or last_check_in, with a leading - for \
             the other way round",
        ),
        (
            "limit=1&limit=2".to_owned(),
            "the parameter \"limit\" is given twice",
        ),
        (format!("cursor={cursor}"), "a cursor needs a limit"),
        (
            "limit=1&cursor=nonsense".to_owned(),
            "the cursor is not one this list gave for this sort",
        ),
        (
            format!("limit=1&sort=-id&cursor={cursor}"),
            "the cursor is not one this list gave for this sort",
        ),
        // `["id",1,1]`, whose values are numbers where this list places by text.
        (
            "limit=1&cursor=WyJpZCIsMSwxXQ".to_owned(),
            "the cursor is not one this list gave for this sort",
        ),
        (
            "health=sick".to_owned(),
            "health is ok, reverted or refused",
        ),
        ("field=site".to_owned(), "field is NAME=VALUE"),
    ];
    for (query, sentence) in cases {
        let answer = api
            .expect(
                Method::GET,
                &format!("/v1/devices?{query}"),
                None,
                StatusCode::BAD_REQUEST,
            )
            .await;
        assert_eq!(answer["error"], sentence, "{query}");
    }
}

#[tokio::test]
async fn a_caller_limited_to_groups_is_paged_over_only_what_it_reaches() {
    let api = listed_fleet().await;
    api.expect(
        Method::POST,
        "/v1/groups",
        Some(json!({"name": "beta"})),
        StatusCode::CREATED,
    )
    .await;
    let limited = api
        .expect(
            Method::POST,
            "/v1/keys",
            Some(
                json!({"name": "lab admin", "kind": "operator", "role": "admin",
                        "groups": ["lab"]}),
            ),
            StatusCode::CREATED,
        )
        .await["key"]
        .as_str()
        .unwrap()
        .to_owned();
    let get = async |path: &str, status: StatusCode| {
        let (got, answer) = api.call_as(Some(&limited), Method::GET, path, None).await;
        assert_eq!(got, status, "{path}: {answer}");
        answer
    };

    let first = get("/v1/devices?limit=1", StatusCode::OK).await;
    assert_eq!(column(&first, "devices", "id"), [&json!("d1")]);
    assert_eq!(first["total"], 2);
    let cursor = first["next_cursor"].as_str().unwrap();
    let second = get(
        &format!("/v1/devices?limit=1&cursor={cursor}"),
        StatusCode::OK,
    )
    .await;
    assert_eq!(column(&second, "devices", "id"), [&json!("d2")]);
    assert_eq!(second.get("next_cursor"), None);
    let refused = get("/v1/devices?health=refused", StatusCode::OK).await;
    assert_eq!(refused["devices"], json!([]));
    for path in [
        "/v1/devices?group=beta",
        "/v1/flags?group=beta",
        "/v1/groups/beta/devices",
    ] {
        let other = get(path, StatusCode::FORBIDDEN).await;
        assert_eq!(
            other["error"],
            "this needs the group \"beta\", and the key \"lab admin\" is limited to \"lab\"",
            "{path}"
        );
    }
    let groups = get("/v1/groups?limit=5", StatusCode::OK).await;
    assert_eq!(column(&groups, "groups", "name"), [&json!("lab")]);
    assert_eq!(groups["total"], 1);
    // Alice reaches every device, so is not among the keys this one manages.
    let keys = get("/v1/keys?limit=5", StatusCode::OK).await;
    assert_eq!(column(&keys, "keys", "name"), [&json!("lab admin")]);
    assert_eq!(keys["total"], 1);
    api.person("Ann", "iof-admins").await;
    api.person("Bo", "lab-team").await;
    let people = get("/v1/people?limit=5", StatusCode::OK).await;
    assert_eq!(column(&people, "people", "name"), [&json!("Bo")]);
    assert_eq!(people["total"], 1);
}

#[tokio::test]
async fn flags_are_searched_filtered_sorted_and_paged() {
    let api = Api::new().await;
    for (name, description) in [("beta_ui", ""), ("alpha", "The New screen"), ("gamma", "")] {
        api.clock.fetch_add(1000, Ordering::SeqCst);
        api.expect(
            Method::POST,
            "/v1/flags",
            Some(json!({"name": name, "description": description})),
            StatusCode::CREATED,
        )
        .await;
    }
    api.expect(
        Method::PUT,
        "/v1/flags/gamma/disable",
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    api.expect(
        Method::PUT,
        "/v1/flags/beta_ui/state",
        Some(json!({"state": "dropped"})),
        StatusCode::NO_CONTENT,
    )
    .await;
    api.set("/v1/flags/gamma/settings/all", "50%").await;
    let team = api
        .expect(
            Method::POST,
            "/v1/teams",
            Some(json!({"name": "screens"})),
            StatusCode::CREATED,
        )
        .await["id"]
        .clone();
    api.expect(
        Method::PUT,
        &format!("/v1/flags/alpha/owners/team/{team}"),
        None,
        StatusCode::NO_CONTENT,
    )
    .await;

    api.expect(
        Method::POST,
        "/v1/groups",
        Some(json!({"name": "lab"})),
        StatusCode::CREATED,
    )
    .await;
    api.set("/v1/flags/alpha/settings/groups/lab", "off").await;

    let pages = api.pages("/v1/flags?limit=2", "flags", "name", 3).await;
    assert_eq!(
        pages,
        [vec![json!("alpha"), json!("beta_ui")], vec![json!("gamma")]]
    );
    let pages = api
        .pages("/v1/flags?limit=2&sort=-created_at", "flags", "name", 3)
        .await;
    assert_eq!(
        pages,
        [vec![json!("gamma"), json!("alpha")], vec![json!("beta_ui")]]
    );
    let by_state = api
        .pages("/v1/flags?limit=1&sort=state", "flags", "name", 3)
        .await;
    assert_eq!(
        by_state.concat(),
        [json!("alpha"), json!("gamma"), json!("beta_ui")]
    );
    let team_owned = format!("owner=team:{team}");
    for (query, expected) in [
        ("q=new", vec!["alpha"]),
        ("q=_UI", vec!["beta_ui"]),
        ("state=dropped", vec!["beta_ui"]),
        ("disabled=true", vec!["gamma"]),
        ("disabled=false", vec!["alpha", "beta_ui"]),
        (team_owned.as_str(), vec!["alpha"]),
        ("owner=key:1", vec!["alpha", "beta_ui", "gamma"]),
        ("group=lab", vec!["alpha"]),
        ("group=other", vec![]),
    ] {
        let answer = api.get(&format!("/v1/flags?{query}")).await;
        let expected: Vec<Value> = expected.into_iter().map(|name| json!(name)).collect();
        let found: Vec<Value> = column(&answer, "flags", "name")
            .into_iter()
            .cloned()
            .collect();
        assert_eq!(found, expected, "{query}");
    }
    // A page holds each flag as the whole list does.
    let page = api.get("/v1/flags?q=gamma&limit=1").await;
    let whole = api.get("/v1/flags").await;
    assert_eq!(page["flags"][0], whole["flags"][2]);
    for (query, sentence) in [
        ("state=gone", "state is active, kept or dropped"),
        ("disabled=yes", "disabled is true or false"),
        (
            "owner=alice",
            "owner is KIND:ID, with a kind of key, person, team or plugin",
        ),
    ] {
        let answer = api
            .expect(
                Method::GET,
                &format!("/v1/flags?{query}"),
                None,
                StatusCode::BAD_REQUEST,
            )
            .await;
        assert_eq!(answer["error"], sentence, "{query}");
    }
}

#[tokio::test]
async fn groups_keys_and_people_are_searched_sorted_and_paged() {
    let api = Api::new().await;
    for name in ["site-b", "lab", "site-a"] {
        api.clock.fetch_add(1000, Ordering::SeqCst);
        api.expect(
            Method::POST,
            "/v1/groups",
            Some(json!({"name": name})),
            StatusCode::CREATED,
        )
        .await;
        api.create_key(name, "connector").await;
    }
    for name in ["Cy", "ann", "Bo"] {
        api.person(name, "iof-admins").await;
    }

    let pages = api.pages("/v1/groups?limit=2", "groups", "name", 3).await;
    assert_eq!(
        pages,
        [vec![json!("lab"), json!("site-a")], vec![json!("site-b")]]
    );
    let pages = api
        .pages(
            "/v1/groups?limit=1&q=SITE&sort=-created_at",
            "groups",
            "name",
            2,
        )
        .await;
    assert_eq!(pages, [[json!("site-a")], [json!("site-b")]]);
    // A page of groups holds each one's own devices.
    for (group, devices) in [
        ("lab", json!(["dev-9"])),
        ("site-a", json!(["dev-2", "dev-1"])),
    ] {
        let path = format!("/v1/groups/{group}/devices");
        api.expect(
            Method::PUT,
            &path,
            Some(json!({"devices": devices})),
            StatusCode::NO_CONTENT,
        )
        .await;
    }
    let found = api.get("/v1/groups?limit=5&q=site").await;
    let devices: Vec<&Value> = found["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| &group["devices"])
        .collect();
    assert_eq!(devices, [&json!(["dev-1", "dev-2"]), &json!([])]);

    let pages = api.pages("/v1/keys?limit=3", "keys", "name", 4).await;
    assert_eq!(pages[1], [json!("site-a")]);
    let pages = api
        .pages("/v1/keys?limit=1&q=site&sort=name", "keys", "name", 2)
        .await;
    assert_eq!(pages, [[json!("site-a")], [json!("site-b")]]);
    let revoked = api.get("/v1/keys?q=lab").await["keys"][0]["id"].clone();
    let path = format!("/v1/keys/{revoked}");
    api.expect(Method::DELETE, &path, None, StatusCode::NO_CONTENT)
        .await;
    for (query, expected) in [("revoked=true", 1), ("revoked=false", 3)] {
        let found = api.get(&format!("/v1/keys?limit=5&{query}")).await;
        assert_eq!(found["total"], expected, "{query}");
        for key in found["keys"].as_array().unwrap() {
            assert_eq!(key["id"] == revoked, query == "revoked=true", "{key}");
        }
    }
    let refused = StatusCode::BAD_REQUEST;
    let answer = api
        .expect(Method::GET, "/v1/keys?revoked=yes", None, refused)
        .await;
    assert_eq!(answer["error"], "revoked is true or false");

    let pages = api.pages("/v1/people?limit=2", "people", "name", 3).await;
    assert_eq!(pages, [vec![json!("Cy"), json!("ann")], vec![json!("Bo")]]);
    let pages = api
        .pages("/v1/people?limit=2&sort=name", "people", "name", 3)
        .await;
    assert_eq!(pages, [vec![json!("Bo"), json!("Cy")], vec![json!("ann")]]);
    let found = api.get("/v1/people?q=sub-bo").await;
    assert_eq!(column(&found, "people", "name"), [&json!("Bo")]);
}

/// Each list's sorts, with its items in that order. The items are given times and states
/// whose order is neither that of their IDs nor that of another column.
#[tokio::test]
async fn every_sort_of_every_list_orders_by_its_own_column() {
    let api = Api::new().await;
    for name in ["a", "b", "c"] {
        api.create_flag(name).await;
        api.expect(
            Method::POST,
            "/v1/groups",
            Some(json!({"name": name})),
            StatusCode::CREATED,
        )
        .await;
    }
    for name in ["zed", "bob"] {
        api.create_key(name, "connector").await;
    }
    for name in ["Cy", "ann", "Bo"] {
        api.person(name, "iof-admins").await;
    }
    for statement in [
        "UPDATE flags SET created_at = 3, state = 'dropped' WHERE name = 'a'",
        "UPDATE flags SET created_at = 1, state = 'kept' WHERE name = 'b'",
        "UPDATE flags SET created_at = 2, state = 'active' WHERE name = 'c'",
        "UPDATE groups SET created_at = 3 WHERE name = 'a'",
        "UPDATE groups SET created_at = 1 WHERE name = 'b'",
        "UPDATE groups SET created_at = 2 WHERE name = 'c'",
        "INSERT INTO devices (id, first_check_in, last_check_in)
         VALUES ('a', 3, 5), ('b', 1, 6), ('c', 2, 4)",
        "UPDATE api_keys SET created_at = 20 WHERE name = 'alice'",
        "UPDATE api_keys SET created_at = 30 WHERE name = 'zed'",
        "UPDATE api_keys SET created_at = 10 WHERE name = 'bob'",
        "UPDATE people SET first_sign_in = 30, last_sign_in = 50 WHERE name = 'Cy'",
        "UPDATE people SET first_sign_in = 10, last_sign_in = 40 WHERE name = 'ann'",
        "UPDATE people SET first_sign_in = 20, last_sign_in = 60 WHERE name = 'Bo'",
        // Each entry's time runs against its ID's place: 2, 0, 1, 2, 0, and so on.
        "UPDATE change_log SET at = (id + 1) % 3 * 100 + id",
    ] {
        sqlx::query(statement).execute(&api.pool).await.unwrap();
    }

    type Sorts<'a> = &'a [(&'a str, [&'a str; 3])];
    let lists: [(&str, &str, &str, Sorts); 5] = [
        (
            "/v1/flags",
            "flags",
            "name",
            &[
                ("name", ["a", "b", "c"]),
                ("created_at", ["b", "c", "a"]),
                ("state", ["c", "a", "b"]),
            ],
        ),
        (
            "/v1/groups",
            "groups",
            "name",
            &[("name", ["a", "b", "c"]), ("created_at", ["b", "c", "a"])],
        ),
        (
            "/v1/devices",
            "devices",
            "id",
            &[
                ("id", ["a", "b", "c"]),
                ("first_check_in", ["b", "c", "a"]),
                ("last_check_in", ["c", "a", "b"]),
            ],
        ),
        (
            "/v1/keys",
            "keys",
            "name",
            &[
                ("id", ["alice", "zed", "bob"]),
                ("name", ["alice", "bob", "zed"]),
                ("created_at", ["bob", "alice", "zed"]),
            ],
        ),
        (
            "/v1/people",
            "people",
            "name",
            &[
                ("id", ["Cy", "ann", "Bo"]),
                ("name", ["Bo", "Cy", "ann"]),
                ("first_sign_in", ["ann", "Bo", "Cy"]),
                ("last_sign_in", ["ann", "Cy", "Bo"]),
            ],
        ),
    ];
    for (path, list, key, sorts) in lists {
        for (sort, order) in sorts {
            let mut order: Vec<Value> = order.iter().map(|item| json!(item)).collect();
            for sort in [(*sort).to_owned(), format!("-{sort}")] {
                let query = format!("{path}?limit=1&sort={sort}");
                let found = api.pages(&query, list, key, 3).await.concat();
                assert_eq!(found, order, "{query}");
                order.reverse();
            }
        }
        // A sort the list takes and this table leaves out fails here.
        let names: Vec<&str> = sorts.iter().map(|(sort, _)| *sort).collect();
        assert_sorts(&api, path, &names).await;
    }

    let ids: Vec<i64> = column(&api.get("/v1/change-log").await, "entries", "id")
        .iter()
        .map(|id| id.as_i64().unwrap())
        .collect();
    let total = ids.len() as u64;
    let mut by_time = ids.clone();
    by_time.sort_by_key(|id| ((id + 1) % 3, *id));
    assert_ne!(by_time, ids);
    for (sort, mut order) in [("id", ids), ("at", by_time)] {
        for sort in [sort.to_owned(), format!("-{sort}")] {
            let query = format!("/v1/change-log?limit=2&sort={sort}");
            let found = api.pages(&query, "entries", "id", total).await.concat();
            let expected: Vec<Value> = order.iter().map(|id| json!(id)).collect();
            assert_eq!(found, expected, "{query}");
            order.reverse();
        }
    }
    assert_sorts(&api, "/v1/change-log", &["id", "at"]).await;
}

/// Asserts that the list at `path` sorts by `names` and by nothing else.
async fn assert_sorts(api: &Api, path: &str, names: &[&str]) {
    let (last, rest) = names.split_last().unwrap();
    let refused = api
        .expect(
            Method::GET,
            &format!("{path}?sort=none"),
            None,
            StatusCode::BAD_REQUEST,
        )
        .await;
    let sentence = format!(
        "this list sorts by {} or {last}, with a leading - for the other way round",
        rest.join(", ")
    );
    assert_eq!(refused["error"], sentence, "{path}");
}

#[tokio::test]
async fn the_change_log_is_searched_filtered_sorted_and_paged() {
    let api = Api::new().await;
    api.create_flag("new_ui").await;
    api.create_flag("other").await;
    api.set("/v1/flags/new_ui/settings/all", "on").await;
    api.expect(
        Method::PUT,
        "/v1/flags/other/disable",
        None,
        StatusCode::NO_CONTENT,
    )
    .await;

    let pages = api
        .pages("/v1/change-log?limit=3", "entries", "action", 4)
        .await;
    assert_eq!(
        pages,
        [
            vec![
                json!("create_flag"),
                json!("create_flag"),
                json!("set_setting")
            ],
            vec![json!("disable_flag")],
        ]
    );
    let pages = api
        .pages("/v1/change-log?limit=3&sort=-id", "entries", "action", 4)
        .await;
    assert_eq!(pages[0][0], json!("disable_flag"));
    let pages = api
        .pages(
            "/v1/change-log?limit=1&sort=-at&flag=new_ui",
            "entries",
            "action",
            2,
        )
        .await;
    assert_eq!(pages, [[json!("set_setting")], [json!("create_flag")]]);
    for (query, actions) in [
        ("flag=other", vec!["create_flag", "disable_flag"]),
        ("action=disable_flag", vec!["disable_flag"]),
        ("by=alice&action=set_setting", vec!["set_setting"]),
        ("by=ALICE", vec![]),
        ("q=SETTING", vec!["set_setting"]),
        ("q=other", vec!["create_flag", "disable_flag"]),
    ] {
        let answer = api.get(&format!("/v1/change-log?{query}")).await;
        let expected: Vec<Value> = actions.into_iter().map(|action| json!(action)).collect();
        let found: Vec<Value> = column(&answer, "entries", "action")
            .into_iter()
            .cloned()
            .collect();
        assert_eq!(found, expected, "{query}");
    }
}

#[tokio::test]
async fn a_device_removed_between_two_pages_moves_no_other_off_them() {
    let api = listed_fleet().await;
    let first = api.get("/v1/devices?limit=2").await;
    let cursor = first["next_cursor"].as_str().unwrap();
    api.expect(
        Method::DELETE,
        "/v1/devices/d1",
        None,
        StatusCode::NO_CONTENT,
    )
    .await;

    let second = api
        .get(&format!(
            "/v1/devices?limit=9223372036854775807&cursor={cursor}"
        ))
        .await;

    assert_eq!(
        column(&second, "devices", "id"),
        [&json!("d3"), &json!("d4"), &json!("e5")]
    );
    assert_eq!(second["total"], 4);
}

// Previewing a change: IOF-320. The route's place in the role table is above.

/// d1, d2 and d3 have checked in, and d1 and d2 reverted `new-radio`. The group `lab` holds
/// d1 and d9, which never checked in.
async fn fleet_to_preview() -> Api {
    let api = Api::new().await;
    api.create_flag("new-radio").await;
    api.device(
        "d1",
        "1.0.0",
        "A",
        &["new-radio"],
        vec![reverted("new-radio", 1)],
    )
    .await;
    api.device(
        "d2",
        "1.0.0",
        "A",
        &["new-radio"],
        vec![reverted("new-radio", 1)],
    )
    .await;
    api.device("d3", "1.0.0", "A", &["new-radio"], vec![]).await;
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
        Some(json!({"devices": ["d1", "d9"]})),
        StatusCode::NO_CONTENT,
    )
    .await;
    api
}

const PREVIEW: &str = "/v1/flags/new-radio/preview";

impl Api {
    async fn preview(&self, change: Value) -> Value {
        self.expect(Method::POST, PREVIEW, Some(change), StatusCode::OK)
            .await
    }

    /// What `GET` shows of the project, and the retries asked for, which no route lists.
    async fn everything(&self) -> Vec<Value> {
        let mut shown = Vec::new();
        for path in ["/v1/flags", "/v1/groups", "/v1/devices", "/v1/change-log"] {
            shown.push(self.expect(Method::GET, path, None, StatusCode::OK).await);
        }
        let retries: i64 = sqlx::query_scalar("SELECT count(*) FROM retries")
            .fetch_one(&self.pool)
            .await
            .unwrap();
        shown.push(json!(retries));
        shown
    }
}

#[tokio::test]
async fn every_kind_of_change_is_previewed_and_none_is_made() {
    let api = fleet_to_preview().await;
    let before = api.everything().await;
    // Nothing sets the flag, so it is on for no device, and d1 and d2 reverted it.
    let effect = |turns_on: u64| {
        let kept_off = match turns_on {
            0 => json!([]),
            _ => json!([{"by": "no_setting", "devices": turns_on}]),
        };
        json!({"turns_on": turns_on, "turns_off": 0, "reverted": 2, "on_trial": 0,
            "not_yet_reported": 0, "declaring": 3,
            "versions": [{"firmware_version": "1.0.0", "devices": 3}],
            "kept_off_now": kept_off, "kept_off_after": []})
    };
    let off = effect(0);
    let all = json!({"reach": "all_devices", "devices": 3, "effect": off});
    // Of the three devices, d3 alone has not reverted it.
    let on = json!({"reach": "all_devices", "devices": 3, "effect": effect(1)});

    let cases = [
        (json!({"change": "set", "value": "on"}), on.clone()),
        (json!({"change": "set", "value": "off"}), all.clone()),
        (json!({"change": "set", "value": "unset"}), all.clone()),
        (
            json!({"change": "set", "value": "100%"}),
            json!({"reach": "all_devices", "devices": 3,
                "picked": {"in": 3, "devices": 3}, "effect": effect(1)}),
        ),
        (
            json!({"change": "set", "value": "on", "group": "lab"}),
            json!({"reach": "group", "devices": 2, "effect": off}),
        ),
        (
            json!({"change": "set", "value": "0%", "group": "lab"}),
            json!({"reach": "group", "devices": 2, "picked": {"in": 0, "devices": 2},
                "effect": off}),
        ),
        (
            json!({"change": "set", "value": "on", "device": "d9"}),
            json!({"reach": "device", "devices": 1, "effect": off}),
        ),
        (
            json!({"change": "set", "value": "on", "device": "d3"}),
            json!({"reach": "device", "devices": 1, "effect": effect(1)}),
        ),
        (json!({"change": "disable"}), all.clone()),
        (
            json!({"change": "limits", "firmware": [{"exact": "1.0.0"}], "hardware": ["A"]}),
            all.clone(),
        ),
        (
            json!({"change": "retry"}),
            json!({"reach": "reverted", "devices": 2}),
        ),
        (
            json!({"change": "retry", "device": "d1"}),
            json!({"reach": "device", "devices": 1}),
        ),
        (
            json!({"change": "close", "outcome": "kept"}),
            // d1 and d2 reverted it, and keep it off.
            on.clone(),
        ),
        (
            json!({"change": "close", "outcome": "dropped"}),
            all.clone(),
        ),
        (json!({"change": "reopen"}), all.clone()),
        (
            json!({"change": "delete", "force": true}),
            json!({"reach": "all_devices", "devices": 3, "effect": off,
                "name_stays_taken": true}),
        ),
    ];
    for (change, reach) in cases {
        assert_eq!(api.preview(change.clone()).await, reach, "{change}");
    }
    assert_eq!(api.everything().await, before);

    api.expect(
        Method::PUT,
        "/v1/flags/new-radio/disable",
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    let disabled = api.everything().await;
    assert_eq!(api.preview(json!({"change": "enable"})).await, all);
    assert_eq!(api.everything().await, disabled);
}

#[tokio::test]
async fn a_retry_preview_for_a_device_counts_what_the_retry_then_reaches() {
    let api = fleet_to_preview().await;

    // d1 reverted the flag, d3 did not, and d9 never checked in.
    for (device, reached) in [("d1", 1), ("d3", 0), ("d9", 0)] {
        let previewed = api
            .preview(json!({"change": "retry", "device": device}))
            .await;
        let retried = api
            .expect(
                Method::POST,
                "/v1/flags/new-radio/retries",
                Some(json!({"device": device})),
                StatusCode::OK,
            )
            .await;
        assert_eq!(
            (previewed, &retried["retried"]),
            (
                json!({"reach": "device", "devices": reached}),
                &json!(reached)
            ),
            "{device}"
        );
    }
}

#[tokio::test]
async fn a_percentage_preview_counts_the_devices_the_percentage_then_takes_in() {
    let api = fleet_to_preview().await;

    let previewed = api.preview(json!({"change": "set", "value": "50%"})).await;
    api.set("/v1/flags/new-radio/settings/all", "50%").await;

    let flags = api.get("/v1/flags?counts=true").await;
    assert_eq!(
        previewed["picked"],
        flags["flags"][0]["rollouts"]["all_devices"]
    );
}

/// The fleet the web UI was tried with (#498): 80 devices, the group lab on for its 4, the
/// group oslo off for its 17, one device in both.
async fn eighty_devices() -> Api {
    let api = Api::new().await;
    api.create_flag("new_ui").await;
    for n in 1..=80 {
        api.device(&format!("d{n}"), "1.0.0", "A", &["new_ui"], Vec::new())
            .await;
    }
    for (group, members) in [("lab", 1..=4), ("oslo", 4..=20)] {
        api.expect(
            Method::POST,
            "/v1/groups",
            Some(json!({"name": group})),
            StatusCode::CREATED,
        )
        .await;
        let devices: Vec<String> = members.map(|n| format!("d{n}")).collect();
        api.expect(
            Method::PUT,
            &format!("/v1/groups/{group}/devices"),
            Some(json!({"devices": devices})),
            StatusCode::NO_CONTENT,
        )
        .await;
    }
    api
}

const OSLO: &str = "/v1/flags/new_ui/settings/groups/oslo";

/// IOF-320: a preview counts the devices whose flag changes, not those of its target.
#[tokio::test]
async fn a_preview_counts_the_devices_a_change_turns_on_and_off() {
    let api = eighty_devices().await;
    let preview = async |change: Value| {
        let path = "/v1/flags/new_ui/preview";
        let previewed = api.expect(Method::POST, path, Some(change), StatusCode::OK);
        let previewed = previewed.await;
        let effect = &previewed["effect"];
        (
            previewed["devices"].clone(),
            effect["turns_on"].clone(),
            effect["turns_off"].clone(),
        )
    };
    api.set(ALL, "0%").await;

    // At 0% the flag is off for all, so a group set to off changes no device.
    let off = json!({"change": "set", "value": "off", "group": "oslo"});
    assert_eq!(preview(off).await, (json!(17), json!(0), json!(0)));
    api.set(OSLO, "off").await;
    // Lab turns on for its devices but the one oslo keeps off.
    let on = json!({"change": "set", "value": "on", "group": "lab"});
    assert_eq!(preview(on).await, (json!(4), json!(3), json!(0)));
    api.set(LAB, "on").await;
    assert_eq!(on_devices(&api).await, ["d1", "d2", "d3"]);

    // 10% picks among the 60 devices no group decides for.
    let path = "/v1/flags/new_ui/preview";
    let ten = json!({"change": "set", "value": "10%"});
    let previewed = api
        .expect(Method::POST, path, Some(ten), StatusCode::OK)
        .await;
    api.set(ALL, "10%").await;
    let picked = on_devices(&api).await.len() as u64 - 3;
    assert_eq!(
        (&previewed["picked"], &previewed["effect"]["turns_on"]),
        (&json!({"in": picked, "devices": 60}), &json!(picked))
    );
    assert_eq!(previewed["effect"]["turns_off"], 0);
    assert_eq!(
        listed_flag(&api, &api.alice).await["rollouts"]["all_devices"],
        json!({"in": picked, "devices": 60})
    );

    // Turning it off for oslo, which the flag is off for, changes no device; disabling it
    // turns it off for all that have it.
    let all_off = json!({"change": "set", "value": "off", "group": "oslo"});
    assert_eq!(preview(all_off).await, (json!(17), json!(0), json!(0)));
    assert_eq!(
        preview(json!({"change": "disable"})).await,
        (json!(80), json!(0), json!(3 + picked))
    );
    // Enabling clears the settings, so it turns the flag on for none.
    api.expect(
        Method::PUT,
        "/v1/flags/new_ui/disable",
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    assert_eq!(
        preview(json!({"change": "enable"})).await,
        (json!(80), json!(0), json!(0))
    );
}

#[tokio::test]
async fn a_preview_refuses_what_the_change_would_refuse() {
    let api = fleet_to_preview().await;

    for (change, status, message) in [
        (
            json!({"change": "set", "value": "on", "group": "none"}),
            StatusCode::NOT_FOUND,
            "no group is named \"none\"",
        ),
        (
            json!({"change": "set", "value": "5%", "device": "d1"}),
            StatusCode::BAD_REQUEST,
            "a percentage is for all devices or a group, not for one device",
        ),
        (
            json!({"change": "set", "value": "on", "group": "lab", "device": "d1"}),
            StatusCode::BAD_REQUEST,
            "a setting is for a group or a device, not both",
        ),
        (
            json!({"change": "set", "value": "on", "device": ""}),
            StatusCode::BAD_REQUEST,
            "a device ID cannot be empty",
        ),
        (
            json!({"change": "enable"}),
            StatusCode::CONFLICT,
            "the flag \"new-radio\" is not disabled",
        ),
        (
            json!({"change": "unfreeze"}),
            StatusCode::CONFLICT,
            "the flag \"new-radio\" is not frozen",
        ),
        (
            json!({"change": "limits", "hardware": [""]}),
            StatusCode::BAD_REQUEST,
            "a hardware revision cannot be empty",
        ),
        (
            json!({"change": "delete"}),
            StatusCode::CONFLICT,
            "3 devices still report declaring the flag \"new-radio\", on firmware 1.0.0 (3); \
             close the flag to finish with it, or delete it with force to turn it off on them",
        ),
    ] {
        let (got, answer) = api.call(Method::POST, PREVIEW, Some(change.clone())).await;
        assert_eq!(
            (got, answer),
            (status, json!({"error": message})),
            "{change}"
        );
    }
    // A body that names no change, or says more than the change takes.
    for change in [
        json!({"change": "thaw"}),
        json!({"change": "freeze", "group": "lab"}),
        json!({"change": "disable", "group": "lab"}),
        json!({"change": "set"}),
        json!({"change": "set", "value": "on", "devices": "d1"}),
        json!({"change": "close"}),
        json!({"change": "close", "outcome": "active"}),
        json!({"change": "reopen", "outcome": "kept"}),
        json!({}),
    ] {
        let (status, answer) = api.call(Method::POST, PREVIEW, Some(change.clone())).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{change}: {answer}");
    }
    api.expect(
        Method::POST,
        "/v1/flags/none/preview",
        Some(json!({"change": "disable"})),
        StatusCode::NOT_FOUND,
    )
    .await;
}

#[tokio::test]
async fn a_preview_needs_what_the_change_needs_and_counts_what_the_caller_reaches() {
    let api = fleet_to_preview().await;
    let (_, lab) = api
        .key("lab", json!({"role": "operator", "groups": ["lab"]}))
        .await;
    api.role("blind", &["flags.set", "flags.set-all", "flags.retry"])
        .await;
    let (_, blind) = api.key("blind", json!({"role": "blind"})).await;

    api.refused(
        &lab,
        Method::POST,
        PREVIEW,
        Some(json!({"change": "disable"})),
        "this needs a role not limited to groups, and the key \"lab\" is limited to \"lab\"",
    )
    .await;
    // Of the devices that reverted the flag, the limited key reaches d1 alone.
    let (status, answer) = api
        .call_as(
            Some(&lab),
            Method::POST,
            PREVIEW,
            Some(json!({"change": "retry"})),
        )
        .await;
    assert_eq!(
        (status, answer),
        (StatusCode::OK, json!({"reach": "reverted", "devices": 1}))
    );

    // Without devices.read the reach is named and nothing is counted.
    for (change, reach) in [
        (json!({"change": "set", "value": "50%"}), "all_devices"),
        (
            json!({"change": "set", "value": "50%", "group": "lab"}),
            "group",
        ),
        (json!({"change": "retry"}), "reverted"),
        (json!({"change": "retry", "device": "d1"}), "device"),
    ] {
        let (status, answer) = api
            .call_as(Some(&blind), Method::POST, PREVIEW, Some(change))
            .await;
        assert_eq!((status, answer), (StatusCode::OK, json!({"reach": reach})));
    }
}
