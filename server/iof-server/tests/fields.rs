//! Custom fields on devices and flags, and groups defined by them (IOF-225, IOF-226,
//! IOF-237, IOF-238, IOF-240): through the operator API, and in the flag sets a check-in
//! builds. See `design/fields/v1.md`.

use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tower::ServiceExt;

use iof_protocol::report::{Declared, Full, Report};
use iof_protocol::vectors::{self, open_sign1};
use iof_server::config::SignerConfig;
use iof_server::roles::{Access, Role};
use iof_server::signer::Signer;
use iof_server::{api, database, keys, sets};

const NOW: i64 = 1_764_633_600_000;

struct Fleet {
    dir: tempfile::TempDir,
    pool: SqlitePool,
    /// The key of the admin "alice".
    alice: String,
}

impl Fleet {
    /// A server with the flag `new-radio`, and the devices "d1" and "d2", which declare it.
    async fn new() -> Self {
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
        let fleet = Self { dir, pool, alice };
        fleet
            .done(Method::POST, "/v1/flags", json!({"name": "new-radio"}))
            .await;
        fleet.check_in("d1").await;
        fleet.check_in("d2").await;
        fleet
    }

    async fn call_as(
        &self,
        token: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.call_in(None, token, method, path, body).await
    }

    async fn call_in(
        &self,
        project: Option<&str>,
        token: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let router = api::router(self.pool.clone(), false, Arc::new(|| NOW), Vec::new());
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {token}"));
        if let Some(project) = project {
            request = request.header(api::PROJECT_HEADER, project);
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
            serde_json::from_slice(&bytes).unwrap()
        };
        (status, value)
    }

    /// Makes a change as alice that must succeed.
    async fn done(&self, method: Method, path: &str, body: Value) -> Value {
        let body = (!body.is_null()).then_some(body);
        let (status, answer) = self.call_as(&self.alice, method.clone(), path, body).await;
        assert!(status.is_success(), "{method} {path}: {status} {answer}");
        answer
    }

    async fn read(&self, path: &str) -> Value {
        self.done(Method::GET, path, Value::Null).await
    }

    /// Makes a call as alice that must answer `status` with the error `sentence`.
    async fn answers(
        &self,
        method: Method,
        path: &str,
        body: Value,
        status: StatusCode,
        sentence: &str,
    ) {
        let body = (!body.is_null()).then_some(body);
        let got = self.call_as(&self.alice, method.clone(), path, body).await;
        assert_eq!(got, (status, json!({"error": sentence})), "{method} {path}");
    }

    /// An operator key with `access` (`role`, `groups`, `own_flags`).
    async fn key(&self, name: &str, access: Value) -> String {
        let mut body = access;
        body["name"] = json!(name);
        body["kind"] = json!("operator");
        let created = self.done(Method::POST, "/v1/keys", body).await;
        created["key"].as_str().unwrap().to_owned()
    }

    async fn define(&self, on: &str, name: &str) {
        self.done(Method::POST, "/v1/fields", json!({"on": on, "name": name}))
            .await;
    }

    async fn device_fields(&self, device: &str, fields: Value) {
        self.done(
            Method::PUT,
            &format!("/v1/devices/{device}/fields"),
            json!({"fields": fields}),
        )
        .await;
    }

    /// Makes `group` and defines it by `terms`.
    async fn matching(&self, group: &str, terms: Value) {
        self.done(Method::POST, "/v1/groups", json!({"name": group}))
            .await;
        self.done(
            Method::PUT,
            &format!("/v1/groups/{group}/match"),
            json!({"match": terms}),
        )
        .await;
    }

    async fn set(&self, path: &str, value: &str) {
        self.done(
            Method::PUT,
            &format!("/v1/flags/new-radio/settings/{path}"),
            json!({"value": value}),
        )
        .await;
    }

    async fn members(&self, group: &str) -> Value {
        let listed = self.read("/v1/groups").await;
        listed["groups"]
            .as_array()
            .unwrap()
            .iter()
            .find(|listed| listed["name"] == group)
            .unwrap()["devices"]
            .clone()
    }

