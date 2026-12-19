//! Custom fields on devices and flags, and groups defined by them (IOF-225, IOF-226,
//! IOF-237, IOF-238, IOF-240): through the operator API, and in the flag sets a check-in
//! builds. See `design/fields.md`.

use iof_server_test_support::database as test_database;

use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Value, json};
use sqlx::AnyPool;
use tower::ServiceExt;

use iof_protocol::flag_set::flag_id;
use iof_protocol::report::{Declared, Full, Report};
use iof_protocol::vectors::{self, open_sign1};
use iof_server::config::SignerConfig;
use iof_server::roles::{Access, Role};
use iof_server::server::{App, routes};
use iof_server::signer::Signer;
use iof_server::{api, conditions, database, keys, sets};

const NOW: i64 = 1_764_633_600_000;

struct Fleet {
    dir: tempfile::TempDir,
    pool: AnyPool,
    /// The key of the admin "alice".
    alice: String,
}

impl Fleet {
    /// A server with the flag `new-radio`, and the devices "d1" and "d2", which declare it.
    async fn new() -> Self {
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

    /// The server's signer, holding the shared test key 1.
    fn signer(&self) -> Signer {
        let key = self.dir.path().join("signing.pem");
        std::fs::copy(vectors::path("keys/key-1-private.pem"), &key).unwrap();
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
        Signer::open(&SignerConfig::File {
            path: key,
            key_id: 1,
        })
        .unwrap()
    }

    /// Checks `device` in with a full report and returns the names its set lists on.
    async fn check_in(&self, device: &str) -> Vec<String> {
        let signer = self.signer();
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
            fields: None,
            take: None,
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
        // No flag here is disabled, so the set names `new-radio` only when it lists it on.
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

    let flags = fleet.read("/v1/flags?counts=true").await;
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
        let not_text = "the value of the field \"site\" must be text with no control characters";
        // A condition says that its value is empty.
        let empty = if key == "match" {
            "the value of the field \"site\" is empty"
        } else {
            not_text
        };
        for (value, why) in [("", empty), ("two\nlines", not_text)] {
            fleet
                .answers(
                    Method::PUT,
                    path,
                    json!({key: {"site": value}}),
                    StatusCode::BAD_REQUEST,
                    why,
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
             VALUES ($1, 'new-radio', 'reverted', 'reset', 1)",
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
    // One no device declares, since the name of one that was declared is never used again.
    fleet
        .done(Method::POST, "/v1/flags", json!({"name": "a-mistake"}))
        .await;
    fleet.device_fields("d1", json!({"site": "oslo"})).await;
    fleet
        .done(
            Method::PUT,
            "/v1/flags/a-mistake/fields",
            json!({"fields": {"ticket": "1"}}),
        )
        .await;
    fleet.matching("oslo", json!({"site": "oslo"})).await;

    fleet
        .done(Method::DELETE, "/v1/devices/d1", Value::Null)
        .await;
    fleet
        .done(Method::DELETE, "/v1/flags/a-mistake", Value::Null)
        .await;
    fleet.check_in("d1").await;
    fleet
        .done(Method::POST, "/v1/flags", json!({"name": "a-mistake"}))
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

impl Fleet {
    /// Makes `group` and defines it by `conditions`, all of which must hold unless `any`.
    async fn meeting(&self, group: &str, conditions: Value, any: bool) {
        self.done(Method::POST, "/v1/groups", json!({"name": group}))
            .await;
        self.done(
            Method::PUT,
            &format!("/v1/groups/{group}/match"),
            json!({"conditions": conditions, "any": any}),
        )
        .await;
    }

    /// Checks `device` in with the firmware version `version`.
    async fn reports_firmware(&self, device: &str, version: &str) {
        sqlx::query("UPDATE devices SET firmware_version = $1 WHERE id = $2")
            .bind(version)
            .bind(device)
            .execute(&self.pool)
            .await
            .unwrap();
    }
}

/// A fleet with "d1" at `site` = oslo, "d2" at `site` = bergen and "d3" with no site.
async fn sited() -> Fleet {
    let fleet = Fleet::new().await;
    fleet.check_in("d3").await;
    fleet.define("device", "site").await;
    fleet.device_fields("d1", json!({"site": "oslo"})).await;
    fleet.device_fields("d2", json!({"site": "bergen"})).await;
    fleet
}

/// IOF-256, IOF-259: each condition, and a device with no value matches none of them.
#[tokio::test]
async fn each_condition_on_a_field_holds_its_devices_and_never_one_with_no_value() {
    let fleet = sited().await;
    let site = |op: &str, operand: Value| {
        let mut condition = json!({"field": "site", "op": op});
        let key = if operand.is_array() {
            "values"
        } else {
            "value"
        };
        condition[key] = operand;
        json!([condition])
    };

    for (group, conditions, members) in [
        ("eq", site("equals", json!("oslo")), json!(["d1"])),
        ("ne", site("not_equals", json!("oslo")), json!(["d2"])),
        (
            "in",
            site("in", json!(["oslo", "bergen"])),
            json!(["d1", "d2"]),
        ),
        (
            "not-in",
            site("not_in", json!(["bergen", "tromso"])),
            json!(["d1"]),
        ),
    ] {
        fleet.meeting(group, conditions, false).await;
        assert_eq!(fleet.members(group).await, members, "{group}");
    }
}

/// IOF-385: a value starts with one of the prefixes, compared as text, case included, with
/// `_` and `%` only themselves, which `LIKE` would take as wildcards. A device with no value
/// meets none (IOF-259).
#[tokio::test]
async fn a_prefix_condition_holds_values_that_start_with_one_exactly() {
    let fleet = Fleet::new().await;
    fleet.define("device", "database").await;
    fleet.define("device", "site").await;
    for (device, database) in [
        ("d1", "ups_eu"),
        ("d2", "ups_"),
        ("d3", "upsx"),
        ("d4", "UPS_EU"),
        ("d5", "ups%a"),
        ("d6", "upsa"),
        ("d7", "1FTX"),
        ("e1", "Øst-1"),
        ("e2", "a\\b"),
    ] {
        if !["d1", "d2"].contains(&device) {
            fleet.check_in(device).await;
        }
        fleet
            .device_fields(device, json!({"database": database, "site": "oslo"}))
            .await;
    }
    fleet.check_in("d8").await;
    fleet.device_fields("d8", json!({"site": "oslo"})).await;

    for (group, conditions, any, members) in [
        ("one", json!(["database^=ups_"]), false, json!(["d1", "d2"])),
        (
            "object",
            json!([{"field": "database", "op": "starts_with", "values": ["ups_"]}]),
            false,
            json!(["d1", "d2"]),
        ),
        (
            "several",
            json!(["database^=ups_,1FT"]),
            false,
            json!(["d1", "d2", "d7"]),
        ),
        ("percent", json!(["database^=ups%"]), false, json!(["d5"])),
        ("case", json!(["database^=UPS"]), false, json!(["d4"])),
        ("whole", json!(["database^=1FTX"]), false, json!(["d7"])),
        ("longer", json!(["database^=1FTXY"]), false, json!([])),
        // A letter of more than one byte is one, in its case.
        ("nordic", json!(["database^=Ø"]), false, json!(["e1"])),
        ("nordic-lower", json!(["database^=ø"]), false, json!([])),
        (
            "whole-nordic",
            json!(["database^=Øst-1"]),
            false,
            json!(["e1"]),
        ),
        // A backslash is no escape.
        ("backslash", json!(["database^=a\\"]), false, json!(["e2"])),
        (
            "with-site",
            json!(["database^=1FT,ups_", "site=oslo"]),
            false,
            json!(["d1", "d2", "d7"]),
        ),
        (
            "any",
            json!(["database^=1FT", "site=bergen"]),
            true,
            json!(["d7"]),
        ),
    ] {
        fleet.meeting(group, conditions, any).await;
        assert_eq!(fleet.members(group).await, members, "{group}");
    }
    let listed = fleet.read("/v1/groups").await;
    let several = listed["groups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|group| group["name"] == "several")
        .unwrap();
    assert_eq!(
        several["conditions"],
        json!([{"field": "database", "op": "starts_with", "values": ["ups_", "1FT"]}])
    );
}

/// IOF-257: all of the conditions, or any of them.
#[tokio::test]
async fn a_group_holds_the_devices_that_meet_all_or_any_of_its_conditions() {
    let fleet = sited().await;
    fleet.define("device", "tier").await;
    fleet
        .device_fields("d1", json!({"site": "oslo", "tier": "beta"}))
        .await;
    fleet.device_fields("d3", json!({"tier": "beta"})).await;
    let conditions = json!(["site=oslo", "tier=beta"]);

    fleet.meeting("all", conditions.clone(), false).await;
    fleet.meeting("any", conditions, true).await;
    fleet
        .meeting("none", json!(["site=tromso", "tier!=beta"]), true)
        .await;

    assert_eq!(fleet.members("all").await, json!(["d1"]));
    assert_eq!(fleet.members("any").await, json!(["d1", "d3"]));
    assert_eq!(fleet.members("none").await, json!([]));
}

/// IOF-258: versions of any number of dotted numbers, a missing number counting as 0, then
/// pre-releases as SemVer orders them, on the firmware version and on a field marked as a
/// version. A value in any other form matches no comparison.
#[tokio::test]
async fn version_conditions_compare_dotted_numbers_then_pre_releases() {
    let fleet = Fleet::new().await;
    let versions = [
        ("d1", "2.2.9"),
        ("d2", "2.3.0-rc.2"),
        ("d3", "2.3.0-rc.10"),
        ("d4", "2.3.0"),
        ("d5", "2.3.0+build.7"),
        ("d6", "2.10.0"),
        ("d7", "nightly"),
        ("d8", "2.3"),
        ("d10", "2.3.0.1"),
        ("d11", "38.30"),
        ("d12", "2.2.99.99"),
        ("d13", "v2.3"),
    ];
    for (device, _) in versions {
        fleet.check_in(device).await;
    }
    fleet.check_in("d9").await;
    fleet
        .done(
            Method::POST,
            "/v1/fields",
            json!({"on": "device", "name": "modem", "version": true}),
        )
        .await;
    for (device, version) in versions {
        fleet.reports_firmware(device, version).await;
        fleet.device_fields(device, json!({"modem": version})).await;
    }
    sqlx::query("UPDATE devices SET firmware_version = NULL WHERE id = 'd9'")
        .execute(&fleet.pool)
        .await
        .unwrap();

    for (number, (condition, members)) in [
        // Three numbers, as SemVer has them.
        (">=2.3.0", json!(["d10", "d11", "d4", "d5", "d6", "d8"])),
        ("<2.3.0", json!(["d1", "d12", "d2", "d3"])),
        (
            ">=2.3.0-rc.10",
            json!(["d10", "d11", "d3", "d4", "d5", "d6", "d8"]),
        ),
        ("<2.3.0-rc.10", json!(["d1", "d12", "d2"])),
        (
            " range 2.3.0-rc.2..2.3.0",
            json!(["d2", "d3", "d4", "d5", "d8"]),
        ),
        // Two: the third is 0.
        (">=2.3", json!(["d10", "d11", "d4", "d5", "d6", "d8"])),
        ("<2.3", json!(["d1", "d12", "d2", "d3"])),
        (" range 2.3..2.3", json!(["d4", "d5", "d8"])),
        (" range 2.4..38.30", json!(["d11", "d6"])),
        (" range 2.4..38.29", json!(["d6"])),
        (">=38.30", json!(["d11"])),
        (">=38.31", json!([])),
        // Four, at and around each end of a range.
        (
            " range 2.2.99.99..2.3.0.1",
            json!(["d10", "d12", "d2", "d3", "d4", "d5", "d8"]),
        ),
        (
            " range 2.2.99.100..2.3.0.0",
            json!(["d2", "d3", "d4", "d5", "d8"]),
        ),
        (
            " range 2.2.99.98..2.3.0.2",
            json!(["d10", "d12", "d2", "d3", "d4", "d5", "d8"]),
        ),
        (">=2.3.0.1", json!(["d10", "d11", "d6"])),
        ("<2.2.99.99", json!(["d1"])),
        ("<2.2.99.100", json!(["d1", "d12"])),
    ]
    .into_iter()
    .enumerate()
    {
        for field in ["firmware.version", "modem"] {
            let group = format!("{number}-{field}");
            fleet
                .meeting(&group, json!([format!("{field}{condition}")]), false)
                .await;
            assert_eq!(fleet.members(&group).await, members, "{field}{condition}");
        }
    }
}

/// The ascending order of versions that the server's comparison, SQLite's collation
/// `iof_version` and PostgreSQL's function `iof_version_key` are each held to. Each entry
/// holds versions that are equal.
fn ascending_versions() -> Vec<Vec<String>> {
    // More digits than PostgreSQL's `numeric` holds.
    let endless = format!("1.{}.0", "9".repeat(131_073));
    let listed: Vec<Vec<&str>> = vec![
        vec!["0.0.0-0", "0-0", "0.0-0", "00.000.0.0-0+b"],
        vec!["0.0.0-alpha"],
        vec!["0", "0.0", "0.0.0", "0.0.0.0", "000"],
        vec!["0.0.0.1"],
        vec!["0.0.1"],
        vec!["0.1"],
        vec!["1.0.0-0", "1-0", "1.0-0", "1.0.0.0-0"],
        vec!["1.0.0-1"],
        vec!["1.0.0-1.0"],
        vec!["1.0.0-2"],
        vec!["1.0.0-10"],
        vec!["1.0.0-99999999999999999999"],
        vec!["1.0.0--"],
        vec!["1.0.0-Beta"],
        vec!["1.0.0-alpha"],
        vec!["1.0.0-alpha.1"],
        vec!["1.0.0-alpha.beta"],
        vec!["1.0.0-alpha-1"],
        vec!["1.0.0-beta"],
        vec!["1.0.0-beta.2"],
        vec!["1.0.0-beta.11"],
        vec!["1.0.0-rc", "1.0.0-rc+1"],
        vec!["1.0.0-rc.1"],
        vec!["1.0.0-rc-1.2", "1.0.0-rc-1.2+a-b.01"],
        vec![
            "1",
            "1.0",
            "1.0.0",
            "1.0.0.0",
            "01.00.000",
            "1.0.0+build.7",
            "1.0.0+build-7",
            "1+b",
        ],
        vec!["1.0.0.1"],
        vec!["1.0.0.18446744073709551616"],
        vec!["1.0.1-rc.1"],
        vec!["1.0.9"],
        vec!["1.0.10", "1.0.010"],
        vec!["1.0.18446744073709551615-rc.1"],
        vec!["1.0.18446744073709551615"],
        vec!["1.0.18446744073709551616"],
        vec!["1.0.100000000000000000000"],
        vec!["1.2-rc.1", "1.2.0-rc.1"],
        vec!["1.2", "1.2.0", "1.2.0.0.0"],
        vec!["1.2.3"],
        vec!["1.2.3.4"],
        vec!["1.2.3.4.5"],
        vec!["1.2.3.10"],
        vec!["1.2.4"],
        vec!["1.9"],
        vec!["1.10", "1.10.0"],
        vec!["1.18446744073709551615.0"],
        vec![&endless],
        vec!["2.0.0"],
        vec!["2.3", "2.3.0"],
        vec!["38.30"],
        vec!["38.30.1"],
        vec!["2024.1", "2024.01", "2024.01.0"],
        vec!["2024.6"],
        vec!["2024.12"],
        vec!["9999999999999999999.0.0"],
        vec!["10000000000000000000.0.0"],
        vec!["18446744073709551615.0.0"],
        vec!["18446744073709551616.0.0"],
        vec!["100000000000000000000.0.0"],
    ];
    listed
        .into_iter()
        .map(|equal| equal.into_iter().map(str::to_owned).collect())
        .collect()
}

/// Texts that are no version, and so meet no comparison.
const NO_VERSIONS: [&str; 26] = [
    "",
    "nightly",
    "v2",
    "v1.0.0",
    "free form",
    "1.0.0-01",
    "1.0.0-",
    "1.0.0+",
    "1.0.0-a..b",
    "1..0",
    ".1",
    "1.",
    "1.0.0-rc.",
    "1.0.0+a+b",
    "1.0.0+a..b",
    "+1",
    "1,0",
    "1.0.0-é",
    "1.0.0-٣",
    "١.٠",
    " 1.0.0",
    "1.0.0 ",
    "-1.0.0",
    "1.0.0\n",
    "1.0.0-rc+",
    "2024/06",
];

/// Checks that the server's comparison, and the one its database makes, order every pair of
/// `ascending` as it is ordered, each entry holding versions that are equal, and put each of
/// `no_versions` below every version.
async fn ordered_alike(ascending: &[Vec<String>], no_versions: &[String]) {
    let ranked: Vec<(usize, &str)> = ascending
        .iter()
        .enumerate()
        .flat_map(|(rank, equal)| equal.iter().map(move |version| (rank, version.as_str())))
        .collect();
    for (rank, version) in &ranked {
        assert!(conditions::is_version(version), "{version:.40}");
        for (other_rank, other) in &ranked {
            assert_eq!(
                conditions::version_order(version, other),
                rank.cmp(other_rank),
                "{version:.40} and {other:.40}"
            );
        }
    }
    for text in no_versions {
        assert!(!conditions::is_version(text), "{text:?}");
        assert!(conditions::version_order(text, "0-0").is_lt(), "{text:?}");
        assert!(
            conditions::version_order(text, "nightly").is_eq(),
            "{text:?}"
        );
    }

    let dir = tempfile::tempdir().unwrap();
    let location = test_database::database(dir.path());
    database::migrate(&location).await.unwrap();
    let mut connection = database::open(&location).await.unwrap();
    // The key a version is compared by: on SQLite the text itself, in the collation.
    let (column, key) = match location {
        database::Location::Sqlite(_) => ("key TEXT COLLATE iof_version", "$1"),
        database::Location::Postgres(_) => ("key TEXT COLLATE \"C\"", "iof_version_key($1)"),
    };
    let create = format!("CREATE TEMPORARY TABLE versions (text TEXT, rank INTEGER, {column})");
    sqlx::raw_sql(sqlx::AssertSqlSafe(create))
        .execute(&mut connection)
        .await
        .unwrap();
    let insert = format!("INSERT INTO versions VALUES ($1, $2, {key})");
    let unranked = no_versions.iter().map(|text| (None, text.as_str()));
    for (rank, text) in ranked
        .iter()
        .map(|(rank, text)| (Some(i64::try_from(*rank).unwrap()), *text))
        .chain(unranked)
    {
        sqlx::query(sqlx::AssertSqlSafe(insert.clone()))
            .bind(text)
            .bind(rank)
            .execute(&mut connection)
            .await
            .unwrap();
    }
    let misordered: Vec<(String, String)> = sqlx::query_as(
        "SELECT substr(a.text, 1, 40), substr(b.text, 1, 40)
         FROM versions a CROSS JOIN versions b
         WHERE a.rank IS NOT NULL AND b.rank IS NOT NULL
           AND CASE WHEN a.key < b.key THEN -1 WHEN a.key = b.key THEN 0 ELSE 1 END
               <> CASE WHEN a.rank < b.rank THEN -1 WHEN a.rank = b.rank THEN 0 ELSE 1 END",
    )
    .fetch_all(&mut connection)
    .await
    .unwrap();
    assert_eq!(misordered, []);
    // On PostgreSQL what is no version has no key, which no comparison holds of; on SQLite
    // it is below the lowest version.
    let compared: Vec<String> = sqlx::query_scalar(
        "SELECT text FROM versions
         WHERE rank IS NULL AND (key IS NULL OR key < '0-0') IS NOT TRUE",
    )
    .fetch_all(&mut connection)
    .await
    .unwrap();
    assert_eq!(compared, Vec::<String>::new());
    if let database::Location::Postgres(_) = location {
        let keyed: Vec<String> =
            sqlx::query_scalar("SELECT text FROM versions WHERE rank IS NULL AND key IS NOT NULL")
                .fetch_all(&mut connection)
                .await
                .unwrap();
        assert_eq!(keyed, Vec::<String>::new());
    }
}

#[tokio::test]
async fn the_server_and_its_database_order_versions_alike() {
    let no_versions: Vec<String> = NO_VERSIONS.iter().map(|text| (*text).to_owned()).collect();
    ordered_alike(&ascending_versions(), &no_versions).await;
}

/// A random generator of a fixed sequence, so a failure can be run again.
struct Random(u64);

impl Random {
    fn below(&mut self, end: usize) -> usize {
        // xorshift64*.
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        let next = self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 32;
        usize::try_from(next).unwrap() % end
    }

    fn pick<'a>(&mut self, from: &[&'a str]) -> &'a str {
        from[self.below(from.len())]
    }

    /// A text much like a version: often one, at times with a fault in it.
    fn version(&mut self) -> String {
        let numbers = [
            "0",
            "00",
            "1",
            "01",
            "2",
            "9",
            "10",
            "010",
            "30",
            "38",
            "2024",
            "18446744073709551615",
            "18446744073709551616",
            "100000000000000000000",
            "9999999999",
            "10000000000",
        ];
        let identifiers = [
            "0",
            "1",
            "2",
            "10",
            "99999999999999999999",
            "alpha",
            "beta",
            "rc",
            "Beta",
            "-",
            "a-1",
            "0a",
            "x",
        ];
        let faults = ["", "v", "01", "..", " ", "é", "+", "-", "x"];
        let mut text = String::new();
        for place in 0..=self.below(6) {
            if place > 0 {
                text.push('.');
            }
            text.push_str(self.pick(&numbers));
        }
        if self.below(3) == 0 {
            text.push('-');
            for place in 0..=self.below(3) {
                if place > 0 {
                    text.push('.');
                }
                text.push_str(self.pick(&identifiers));
            }
        }
        if self.below(5) == 0 {
            text.push_str(if self.below(2) == 0 { "+b.7" } else { "+001" });
        }
        // About one in eight is spoilt: a fault put in at a random place.
        if self.below(8) == 0 {
            let at = self.below(text.len() + 1);
            if text.is_char_boundary(at) {
                text.insert_str(at, self.pick(&faults));
            }
        }
        text
    }
}

/// Values the list does not hold, picked at random, are ordered the same way by the
/// server and its database. The order checked is the server's own, which the list above
/// holds to the design.
#[tokio::test]
async fn random_values_are_ordered_alike_by_the_server_and_its_database() {
    let mut random = Random(0x5eed_f1a6_0575);
    let mut versions = Vec::new();
    let mut no_versions = Vec::new();
    for _ in 0..600 {
        let text = random.version();
        if conditions::is_version(&text) {
            versions.push(text);
        } else {
            no_versions.push(text);
        }
    }
    versions.sort_by(|a, b| conditions::version_order(a, b));
    let mut ascending: Vec<Vec<String>> = Vec::new();
    for version in versions {
        match ascending.last_mut() {
            Some(equal) if conditions::version_order(&equal[0], &version).is_eq() => {
                equal.push(version);
            }
            _ => ascending.push(vec![version]),
        }
    }
    assert!(
        ascending.len() > 300,
        "too few versions: {}",
        ascending.len()
    );
    assert!(no_versions.len() > 30, "too few that are no version");
    ordered_alike(&ascending, &no_versions).await;
}

/// The database compares a version of very many numbers, or a pre-release of very many
/// identifiers, in time that grows with its length and no faster, so a device that reports
/// one does not slow each read of a group's members. It is timed against comparing as many
/// short versions as the long one has parts, which a loaded machine slows alike.
#[tokio::test]
async fn a_very_long_version_is_compared_in_time_that_grows_with_its_length() {
    const PARTS: usize = 200_000;
    let dir = tempfile::tempdir().unwrap();
    let location = test_database::database(dir.path());
    database::migrate(&location).await.unwrap();
    let mut connection = database::open(&location).await.unwrap();
    let (compare, short) = match location {
        database::Location::Sqlite(_) => (
            "SELECT count(*) WHERE $1 COLLATE iof_version < $2",
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < $1)
             SELECT count(*) FROM n WHERE ('1.2.' || i) COLLATE iof_version < '1.3'",
        ),
        database::Location::Postgres(_) => (
            "SELECT count(*) WHERE iof_version_key($1) COLLATE \"C\" < iof_version_key($2)",
            "SELECT count(*) FROM generate_series(1, $1) i
             WHERE iof_version_key('1.2.' || i) COLLATE \"C\" < iof_version_key('1.3')",
        ),
    };
    let parts = i64::try_from(PARTS).unwrap();
    let started = std::time::Instant::now();
    let less: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(short))
        .bind(parts)
        .fetch_one(&mut connection)
        .await
        .unwrap();
    assert_eq!(less, parts);
    let shorts = started.elapsed();

    let many = "1.".repeat(PARTS);
    for (long, later) in [
        (format!("{many}1"), format!("{many}2")),
        (
            format!("1-{}a", "a.".repeat(PARTS)),
            format!("1-{}b", "a.".repeat(PARTS)),
        ),
    ] {
        let started = std::time::Instant::now();
        let less: i64 = sqlx::query_scalar(compare)
            .bind(&long)
            .bind(&later)
            .fetch_one(&mut connection)
            .await
            .unwrap();
        let took = started.elapsed();
        assert_eq!(less, 1);
        assert!(conditions::version_order(&long, &later).is_lt());
        // Some tenths of the short versions' time; a key made by adding to a text in a loop
        // took some sixty times theirs.
        assert!(
            took < shorts * 10,
            "{took:?} for one, {shorts:?} for the short ones"
        );
    }
}

#[tokio::test]
async fn a_group_reads_back_as_a_match_or_as_its_conditions_and_so_does_the_log() {
    let fleet = Fleet::new().await;
    fleet.define("device", "site").await;
    fleet.meeting("plain", json!(["site=oslo"]), false).await;
    fleet
        .meeting(
            "mixed",
            json!([
                "site not in oslo, bergen",
                {"field": "firmware.version", "op": "range", "min": "1.0.0", "max": "2.0.0"},
            ]),
            true,
        )
        .await;
    fleet
        .meeting("twice", json!(["site=oslo", "site=bergen"]), false)
        .await;

    let listed = fleet.read("/v1/groups").await;
    let shown: Vec<Value> = listed["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| {
            let mut group = group.as_object().unwrap().clone();
            group.retain(|key, _| !["created_at", "devices"].contains(&key.as_str()));
            Value::Object(group)
        })
        .collect();
    let mixed = json!([
        {"field": "site", "op": "not_in", "values": ["oslo", "bergen"]},
        {"field": "firmware.version", "op": "range", "min": "1.0.0", "max": "2.0.0"},
    ]);
    let twice = json!([
        {"field": "site", "op": "equals", "value": "oslo"},
        {"field": "site", "op": "equals", "value": "bergen"},
    ]);
    assert_eq!(
        shown,
        [
            json!({"name": "mixed", "conditions": mixed, "any": true}),
            json!({"name": "plain", "match": {"site": "oslo"}}),
            json!({"name": "twice", "conditions": twice}),
        ]
    );
    let log = fleet.read("/v1/change-log").await;
    let logged: Vec<&Value> = log["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["action"] == "set_group_match")
        .map(|entry| &entry["detail"])
        .collect();
    assert_eq!(
        logged,
        [
            &json!({"group": "plain", "match": {"site": "oslo"}}),
            &json!({"group": "mixed", "conditions": mixed, "any": true}),
            &json!({"group": "twice", "conditions": twice}),
        ]
    );

    // No conditions removes them, and leaves nothing of "any".
    fleet
        .done(
            Method::PUT,
            "/v1/groups/mixed/match",
            json!({"conditions": [], "any": true}),
        )
        .await;
    let listed = fleet.read("/v1/groups").await;
    assert!(listed["groups"][0].get("conditions").is_none());
    assert!(listed["groups"][0].get("any").is_none());
}

#[tokio::test]
async fn a_field_marked_as_a_version_is_listed_so_and_stays_while_a_condition_uses_it() {
    let fleet = Fleet::new().await;
    fleet.define("device", "site").await;
    let marked = fleet
        .done(
            Method::POST,
            "/v1/fields",
            json!({"on": "device", "name": "modem", "version": true}),
        )
        .await;
    assert_eq!(
        marked,
        json!({"on": "device", "name": "modem", "version": true})
    );
    assert_eq!(
        fleet.read("/v1/fields").await,
        json!({"device": ["modem", "site"], "flag": [], "versions": ["modem"]})
    );
    fleet
        .meeting("old", json!(["modem<2.0.0", "modem!=1.0.0"]), false)
        .await;
    fleet
        .answers(
            Method::DELETE,
            "/v1/fields/device/modem",
            Value::Null,
            StatusCode::CONFLICT,
            "the device field \"modem\" defines the groups \"old\": change their match first",
        )
        .await;
    fleet
        .answers(
            Method::POST,
            "/v1/fields",
            json!({"on": "flag", "name": "release", "version": true}),
            StatusCode::BAD_REQUEST,
            "only a device field is marked as a version",
        )
        .await;
}

#[tokio::test]
async fn a_condition_that_does_not_fit_is_refused_and_changes_nothing() {
    let fleet = Fleet::new().await;
    fleet.define("device", "site").await;
    fleet.meeting("oslo", json!(["site=oslo"]), false).await;
    let one = |condition: Value| json!({"conditions": [condition]});
    let shape = "a condition's op is equals, not_equals, at_least or below with a value, in, \
                 not_in or starts_with with values, or range with min and max";

    for (body, status, why) in [
        (
            json!({}),
            StatusCode::BAD_REQUEST,
            "give match or conditions, and not both",
        ),
        (
            json!({"match": {}, "conditions": []}),
            StatusCode::BAD_REQUEST,
            "give match or conditions, and not both",
        ),
        (
            one(json!("site")),
            StatusCode::BAD_REQUEST,
            "\"site\" is not a condition: give name=value, name!=value, name in a,b, name not \
             in a,b, name^=a,b, name>=version, name<version or name range MIN..MAX",
        ),
        (
            one(json!("=oslo")),
            StatusCode::BAD_REQUEST,
            "\"=oslo\" is not a condition: give name=value, name!=value, name in a,b, name not \
             in a,b, name^=a,b, name>=version, name<version or name range MIN..MAX",
        ),
        (
            one(json!({"field": "site", "op": "like", "value": "o"})),
            StatusCode::BAD_REQUEST,
            shape,
        ),
        (
            one(json!({"field": "site", "op": "in", "value": "oslo"})),
            StatusCode::BAD_REQUEST,
            shape,
        ),
        (
            one(json!({"field": "site", "op": "not_in", "values": []})),
            StatusCode::BAD_REQUEST,
            "list at least one value of the field \"site\"",
        ),
        (
            one(json!({"field": "site", "op": "in", "values": ["a,b"]})),
            StatusCode::BAD_REQUEST,
            "a listed value of the field \"site\" has no comma and no space at either end",
        ),
        (
            one(json!({"field": "site", "op": "starts_with", "values": ["a", " b"]})),
            StatusCode::BAD_REQUEST,
            "a listed value of the field \"site\" has no comma and no space at either end",
        ),
        (
            one(json!({"field": "site", "op": "starts_with", "values": ["os", ""]})),
            StatusCode::BAD_REQUEST,
            "a listed value of the field \"site\" is empty",
        ),
        (
            one(json!("site in oslo,,bergen")),
            StatusCode::BAD_REQUEST,
            "a listed value of the field \"site\" is empty",
        ),
        (
            one(json!({"field": "site", "op": "in", "values": ["oslo\u{7}"]})),
            StatusCode::BAD_REQUEST,
            "the value of the field \"site\" must be text with no control characters",
        ),
        (
            one(json!({"field": "site", "op": "starts_with", "value": "os"})),
            StatusCode::BAD_REQUEST,
            shape,
        ),
        (
            one(json!("firmware.version^=1.")),
            StatusCode::BAD_REQUEST,
            "firmware.version is only compared: with >=, < or a range",
        ),
        (
            one(json!("site!=")),
            StatusCode::BAD_REQUEST,
            "the value of the field \"site\" is empty",
        ),
        (
            one(json!("firmware.version=1.0.0")),
            StatusCode::BAD_REQUEST,
            "firmware.version is only compared: with >=, < or a range",
        ),
        (
            one(json!("firmware.version>=v1.0")),
            StatusCode::BAD_REQUEST,
            "\"v1.0\" is not a version",
        ),
        (
            one(json!("firmware.version range 2.0.0..1.0.0")),
            StatusCode::BAD_REQUEST,
            "the range 2.0.0 to 1.0.0 has its ends the wrong way round",
        ),
        (
            one(json!("site>=1.0.0")),
            StatusCode::BAD_REQUEST,
            "the field \"site\" is not marked as a version",
        ),
        // The first condition fits, so a later refusal must undo what it replaced.
        (
            json!({"conditions": ["site=bergen", "tier!=beta"]}),
            StatusCode::NOT_FOUND,
            "no device field is named \"tier\"",
        ),
    ] {
        fleet
            .answers(Method::PUT, "/v1/groups/oslo/match", body, status, why)
            .await;
    }
    let (status, answer) = fleet
        .call_as(
            &fleet.alice,
            Method::PUT,
            "/v1/groups/oslo/match",
            Some(one(json!({"field": "site"}))),
        )
        .await;
    assert_eq!(
        (status, answer),
        (
            StatusCode::BAD_REQUEST,
            json!({"error": "a condition does not fit: missing field `op`"})
        )
    );

    assert_eq!(
        fleet.read("/v1/groups").await["groups"][0]["match"],
        json!({"site": "oslo"})
    );
}

// Fields a device reports (IOF-260 to IOF-262).

/// A full report of `device` as the connector carries it, protocol version [2, 0], which
/// declares `new-radio`, with `fields` under key 8.
fn encoded(device: &str, fields: &[(&str, &str)]) -> Vec<u8> {
    let mut e = minicbor::Encoder::new(Vec::new());
    e.map(5).unwrap();
    e.u8(0)
        .unwrap()
        .array(2)
        .unwrap()
        .u8(2)
        .unwrap()
        .u8(0)
        .unwrap();
    e.u8(1).unwrap().str(device).unwrap();
    e.u8(2).unwrap().u8(1).unwrap();
    e.u8(4).unwrap().map(3).unwrap();
    e.u8(0).unwrap().str("1.0.0").unwrap();
    e.u8(1).unwrap().str("A").unwrap();
    e.u8(2).unwrap().array(1).unwrap().array(2).unwrap();
    e.str("new-radio").unwrap().bool(false).unwrap();
    e.u8(8).unwrap().map(fields.len() as u64).unwrap();
    for (name, value) in fields {
        e.str(name).unwrap().str(value).unwrap();
    }
    e.into_writer()
}

impl Fleet {
    /// Checks `device` in through the connector's route with `report` and the bearer
    /// `token`, and returns the status and the answer.
    async fn connector_check_in(
        &self,
        device: &str,
        token: &str,
        report: &[u8],
    ) -> (StatusCode, Value) {
        let signer = self.signer();
        let router = routes(Arc::new(App::new(self.pool.clone(), signer)), false);
        let body = json!({"report": BASE64.encode(report)}).to_string();
        let request = Request::post(format!("/connector/v1/devices/{device}/check-ins"))
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(Body::from(body))
            .unwrap();
        let response = router.oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn connector(&self) -> String {
        let body = json!({"name": "lwm2m", "kind": "connector"});
        let created = self.done(Method::POST, "/v1/keys", body).await;
        created["key"].as_str().unwrap().to_owned()
    }

    async fn define_reported(&self, name: &str) {
        let body = json!({"on": "device", "name": name, "reported": true});
        self.done(Method::POST, "/v1/fields", body).await;
    }

    /// Applies a report of `device` at `now`: a full one when `full`, carrying `fields`
    /// when given.
    async fn reports(
        &self,
        device: &str,
        sequence: u64,
        full: bool,
        fields: Option<&[(&str, &str)]>,
        now: i64,
    ) {
        let report = Report {
            version: (2, 0),
            device_id: device.to_owned(),
            sequence,
            held_set: None,
            full: full.then(|| Full {
                firmware_version: "1.0.0".to_owned(),
                hardware_revision: "A".to_owned(),
                declared: vec![Declared {
                    name: "new-radio".to_owned(),
                    restart: false,
                }],
            }),
            states: Vec::new(),
            refusal: None,
            key_ids: None,
            fields: fields.map(|fields| {
                fields
                    .iter()
                    .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                    .collect()
            }),
            take: None,
        };
        let signer = self.signer();
        sets::check_in(
            &self.pool,
            Some(&signer),
            "default",
            device,
            Some(&report),
            now,
        )
        .await
        .unwrap();
    }

    /// The values of `device`, and where each came from; null for none.
    async fn values_of(&self, device: &str) -> (Value, Value) {
        let shown = self.read(&format!("/v1/devices/{device}")).await;
        (shown["fields"].clone(), shown["field_sources"].clone())
    }
}

#[tokio::test]
async fn a_value_a_connector_reports_joins_the_device_to_a_group_and_turns_its_flag_on() {
    let fleet = Fleet::new().await;
    fleet.define_reported("channel").await;
    fleet.matching("beta", json!({"channel": "beta"})).await;
    fleet.set("groups/beta", "on").await;
    let connector = fleet.connector().await;

    let report = encoded("d1", &[("channel", "beta")]);
    let (status, answer) = fleet.connector_check_in("d1", &connector, &report).await;
    assert_eq!(status, StatusCode::OK);
    // No flag here is disabled, so the set carries `new-radio` only when it lists it on.
    // A set of protocol version [2, 0] carries a flag as its identifier, a CBOR uint32.
    let message = BASE64.decode(answer["flag_set"].as_str().unwrap()).unwrap();
    let (_, payload, _) = open_sign1(&message);
    let id = flag_id("new-radio").to_be_bytes();
    assert!(
        payload
            .windows(5)
            .any(|bytes| bytes[0] == 0x1a && bytes[1..] == id)
    );

    let (fields, sources) = fleet.values_of("d1").await;
    assert_eq!(fields, json!({"channel": "beta"}));
    assert_eq!(sources["channel"]["source"], "device");
    assert!(sources["channel"]["at"].as_i64().unwrap() > NOW);
    assert_eq!(fleet.members("beta").await, json!(["d1"]));
    assert_eq!(
        fleet.resolves("d1").await,
        ("on".to_owned(), json!("group"))
    );
}

#[tokio::test]
async fn only_a_connector_key_gives_a_report() {
    let fleet = Fleet::new().await;
    fleet.define_reported("channel").await;
    let report = encoded("d1", &[("channel", "beta")]);
    for (token, status) in [
        ("", StatusCode::UNAUTHORIZED),
        ("wrong", StatusCode::UNAUTHORIZED),
        (fleet.alice.as_str(), StatusCode::FORBIDDEN),
    ] {
        let (answered, _) = fleet.connector_check_in("d1", token, &report).await;
        assert_eq!(answered, status);
    }
    assert_eq!(fleet.values_of("d1").await, (Value::Null, Value::Null));
}

#[tokio::test]
async fn a_report_sets_only_fields_defined_as_reported_and_only_text_values() {
    let fleet = Fleet::new().await;
    for name in ["channel", "empty", "control"] {
        fleet.define_reported(name).await;
    }
    fleet.define("device", "site").await;
    fleet.device_fields("d1", json!({"site": "oslo"})).await;
    fleet
        .reports(
            "d1",
            2,
            true,
            Some(&[
                ("channel", "beta"),
                ("site", "bergen"),
                ("nobody", "x"),
                ("empty", ""),
                ("control", "a\nb"),
            ]),
            NOW + 5,
        )
        .await;
    assert_eq!(
        fleet.values_of("d1").await,
        (
            json!({"channel": "beta", "site": "oslo"}),
            json!({
                "channel": {"source": "device", "at": NOW + 5},
                "site": {"source": "operator", "at": NOW},
            })
        )
    );
}

#[tokio::test]
async fn an_operator_cannot_set_a_reported_field_and_keeps_its_value_when_replacing() {
    let fleet = Fleet::new().await;
    fleet.define_reported("channel").await;
    fleet.define("device", "site").await;
    fleet
        .reports("d1", 2, true, Some(&[("channel", "beta")]), NOW)
        .await;
    fleet
        .answers(
            Method::PUT,
            "/v1/devices/d1/fields",
            json!({"fields": {"channel": "stable"}}),
            StatusCode::CONFLICT,
            "the device field \"channel\" is reported by devices, so no operator sets it",
        )
        .await;
    fleet.device_fields("d1", json!({"site": "oslo"})).await;
    assert_eq!(
        fleet.values_of("d1").await.0,
        json!({"channel": "beta", "site": "oslo"})
    );
    fleet.device_fields("d1", json!({})).await;
    assert_eq!(fleet.values_of("d1").await.0, json!({"channel": "beta"}));
}

#[tokio::test]
async fn an_operator_value_set_again_keeps_its_time_and_a_changed_one_takes_a_new_one() {
    let fleet = Fleet::new().await;
    fleet.define("device", "site").await;
    fleet.device_fields("d1", json!({"site": "oslo"})).await;
    // As though it was set before the server's clock reads now.
    sqlx::query("UPDATE device_fields SET set_at = $1")
        .bind(NOW - 5)
        .execute(&fleet.pool)
        .await
        .unwrap();

    fleet.device_fields("d1", json!({"site": "oslo"})).await;
    assert_eq!(fleet.values_of("d1").await.1["site"]["at"], NOW - 5);

    fleet.device_fields("d1", json!({"site": "bergen"})).await;
    assert_eq!(fleet.values_of("d1").await.1["site"]["at"], NOW);
}

#[tokio::test]
async fn a_report_replaces_the_reported_values_and_one_without_them_changes_nothing() {
    let fleet = Fleet::new().await;
    fleet.define_reported("channel").await;
    fleet.define_reported("modem").await;
    fleet.define("device", "site").await;
    fleet.device_fields("d1", json!({"site": "oslo"})).await;

    let both: &[(&str, &str)] = &[("channel", "beta"), ("modem", "2.0.0")];
    fleet.reports("d1", 2, true, Some(both), NOW + 1).await;
    // A changes-only report with no field values keeps them.
    fleet.reports("d1", 3, false, None, NOW + 2).await;
    assert_eq!(
        fleet.values_of("d1").await.0,
        json!({"channel": "beta", "modem": "2.0.0", "site": "oslo"})
    );
    // One with them replaces them all; a value it repeats keeps its time.
    fleet
        .reports("d1", 4, false, Some(&[("channel", "beta")]), NOW + 3)
        .await;
    assert_eq!(
        fleet.values_of("d1").await,
        (
            json!({"channel": "beta", "site": "oslo"}),
            json!({
                "channel": {"source": "device", "at": NOW + 1},
                "site": {"source": "operator", "at": NOW},
            })
        )
    );
    fleet
        .reports("d1", 5, false, Some(&[("channel", "dev")]), NOW + 4)
        .await;
    // An older changes-only report is ignored.
    fleet
        .reports("d1", 2, false, Some(&[("channel", "old")]), NOW + 5)
        .await;
    let (fields, sources) = fleet.values_of("d1").await;
    assert_eq!(fields, json!({"channel": "dev", "site": "oslo"}));
    assert_eq!(sources["channel"]["at"], NOW + 4);
    fleet.reports("d1", 6, false, Some(&[]), NOW + 6).await;
    assert_eq!(fleet.values_of("d1").await.0, json!({"site": "oslo"}));
    // A full report with none says the firmware has set none.
    fleet
        .reports("d1", 7, false, Some(&[("channel", "dev")]), NOW + 7)
        .await;
    fleet.reports("d1", 8, true, None, NOW + 8).await;
    assert_eq!(fleet.values_of("d1").await.0, json!({"site": "oslo"}));
}

#[tokio::test]
async fn a_reported_version_is_compared_as_a_version() {
    let fleet = Fleet::new().await;
    let body = json!({"on": "device", "name": "modem", "reported": true, "version": true});
    fleet.done(Method::POST, "/v1/fields", body).await;
    fleet
        .done(Method::POST, "/v1/groups", json!({"name": "new-modems"}))
        .await;
    fleet
        .done(
            Method::PUT,
            "/v1/groups/new-modems/match",
            json!({"conditions": ["modem>=2.0.0"]}),
        )
        .await;
    fleet
        .reports("d1", 2, true, Some(&[("modem", "10.0.0")]), NOW)
        .await;
    fleet
        .reports("d2", 2, true, Some(&[("modem", "1.9.0")]), NOW)
        .await;
    assert_eq!(fleet.members("new-modems").await, json!(["d1"]));
}

#[tokio::test]
async fn a_field_is_defined_as_reported_only_for_devices_and_listed_as_such() {
    let fleet = Fleet::new().await;
    fleet
        .answers(
            Method::POST,
            "/v1/fields",
            json!({"on": "flag", "name": "channel", "reported": true}),
            StatusCode::BAD_REQUEST,
            "only a device field is reported by devices",
        )
        .await;
    fleet.define("device", "site").await;
    fleet.define_reported("channel").await;
    assert_eq!(
        fleet.read("/v1/fields").await,
        json!({"device": ["channel", "site"], "flag": [], "reported": ["channel"]})
    );
}

// A field that must be known (IOF-343).

impl Fleet {
    async fn define_must_be_known(&self, name: &str) {
        let body = json!({"on": "device", "name": name, "must_be_known": true});
        self.done(Method::POST, "/v1/fields", body).await;
    }