    /// How `new-radio` resolves on `device`: the resolution and the level that decided.
    async fn resolves(&self, device: &str) -> (String, Value) {
        let shown = self.read(&format!("/v1/devices/{device}")).await;
        let flag = &shown["flags"][0];
        (
            flag["resolution"].as_str().unwrap().to_owned(),
            flag["level"].clone(),
        )
    }

    /// Checks `device` in with a full report and returns the names its set lists on.
    async fn check_in(&self, device: &str) -> Vec<String> {
        let key = self.dir.path().join("signing.pem");
        std::fs::copy(vectors::path("keys/key-1-private.pem"), &key).unwrap();
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
        let signer = Signer::open(&SignerConfig::File {
            path: key,
            key_id: 1,
        })
        .unwrap();
        let report = Report {
            version: (1, 0),
            device_id: device.to_owned(),
            sequence: 1,
            held_set: None,
            full: Some(Full {
                firmware_version: "1.0.0".to_owned(),
                hardware_revision: "A".to_owned(),
                declared: vec![Declared {
                    name: "new-radio".to_owned(),
                    restart: false,
                }],
            }),
            states: Vec::new(),
            refusal: None,
            key_ids: Some(vec![1]),
        };
        let message = sets::check_in(
            &self.pool,
            Some(&signer),
            "default",
            device,
            Some(&report),
            NOW,
        )
        .await
        .unwrap()
        .expect("the device holds no set, so it is offered one");
        // No flag here is killed, so the set names `new-radio` only when it lists it on.
        let (_, payload, _) = open_sign1(&message);
        let named = payload.windows(9).any(|bytes| bytes == b"new-radio");
        named.then(|| "new-radio".to_owned()).into_iter().collect()
    }
}

/// The reading `resolves` gives for a flag a group turned on.
fn on_by_group() -> (String, Value) {
    ("on".to_owned(), json!("group"))
}

/// The reading for a flag nothing sets.
fn unset() -> (String, Value) {
    ("off".to_owned(), Value::Null)
}

#[tokio::test]
async fn a_device_joins_and_leaves_a_field_group_as_its_fields_change() {
    let fleet = Fleet::new().await;
    fleet.define("device", "site").await;
    fleet.matching("oslo", json!({"site": "oslo"})).await;
    fleet.set("groups/oslo", "on").await;
    assert_eq!(fleet.members("oslo").await, json!([]));
    assert!(fleet.check_in("d1").await.is_empty());

    fleet.device_fields("d1", json!({"site": "oslo"})).await;

    assert_eq!(fleet.members("oslo").await, json!(["d1"]));
    assert_eq!(fleet.resolves("d1").await, on_by_group());
    assert_eq!(fleet.resolves("d2").await, unset());
    assert_eq!(fleet.check_in("d1").await, ["new-radio"]);
    assert!(fleet.check_in("d2").await.is_empty());

    fleet.device_fields("d1", json!({"site": "bergen"})).await;

    assert_eq!(fleet.members("oslo").await, json!([]));
    assert!(fleet.check_in("d1").await.is_empty());
}

#[tokio::test]
async fn a_match_holds_the_devices_that_have_every_term_exactly() {
    let fleet = Fleet::new().await;
    fleet.define("device", "site").await;
    fleet.define("device", "tier").await;
    fleet
        .matching("oslo-beta", json!({"site": "oslo", "tier": "beta"}))
        .await;

    fleet
        .device_fields("d1", json!({"site": "oslo", "tier": "beta"}))
        .await;
    fleet.device_fields("d2", json!({"site": "oslo"})).await;
    assert_eq!(fleet.members("oslo-beta").await, json!(["d1"]));

    fleet
        .device_fields("d2", json!({"site": "oslo", "tier": "Beta"}))
        .await;
    assert_eq!(fleet.members("oslo-beta").await, json!(["d1"]));

    fleet
        .device_fields("d2", json!({"site": "oslo", "tier": "beta"}))
        .await;
    assert_eq!(fleet.members("oslo-beta").await, json!(["d1", "d2"]));

    let listed = fleet.read("/v1/groups").await;
    assert_eq!(
        listed["groups"][0]["match"],
        json!({"site": "oslo", "tier": "beta"})
    );
}

#[tokio::test]
async fn a_percentage_of_a_field_group_counts_and_takes_in_its_members() {
    let fleet = Fleet::new().await;
    fleet.define("device", "site").await;
    fleet.matching("oslo", json!({"site": "oslo"})).await;
    fleet.device_fields("d1", json!({"site": "oslo"})).await;

    fleet.set("groups/oslo", "100%").await;

    let flags = fleet.read("/v1/flags").await;
    assert_eq!(
        flags["flags"][0]["rollouts"]["groups"]["oslo"],
        json!({"in": 1, "devices": 1})
    );
    assert_eq!(fleet.check_in("d1").await, ["new-radio"]);
    assert!(fleet.check_in("d2").await.is_empty());

    fleet.set("groups/oslo", "0%").await;

    assert!(fleet.check_in("d1").await.is_empty());
}

#[tokio::test]
async fn fields_are_set_changed_and_removed_on_devices_and_flags_and_shown() {
    let fleet = Fleet::new().await;
    fleet.define("device", "site").await;
    fleet.define("device", "tier").await;
    fleet.define("flag", "ticket").await;
    assert_eq!(
        fleet.read("/v1/fields").await,
        json!({"device": ["site", "tier"], "flag": ["ticket"]})
    );
    // An install that sets none reads as before.
    assert!(fleet.read("/v1/devices/d1").await.get("fields").is_none());
    assert!(
        fleet.read("/v1/flags").await["flags"][0]
            .get("fields")
            .is_none()
    );

    fleet
        .device_fields("d1", json!({"site": "oslo", "tier": "beta"}))
        .await;
    fleet
        .done(
            Method::PUT,
            "/v1/flags/new-radio/fields",
            json!({"fields": {"ticket": "RF 12, round 2"}}),
        )
        .await;

    assert_eq!(
        fleet.read("/v1/devices/d1").await["fields"],
        json!({"site": "oslo", "tier": "beta"})
    );
    assert_eq!(
        fleet.read("/v1/devices").await["devices"][0]["fields"],
        json!({"site": "oslo", "tier": "beta"})
    );
    assert_eq!(
        fleet.read("/v1/flags").await["flags"][0]["fields"],
        json!({"ticket": "RF 12, round 2"})
    );

    // Setting replaces them all: one changed, one left out.
    fleet.device_fields("d1", json!({"site": "bergen"})).await;
    fleet
        .done(
            Method::PUT,
            "/v1/flags/new-radio/fields",
            json!({"fields": {}}),
        )
        .await;

    assert_eq!(
        fleet.read("/v1/devices/d1").await["fields"],
        json!({"site": "bergen"})
    );
    assert!(
        fleet.read("/v1/flags").await["flags"][0]
            .get("fields")
            .is_none()
    );
}