    /// The fleet with `tier` marked, `new-radio` on for all devices, and the group `vip`
    /// of `tier=vip`.
    async fn tiered() -> Self {
        let fleet = Self::new().await;
        fleet.define_must_be_known("tier").await;
        fleet.matching("vip", json!({"tier": "vip"})).await;
        fleet.set("all", "on").await;
        fleet
    }

    /// The fields that must be known which `device` has no value for, as its page says;
    /// null for none.
    async fn missing(&self, device: &str) -> Value {
        self.read(&format!("/v1/devices/{device}")).await["missing_fields"].clone()
    }
}

/// The reading for a flag a missing value keeps off.
fn missing_field() -> (String, Value) {
    ("off".to_owned(), json!("missing_field"))
}

fn on_for_all() -> (String, Value) {
    ("on".to_owned(), json!("all_devices"))
}

#[tokio::test]
async fn a_device_with_no_value_for_a_field_of_a_group_set_off_gets_the_flag_off() {
    let fleet = Fleet::tiered().await;
    fleet.set("groups/vip", "off").await;
    fleet.device_fields("d2", json!({"tier": "standard"})).await;

    assert_eq!(fleet.check_in("d1").await, [""; 0]);
    assert_eq!(fleet.resolves("d1").await, missing_field());
    assert_eq!(fleet.missing("d1").await, json!(["tier"]));
    assert_eq!(fleet.check_in("d2").await, ["new-radio"]);
    assert_eq!(fleet.resolves("d2").await, on_for_all());
    assert_eq!(fleet.missing("d2").await, Value::Null);

    fleet.device_fields("d1", json!({"tier": "standard"})).await;
    assert_eq!(fleet.resolves("d1").await, on_for_all());
    assert_eq!(fleet.check_in("d1").await, ["new-radio"]);
}

#[tokio::test]
async fn only_an_off_or_a_percentage_under_100_holds_a_device_with_no_value_off() {
    let fleet = Fleet::tiered().await;
    assert_eq!(fleet.resolves("d1").await, on_for_all(), "no setting");
    for (value, expected) in [
        ("off", missing_field()),
        ("0%", missing_field()),
        ("99%", missing_field()),
        ("100%", on_for_all()),
        ("on", on_for_all()),
    ] {
        fleet.set("groups/vip", value).await;
        assert_eq!(fleet.resolves("d1").await, expected, "{value}");
    }
}

#[tokio::test]
async fn a_field_that_is_not_marked_holds_no_device_off() {
    let fleet = Fleet::new().await;
    fleet.define("device", "tag").await;
    fleet.matching("testers", json!({"tag": "test"})).await;
    fleet.set("all", "on").await;
    fleet.set("groups/testers", "off").await;

    assert_eq!(fleet.resolves("d1").await, on_for_all());
    assert_eq!(fleet.check_in("d1").await, ["new-radio"]);
    assert_eq!(fleet.missing("d1").await, Value::Null);
}

#[tokio::test]
async fn a_group_of_several_fields_holds_off_a_device_with_no_value_for_the_marked_one() {
    let fleet = Fleet::tiered().await;
    fleet.define("device", "site").await;
    fleet
        .matching("oslo-vip", json!({"tier": "vip", "site": "oslo"}))
        .await;
    fleet.set("groups/oslo-vip", "off").await;
    fleet.device_fields("d1", json!({"site": "bergen"})).await;

    assert_eq!(fleet.resolves("d1").await, missing_field());
}

#[tokio::test]
async fn the_devices_own_setting_a_closed_and_a_frozen_flag_decide_before_a_missing_value() {
    let fleet = Fleet::tiered().await;
    fleet.set("groups/vip", "off").await;

    fleet.set("devices/d1", "on").await;
    assert_eq!(
        fleet.resolves("d1").await,
        ("on".to_owned(), json!("device"))
    );
    assert_eq!(fleet.check_in("d1").await, ["new-radio"]);
    fleet.set("devices/d1", "off").await;
    assert_eq!(
        fleet.resolves("d1").await,
        ("off".to_owned(), json!("device"))
    );

    // d2 is frozen off, and d1 is frozen on by its own setting.
    fleet.set("devices/d1", "on").await;
    fleet.check_in("d1").await;
    fleet
        .done(Method::PUT, "/v1/flags/new-radio/freeze", Value::Null)
        .await;
    assert_eq!(
        fleet.resolves("d1").await,
        ("on".to_owned(), json!("frozen"))
    );
    assert_eq!(
        fleet.resolves("d2").await,
        ("off".to_owned(), json!("frozen"))
    );
    fleet
        .done(Method::DELETE, "/v1/flags/new-radio/freeze", Value::Null)
        .await;

    fleet
        .done(
            Method::PUT,
            "/v1/flags/new-radio/state",
            json!({"state": "kept"}),
        )
        .await;
    assert_eq!(
        fleet.resolves("d2").await,
        ("on".to_owned(), json!("closed"))
    );
    assert_eq!(fleet.check_in("d2").await, ["new-radio"]);
}

#[tokio::test]
async fn a_field_that_must_be_known_is_a_device_field_and_is_listed_as_such() {
    let fleet = Fleet::new().await;
    let created = fleet
        .done(
            Method::POST,
            "/v1/fields",
            json!({"on": "device", "name": "tier", "must_be_known": true}),
        )
        .await;
    assert_eq!(
        created,
        json!({"on": "device", "name": "tier", "must_be_known": true})
    );
    let listed = fleet.read("/v1/fields").await;
    assert_eq!(listed["must_be_known"], json!(["tier"]));
    fleet
        .answers(
            Method::POST,
            "/v1/fields",
            json!({"on": "flag", "name": "owner", "must_be_known": true}),
            StatusCode::BAD_REQUEST,
            "only a device field must be known",
        )
        .await;
}

#[tokio::test]
async fn the_counts_and_previews_of_a_flag_leave_a_device_with_no_value_off() {
    let fleet = Fleet::tiered().await;
    fleet.check_in("d3").await;
    fleet.device_fields("d2", json!({"tier": "standard"})).await;
    fleet.device_fields("d3", json!({"tier": "vip"})).await;

    // Before the group is set, all three are on.
    let status = fleet.read("/v1/flags/new-radio/status").await;
    assert_eq!(status["on_for"], 3);
    let preview = fleet
        .done(
            Method::POST,
            "/v1/flags/new-radio/preview",
            json!({"change": "set", "group": "vip", "value": "off"}),
        )
        .await;
    assert_eq!(preview["effect"]["turns_off"], 2);

    fleet.set("groups/vip", "off").await;
    let status = fleet.read("/v1/flags/new-radio/status").await;
    assert_eq!(status["on_for"], 1);
    let preview = fleet
        .done(
            Method::POST,
            "/v1/flags/new-radio/preview",
            json!({"change": "set", "group": "vip", "value": "unset"}),
        )
        .await;
    assert_eq!(preview["effect"]["turns_on"], 2);

    // The percentage for all devices picks among those nothing else decides for: d2.
    fleet.set("all", "100%").await;
    let shown = fleet.read("/v1/flags/new-radio").await;
    assert_eq!(
        shown["rollouts"]["all_devices"],
        json!({"devices": 1, "in": 1})
    );
    let preview = fleet
        .done(
            Method::POST,
            "/v1/flags/new-radio/preview",
            json!({"change": "set", "value": "100%"}),
        )
        .await;
    assert_eq!(preview["picked"], json!({"devices": 1, "in": 1}));
}

// Choices for a field's values (IOF-401).

impl Fleet {
    /// Defines the operator field `name` on `on` with `choices`.
    async fn define_choosing(&self, on: &str, name: &str, choices: Value) {
        let body = json!({"on": on, "name": name, "choices": choices});
        self.done(Method::POST, "/v1/fields", body).await;
    }