#[tokio::test]
async fn a_name_or_value_that_does_not_fit_is_refused() {
    let fleet = Fleet::new().await;
    fleet.define("device", "site").await;
    fleet.define("flag", "ticket").await;
    fleet
        .done(Method::POST, "/v1/groups", json!({"name": "oslo"}))
        .await;

    for name in ["", "a b", "a=b", "..", "é"] {
        fleet
            .answers(
                Method::POST,
                "/v1/fields",
                json!({"on": "device", "name": name}),
                StatusCode::BAD_REQUEST,
                "a field's name is one or more ASCII letters, digits, \"-\" and \"_\"",
            )
            .await;
    }
    let (status, _) = fleet
        .call_as(
            &fleet.alice,
            Method::POST,
            "/v1/fields",
            Some(json!({"on": "group", "name": "x"})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    fleet
        .answers(
            Method::POST,
            "/v1/fields",
            json!({"on": "device", "name": "site"}),
            StatusCode::CONFLICT,
            "a device field named \"site\" already exists",
        )
        .await;
    for (path, key) in [
        ("/v1/devices/d1/fields", "fields"),
        ("/v1/groups/oslo/match", "match"),
    ] {
        for value in ["", "two\nlines"] {
            fleet
                .answers(
                    Method::PUT,
                    path,
                    json!({key: {"site": value}}),
                    StatusCode::BAD_REQUEST,
                    "the value of the field \"site\" must be text with no control characters",
                )
                .await;
        }
        // A flag's field is not a device's.
        fleet
            .answers(
                Method::PUT,
                path,
                json!({key: {"ticket": "1"}}),
                StatusCode::NOT_FOUND,
                "no device field is named \"ticket\"",
            )
            .await;
    }
    fleet
        .answers(
            Method::PUT,
            "/v1/flags/new-radio/fields",
            json!({"fields": {"site": "oslo"}}),
            StatusCode::NOT_FOUND,
            "no flag field is named \"site\"",
        )
        .await;
    fleet
        .answers(
            Method::PUT,
            "/v1/flags/none/fields",
            json!({"fields": {}}),
            StatusCode::NOT_FOUND,
            "no flag is named \"none\"",
        )
        .await;
    fleet
        .answers(
            Method::PUT,
            "/v1/devices/d9/fields",
            json!({"fields": {}}),
            StatusCode::NOT_FOUND,
            "no device has the ID \"d9\"",
        )
        .await;
    fleet
        .answers(
            Method::PUT,
            "/v1/groups/none/match",
            json!({"match": {}}),
            StatusCode::NOT_FOUND,
            "no group is named \"none\"",
        )
        .await;
    fleet
        .answers(
            Method::DELETE,
            "/v1/fields/device/none",
            Value::Null,
            StatusCode::NOT_FOUND,
            "no device field is named \"none\"",
        )
        .await;
}

#[tokio::test]
async fn a_group_lists_its_devices_or_is_defined_by_fields_never_both() {
    let fleet = Fleet::new().await;
    fleet.define("device", "site").await;
    fleet.device_fields("d1", json!({"site": "oslo"})).await;
    fleet
        .done(Method::POST, "/v1/groups", json!({"name": "lab"}))
        .await;
    fleet
        .done(
            Method::PUT,
            "/v1/groups/lab/devices",
            json!({"devices": ["d2"]}),
        )
        .await;

    fleet
        .answers(
            Method::PUT,
            "/v1/groups/lab/match",
            json!({"match": {"site": "oslo"}}),
            StatusCode::CONFLICT,
            "the group \"lab\" lists devices: empty it before defining it by fields",
        )
        .await;
    // Removing a match it does not have changes nothing.
    fleet
        .done(Method::PUT, "/v1/groups/lab/match", json!({"match": {}}))
        .await;
    assert_eq!(fleet.members("lab").await, json!(["d2"]));

    fleet
        .done(
            Method::PUT,
            "/v1/groups/lab/devices",
            json!({"devices": []}),
        )
        .await;
    fleet
        .done(
            Method::PUT,
            "/v1/groups/lab/match",
            json!({"match": {"site": "oslo"}}),
        )
        .await;
    for devices in [json!(["d2"]), json!([])] {
        fleet
            .answers(
                Method::PUT,
                "/v1/groups/lab/devices",
                json!({"devices": devices}),
                StatusCode::CONFLICT,
                "the group \"lab\" is defined by fields: remove its match before listing devices",
            )
            .await;
    }
    assert_eq!(fleet.members("lab").await, json!(["d1"]));

    // An empty match is no match, never every device.
    fleet
        .done(Method::PUT, "/v1/groups/lab/match", json!({"match": {}}))
        .await;
    assert_eq!(fleet.members("lab").await, json!([]));
    assert!(
        fleet.read("/v1/groups").await["groups"][0]
            .get("match")
            .is_none()
    );
}

#[tokio::test]
async fn a_definition_a_group_uses_stays_and_another_goes_with_its_values() {
    let fleet = Fleet::new().await;
    fleet.define("device", "site").await;
    fleet.define("device", "tier").await;
    fleet.define("flag", "ticket").await;
    fleet
        .device_fields("d1", json!({"site": "oslo", "tier": "beta"}))
        .await;
    fleet.device_fields("d2", json!({"tier": "beta"})).await;
    fleet
        .done(
            Method::PUT,
            "/v1/flags/new-radio/fields",
            json!({"fields": {"ticket": "1"}}),
        )
        .await;
    fleet.matching("oslo", json!({"site": "oslo"})).await;
    fleet.matching("north", json!({"site": "oslo"})).await;

    fleet
        .answers(
            Method::DELETE,
            "/v1/fields/device/site",
            Value::Null,
            StatusCode::CONFLICT,
            "the device field \"site\" defines the groups \"north\", \"oslo\": change their \
             match first",
        )
        .await;
    fleet
        .done(Method::DELETE, "/v1/fields/device/tier", Value::Null)
        .await;
    fleet
        .done(Method::DELETE, "/v1/fields/flag/ticket", Value::Null)
        .await;

    assert_eq!(
        fleet.read("/v1/devices/d1").await["fields"],
        json!({"site": "oslo"})
    );
    assert!(fleet.read("/v1/devices/d2").await.get("fields").is_none());
    assert!(
        fleet.read("/v1/flags").await["flags"][0]
            .get("fields")
            .is_none()
    );
    assert_eq!(fleet.members("oslo").await, json!(["d1"]));
    let log = fleet.read("/v1/change-log").await;
    let removed: Vec<&Value> = log["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["action"] == "delete_field")
        .map(|entry| &entry["detail"])
        .collect();
    assert_eq!(
        removed,
        [
            &json!({"on": "device", "name": "tier", "values_removed": 2}),
            &json!({"on": "flag", "name": "ticket", "values_removed": 1}),
        ]
    );
}

#[tokio::test]
async fn each_change_to_fields_is_logged() {
    let fleet = Fleet::new().await;
    fleet.define("device", "site").await;
    fleet.define("flag", "ticket").await;
    fleet.device_fields("d1", json!({"site": "oslo"})).await;
    fleet
        .done(
            Method::PUT,
            "/v1/flags/new-radio/fields",
            json!({"fields": {"ticket": "1"}}),
        )
        .await;
    fleet.matching("oslo", json!({"site": "oslo"})).await;

    let log = fleet.read("/v1/change-log").await;
    let entries: Vec<(&str, &Value)> = log["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| {
            let action = entry["action"].as_str().unwrap();
            action.contains("field") || action.contains("match")
        })
        .map(|entry| {
            assert_eq!(entry["by"], "alice");
            (entry["action"].as_str().unwrap(), &entry["detail"])
        })
        .collect();

    assert_eq!(
        entries,
        [
            ("create_field", &json!({"on": "device", "name": "site"})),
            ("create_field", &json!({"on": "flag", "name": "ticket"})),
            (
                "set_device_fields",
                &json!({"device": "d1", "fields": {"site": "oslo"}})
            ),
            (
                "set_flag_fields",
                &json!({"flag": "new-radio", "fields": {"ticket": "1"}})
            ),
            (
                "set_group_match",
                &json!({"group": "oslo", "match": {"site": "oslo"}})
            ),
        ]
    );
}

/// IOF-237: of the built-in roles only admin manages definitions, and no permission does,
/// so a custom role with every permission is refused too.
#[tokio::test]
async fn only_a_projects_admins_define_and_remove_fields() {
    let fleet = Fleet::new().await;
    fleet.define("device", "site").await;
    let permissions = fleet.read("/v1/roles").await["roles"][2]["permissions"].clone();
    fleet
        .done(
            Method::POST,
            "/v1/roles",
            json!({"name": "everything", "permissions": permissions}),
        )
        .await;
    for role in ["viewer", "operator", "everything"] {
        let token = fleet.key(role, json!({"role": role})).await;
        let (status, listed) = fleet.call_as(&token, Method::GET, "/v1/fields", None).await;
        assert_eq!(
            (status, listed),
            (StatusCode::OK, json!({"device": ["site"], "flag": []}))
        );
        for (method, path, body) in [
            (
                Method::POST,
                "/v1/fields",
                Some(json!({"on": "device", "name": "tier"})),
            ),
            (Method::DELETE, "/v1/fields/device/site", None),
        ] {
            let got = fleet.call_as(&token, method, path, body).await;
            let sentence = format!(
                "this needs the admin role, and the key \"{role}\" has the role \"{role}\""
            );
            assert_eq!(got, (StatusCode::FORBIDDEN, json!({"error": sentence})));
        }
    }
    let admin = fleet.key("boss", json!({"role": "admin"})).await;
    for (method, path, body) in [
        (
            Method::POST,
            "/v1/fields",
            Some(json!({"on": "device", "name": "tier"})),
        ),
        (Method::DELETE, "/v1/fields/device/tier", None),
    ] {
        let (status, answer) = fleet.call_as(&admin, method, path, body).await;
        assert!(status.is_success(), "{status} {answer}");
    }

    let own = fleet
        .key("own", json!({"role": "admin", "own_flags": true}))
        .await;
    let got = fleet
        .call_as(&own, Method::DELETE, "/v1/fields/device/site", None)
        .await;
    assert_eq!(
        got,
        (
            StatusCode::FORBIDDEN,
            json!({"error": "this needs access to every flag, and the key \"own\" is limited \
                             to the flags it owns"})
        )
    );
}

/// IOF-238 and IOF-240: limited to groups, even an admin changes no value, match or
/// definition and reads no definition, on a device inside its groups or outside them.
#[tokio::test]
async fn a_caller_limited_to_groups_changes_no_field_and_reads_no_definition() {
    let fleet = Fleet::new().await;
    fleet.define("device", "site").await;
    fleet.define("flag", "ticket").await;
    fleet.device_fields("d1", json!({"site": "oslo"})).await;
    fleet.matching("oslo", json!({"site": "oslo"})).await;
    let limited = fleet
        .key("lab", json!({"role": "admin", "groups": ["oslo"]}))
        .await;
    let sentence = "this needs a role not limited to groups, and the key \"lab\" is limited to \
                    \"oslo\"";

    for (method, path, body) in [
        (Method::GET, "/v1/fields", None),
        (
            Method::POST,
            "/v1/fields",
            Some(json!({"on": "device", "name": "tier"})),
        ),
        (Method::DELETE, "/v1/fields/device/site", None),
        (
            Method::PUT,
            "/v1/devices/d1/fields",
            Some(json!({"fields": {}})),
        ),
        (
            Method::PUT,
            "/v1/devices/d2/fields",
            Some(json!({"fields": {"site": "oslo"}})),
        ),
        (
            Method::PUT,
            "/v1/flags/new-radio/fields",
            Some(json!({"fields": {}})),
        ),
        (
            Method::PUT,
            "/v1/groups/oslo/match",
            Some(json!({"match": {}})),
        ),
    ] {
        let got = fleet.call_as(&limited, method.clone(), path, body).await;
        assert_eq!(
            got,
            (StatusCode::FORBIDDEN, json!({"error": sentence})),
            "{method} {path}"
        );
    }

    // It reaches the members of its field group, and sees their values.
    let (_, listed) = fleet
        .call_as(&limited, Method::GET, "/v1/devices", None)
        .await;
    assert_eq!(listed["devices"].as_array().unwrap().len(), 1);
    assert_eq!(listed["devices"][0]["fields"], json!({"site": "oslo"}));
    let (status, _) = fleet
        .call_as(&limited, Method::GET, "/v1/devices/d2", None)
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_limited_retry_reaches_the_members_of_a_field_group() {
    let fleet = Fleet::new().await;
    fleet.define("device", "site").await;
    fleet.device_fields("d1", json!({"site": "oslo"})).await;
    fleet.matching("oslo", json!({"site": "oslo"})).await;
    for device in ["d1", "d2"] {
        sqlx::query(
            "INSERT INTO device_flags (device_id, flag, state, revert_reason, revert_number) \
             VALUES (?, 'new-radio', 'reverted', 'reset', 1)",
        )
        .bind(device)
        .execute(&fleet.pool)
        .await
        .unwrap();
    }
    let limited = fleet
        .key("lab", json!({"role": "operator", "groups": ["oslo"]}))
        .await;

    let got = fleet
        .call_as(
            &limited,
            Method::POST,
            "/v1/flags/new-radio/retries",
            Some(json!({})),
        )
        .await;

    assert_eq!(got, (StatusCode::OK, json!({"retried": 1})));
}

#[tokio::test]
async fn setting_values_needs_groups_manage_for_a_device_and_flags_create_for_a_flag() {
    let fleet = Fleet::new().await;
    for (role, permission) in [("labels", "groups.manage"), ("describes", "flags.create")] {
        fleet
            .done(
                Method::POST,
                "/v1/roles",
                json!({"name": role, "permissions": [permission]}),
            )
            .await;
    }
    let labels = fleet.key("l", json!({"role": "labels"})).await;
    let describes = fleet.key("f", json!({"role": "describes"})).await;
    let own = fleet
        .key("o", json!({"role": "describes", "own_flags": true}))
        .await;
    let device = ("/v1/devices/d1/fields", json!({"fields": {}}));
    let flag = ("/v1/flags/new-radio/fields", json!({"fields": {}}));

    for (token, (path, body), allowed) in [
        (&labels, &device, true),
        (&labels, &flag, false),
        (&describes, &device, false),
        (&describes, &flag, true),
        // alice made the flag, so this key does not own it.
        (&own, &flag, false),
    ] {
        let (status, answer) = fleet
            .call_as(token, Method::PUT, path, Some(body.clone()))
            .await;
        let expected = if allowed {
            StatusCode::NO_CONTENT
        } else {
            StatusCode::FORBIDDEN
        };
        assert_eq!(status, expected, "{path}: {answer}");
    }
}

#[tokio::test]
async fn a_removed_device_loses_its_values_and_a_deleted_flag_its_own() {
    let fleet = Fleet::new().await;
    fleet.define("device", "site").await;
    fleet.define("flag", "ticket").await;
    fleet.device_fields("d1", json!({"site": "oslo"})).await;
    fleet
        .done(
            Method::PUT,
            "/v1/flags/new-radio/fields",
            json!({"fields": {"ticket": "1"}}),
        )
        .await;
    fleet.matching("oslo", json!({"site": "oslo"})).await;

    fleet
        .done(Method::DELETE, "/v1/devices/d1", Value::Null)
        .await;
    fleet
        .done(Method::DELETE, "/v1/flags/new-radio", Value::Null)
        .await;
    fleet.check_in("d1").await;
    fleet
        .done(Method::POST, "/v1/flags", json!({"name": "new-radio"}))
        .await;

    assert!(fleet.read("/v1/devices/d1").await.get("fields").is_none());
    assert!(
        fleet.read("/v1/flags").await["flags"][0]
            .get("fields")
            .is_none()
    );
    assert_eq!(fleet.members("oslo").await, json!([]));
}

/// IOF-187: a definition, a value and a match belong to one project.
#[tokio::test]
async fn fields_of_one_project_are_unseen_in_another() {
    let fleet = Fleet::new().await;
    let mut connection = fleet.pool.acquire().await.unwrap();
    let (_, root) = keys::create_install_admin(&mut connection, "root", "test", NOW)
        .await
        .unwrap();
    drop(connection);
    let (status, _) = fleet
        .call_as(
            &root,
            Method::POST,
            "/v1/projects",
            Some(json!({"name": "lab"})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    fleet.define("device", "site").await;
    fleet.device_fields("d1", json!({"site": "oslo"})).await;
    fleet.matching("oslo", json!({"site": "oslo"})).await;
    // The same device ID, group name and value in the other project.
    sqlx::query(
        "INSERT INTO devices (id, first_check_in, last_check_in, project) \
         VALUES ('d1', 1, 1, 'lab')",
    )
    .execute(&fleet.pool)
    .await
    .unwrap();
    let in_lab =
        |method, path: &'static str, body| fleet.call_in(Some("lab"), &root, method, path, body);

    assert_eq!(
        in_lab(Method::GET, "/v1/fields", None).await.1,
        json!({"device": [], "flag": []})
    );
    let (status, _) = in_lab(
        Method::PUT,
        "/v1/devices/d1/fields",
        Some(json!({"fields": {"site": "oslo"}})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    in_lab(Method::POST, "/v1/groups", Some(json!({"name": "oslo"}))).await;
    assert_eq!(
        in_lab(Method::GET, "/v1/groups", None).await.1["groups"][0]["devices"],
        json!([])
    );
    assert!(
        in_lab(Method::GET, "/v1/devices/d1", None)
            .await
            .1
            .get("fields")
            .is_none()
    );
}