    async fn choose(
        &self,
        token: &str,
        on: &str,
        name: &str,
        choices: Value,
    ) -> (StatusCode, Value) {
        self.call_as(
            token,
            Method::PUT,
            &format!("/v1/fields/{on}/{name}/choices"),
            Some(json!({"choices": choices})),
        )
        .await
    }
}

#[tokio::test]
async fn a_device_value_outside_its_fields_choices_is_refused_and_one_inside_is_kept() {
    let fleet = Fleet::new().await;
    fleet
        .define_choosing("device", "tier", json!(["standard", "vip"]))
        .await;
    fleet.define("device", "site").await;

    fleet
        .answers(
            Method::PUT,
            "/v1/devices/d1/fields",
            json!({"fields": {"tier": "VIP", "site": "oslo"}}),
            StatusCode::BAD_REQUEST,
            "\"VIP\" is not one of the choices of the field \"tier\": \"standard\", \"vip\"",
        )
        .await;
    assert_eq!(fleet.values_of("d1").await.0, Value::Null);

    fleet
        .device_fields("d1", json!({"tier": "vip", "site": "anything"}))
        .await;
    assert_eq!(
        fleet.values_of("d1").await.0,
        json!({"tier": "vip", "site": "anything"})
    );
    assert_eq!(
        fleet.read("/v1/fields").await,
        json!({
            "device": ["site", "tier"],
            "flag": [],
            "choices": {"device": {"tier": ["standard", "vip"]}},
        })
    );
}

#[tokio::test]
async fn a_list_that_leaves_out_stored_values_is_refused_naming_them_until_they_are_fixed() {
    let fleet = Fleet::new().await;
    fleet.define("device", "tier").await;
    fleet.device_fields("d1", json!({"tier": "gold"})).await;
    fleet.device_fields("d2", json!({"tier": "standrd"})).await;

    let got = fleet
        .choose(&fleet.alice, "device", "tier", json!(["standard", "vip"]))
        .await;
    assert_eq!(
        got,
        (
            StatusCode::CONFLICT,
            json!({"error": "the device field \"tier\" has values outside these choices: \
                             \"gold\", \"standrd\"; change them first"})
        )
    );
    assert_eq!(fleet.read("/v1/fields").await.get("choices"), None);

    fleet.device_fields("d1", json!({"tier": "vip"})).await;
    fleet.device_fields("d2", json!({"tier": "standard"})).await;
    let got = fleet
        .choose(&fleet.alice, "device", "tier", json!(["standard", "vip"]))
        .await;
    assert_eq!(got, (StatusCode::NO_CONTENT, Value::Null));

    // A changed list is held to the values too, and an empty one takes it off.
    let got = fleet
        .choose(&fleet.alice, "device", "tier", json!(["vip"]))
        .await;
    assert_eq!(
        got,
        (
            StatusCode::CONFLICT,
            json!({"error": "the device field \"tier\" has values outside these choices: \
                             \"standard\"; change them first"})
        )
    );
    let got = fleet
        .choose(
            &fleet.alice,
            "device",
            "tier",
            json!(["vip", "standard", "basic"]),
        )
        .await;
    assert_eq!(got.0, StatusCode::NO_CONTENT);
    assert_eq!(
        fleet.read("/v1/fields").await["choices"],
        json!({"device": {"tier": ["vip", "standard", "basic"]}})
    );
    let got = fleet
        .choose(&fleet.alice, "device", "tier", json!([]))
        .await;
    assert_eq!(got.0, StatusCode::NO_CONTENT);
    assert_eq!(fleet.read("/v1/fields").await.get("choices"), None);
    fleet.device_fields("d1", json!({"tier": "anything"})).await;
}

#[tokio::test]
async fn a_list_with_an_empty_repeated_or_malformed_choice_is_refused() {
    let fleet = Fleet::new().await;
    fleet.define("device", "tier").await;
    for (choices, sentence) in [
        (
            json!(["vip", ""]),
            "a choice is text that is not empty and has no control characters",
        ),
        (
            json!(["vip\n"]),
            "a choice is text that is not empty and has no control characters",
        ),
        (json!(["vip", "vip"]), "the choice \"vip\" is given twice"),
    ] {
        let body = json!({"on": "device", "name": "other", "choices": choices});
        fleet
            .answers(
                Method::POST,
                "/v1/fields",
                body,
                StatusCode::BAD_REQUEST,
                sentence,
            )
            .await;
        let got = fleet.choose(&fleet.alice, "device", "tier", choices).await;
        assert_eq!(got, (StatusCode::BAD_REQUEST, json!({"error": sentence})));
    }
    let got = fleet
        .choose(&fleet.alice, "device", "tier", json!("vip"))
        .await;
    assert_eq!(got.0, StatusCode::BAD_REQUEST, "{}", got.1);
    let got = fleet
        .choose(&fleet.alice, "device", "nothing", json!(["vip"]))
        .await;
    assert_eq!(
        got,
        (
            StatusCode::NOT_FOUND,
            json!({"error": "no device field is named \"nothing\""})
        )
    );
    assert_eq!(
        fleet.read("/v1/fields").await,
        json!({"device": ["tier"], "flag": []})
    );
}

/// IoF does not choose what devices report, the connector sends or a plugin supplies.
#[tokio::test]
async fn a_reported_connector_or_plugin_field_takes_no_choices_and_its_values_are_untouched() {
    let fleet = Fleet::new().await;
    let sentence = "only a field whose values operators set takes choices: IoF does not choose \
                    what devices report, the connector sends or a plugin supplies";
    for mark in [
        json!({"reported": true}),
        json!({"connector": true, "must_be_known": false}),
        json!({"plugin": true, "must_be_known": false}),
    ] {
        let mut body = mark.clone();
        body["on"] = json!("device");
        body["name"] = json!("channel");
        body["choices"] = json!(["beta"]);
        fleet
            .answers(
                Method::POST,
                "/v1/fields",
                body.clone(),
                StatusCode::BAD_REQUEST,
                sentence,
            )
            .await;
        body.as_object_mut().unwrap().remove("choices");
        fleet.done(Method::POST, "/v1/fields", body).await;
        let got = fleet
            .choose(&fleet.alice, "device", "channel", json!(["beta"]))
            .await;
        assert_eq!(got, (StatusCode::BAD_REQUEST, json!({"error": sentence})));
        fleet
            .done(Method::DELETE, "/v1/fields/device/channel", Value::Null)
            .await;
    }

    // Beside an operator field with choices, a device still reports any value of its own.
    fleet
        .define_choosing("device", "tier", json!(["standard", "vip"]))
        .await;
    fleet.define_reported("channel").await;
    fleet.device_fields("d1", json!({"tier": "vip"})).await;
    let connector = fleet.connector().await;
    let report = encoded("d1", &[("channel", "nightly"), ("tier", "gold")]);
    let (status, _) = fleet.connector_check_in("d1", &connector, &report).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        fleet.values_of("d1").await.0,
        json!({"channel": "nightly", "tier": "vip"})
    );
}

/// IOF-237, IOF-240: choices are a definition's, for a project's admins alone.
#[tokio::test]
async fn only_an_unlimited_admin_gives_a_field_choices() {
    let fleet = Fleet::new().await;
    fleet.define("device", "tier").await;
    fleet.matching("vips", json!({"tier": "vip"})).await;
    for (name, access, sentence) in [
        (
            "ops",
            json!({"role": "operator"}),
            "this needs the admin role, and the key \"ops\" has the role \"operator\"",
        ),
        (
            "lab",
            json!({"role": "admin", "groups": ["vips"]}),
            "this needs a role not limited to groups, and the key \"lab\" is limited to \"vips\"",
        ),
        (
            "own",
            json!({"role": "admin", "own_flags": true}),
            "this needs access to every flag, and the key \"own\" is limited to the flags it owns",
        ),
    ] {
        let token = fleet.key(name, access).await;
        let got = fleet.choose(&token, "device", "tier", json!(["vip"])).await;
        assert_eq!(got, (StatusCode::FORBIDDEN, json!({"error": sentence})));
        let body = json!({"on": "device", "name": "other", "choices": ["vip"]});
        let got = fleet
            .call_as(&token, Method::POST, "/v1/fields", Some(body))
            .await;
        assert_eq!(got, (StatusCode::FORBIDDEN, json!({"error": sentence})));
    }
    assert_eq!(fleet.read("/v1/fields").await.get("choices"), None);
}

#[tokio::test]
async fn giving_changing_and_taking_off_choices_is_logged() {
    let fleet = Fleet::new().await;
    fleet
        .define_choosing("device", "tier", json!(["standard", "vip"]))
        .await;
    fleet.define("flag", "state").await;
    // The list a field has already, and none on a field with none, change nothing and are
    // not logged.
    for choices in [
        json!([]),
        json!(["open", "done"]),
        json!(["open", "done"]),
        json!([]),
        json!([]),
    ] {
        let got = fleet.choose(&fleet.alice, "flag", "state", choices).await;
        assert_eq!(got.0, StatusCode::NO_CONTENT);
    }
    let got = fleet
        .choose(&fleet.alice, "device", "tier", json!(["standard", "vip"]))
        .await;
    assert_eq!(got.0, StatusCode::NO_CONTENT);

    let log = fleet.read("/v1/change-log").await;
    let entries: Vec<(&str, &Value)> = log["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["action"].as_str().unwrap().contains("field"))
        .map(|entry| (entry["action"].as_str().unwrap(), &entry["detail"]))
        .collect();
    assert_eq!(
        entries,
        [
            (
                "create_field",
                &json!({"on": "device", "name": "tier", "choices": ["standard", "vip"]})
            ),
            ("create_field", &json!({"on": "flag", "name": "state"})),
            (
                "set_field_choices",
                &json!({"on": "flag", "name": "state", "choices": ["open", "done"]})
            ),
            (
                "set_field_choices",
                &json!({"on": "flag", "name": "state", "choices": []})
            ),
        ]
    );
}

#[tokio::test]
async fn a_flag_value_outside_its_fields_choices_is_refused_and_a_list_over_one_names_it() {
    let fleet = Fleet::new().await;
    fleet
        .define_choosing("flag", "state", json!(["open", "done"]))
        .await;
    fleet
        .answers(
            Method::PUT,
            "/v1/flags/new-radio/fields",
            json!({"fields": {"state": "Open"}}),
            StatusCode::BAD_REQUEST,
            "\"Open\" is not one of the choices of the field \"state\": \"open\", \"done\"",
        )
        .await;
    fleet
        .done(
            Method::PUT,
            "/v1/flags/new-radio/fields",
            json!({"fields": {"state": "open"}}),
        )
        .await;

    let got = fleet
        .choose(&fleet.alice, "flag", "state", json!(["done", "dropped"]))
        .await;
    assert_eq!(
        got,
        (
            StatusCode::CONFLICT,
            json!({"error": "the flag field \"state\" has values outside these choices: \
                             \"open\"; change them first"})
        )
    );
    // A device field of the same name is another field.
    fleet.define("device", "state").await;
    fleet.device_fields("d1", json!({"state": "broken"})).await;
    let got = fleet
        .choose(
            &fleet.alice,
            "flag",
            "state",
            json!(["open", "done", "dropped"]),
        )
        .await;
    assert_eq!(got.0, StatusCode::NO_CONTENT);
}
