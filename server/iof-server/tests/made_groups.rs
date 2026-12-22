//! Groups IoF makes from the values of a field marked as one that makes groups, and
//! removing a group (IOF-363 to IOF-367). See "Groups a field makes" in `design/fields.md`.

use iof_server_test_support::database as test_database;

use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use iof_server::database::Pool;
use serde_json::{Value, json};
use tower::ServiceExt;

use iof_protocol::vectors;
use iof_server::config::SignerConfig;
use iof_server::roles::Role;
use iof_server::server::{App, routes};
use iof_server::signer::Signer;
use iof_server::{api, database, keys};

const NOW: i64 = 1_764_633_600_000;

/// A full report of `device` that declares `new-radio`, protocol version [1, 0].
fn report(device: &str) -> String {
    let mut e = minicbor::Encoder::new(Vec::new());
    e.map(4).unwrap();
    e.u8(0)
        .unwrap()
        .array(2)
        .unwrap()
        .u8(1)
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
    BASE64.encode(e.into_writer())
}

struct Fleet {
    dir: tempfile::TempDir,
    pool: Pool,
    /// The key of the admin "alice".
    alice: String,
    /// A connector's key, named "gateway".
    connector: String,
}

impl Fleet {
    /// A server with the flag `new-radio` and a connector's key.
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = test_database::database(dir.path());
        database::migrate(&path).await.unwrap();
        let pool = database::pool(&path).await.unwrap();
        let mut connection = test_database::connection(&pool).await;
        let admin = Role::ProjectAdmin;
        let (_, alice) = keys::create(
            &mut connection,
            "alice",
            keys::Kind::Operator,
            Some(admin),
            "test",
            0,
        )
        .await
        .unwrap();
        let (_, connector) = keys::create(
            &mut connection,
            "gateway",
            keys::Kind::Connector,
            None,
            "test",
            0,
        )
        .await
        .unwrap();
        drop(connection);
        let fleet = Self {
            dir,
            pool,
            alice,
            connector,
        };
        fleet
            .done(Method::POST, "/v1/flags", json!({"name": "new-radio"}))
            .await;
        fleet
    }

    async fn call_as(
        &self,
        key: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let router = api::router(self.pool.clone(), false, Arc::new(|| NOW), Vec::new());
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {key}"));
        let request = match body {
            Some(body) => request
                .header("content-type", "application/json")
                .body(Body::from(body.to_string())),
            None => request.body(Body::empty()),
        }
        .unwrap();
        answer(router.oneshot(request).await.unwrap()).await
    }

    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        self.call_as(&self.alice, method, path, body).await
    }

    /// Makes a call as alice that must succeed.
    async fn done(&self, method: Method, path: &str, body: Value) -> Value {
        let body = (!body.is_null()).then_some(body);
        let (status, answer) = self.call(method.clone(), path, body).await;
        assert!(status.is_success(), "{method} {path}: {status} {answer}");
        answer
    }

    async fn read(&self, path: &str) -> Value {
        self.done(Method::GET, path, Value::Null).await
    }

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

    /// Checks `device` in through the connector's call, with its report and `fields`, or
    /// none.
    async fn checks_in(&self, device: &str, fields: Option<Value>) {
        let router = routes(Arc::new(App::new(self.pool.clone(), self.signer())), false);
        let mut body = json!({"report": report(device)});
        if let Some(fields) = fields {
            body["fields"] = fields;
        }
        let request = Request::post(format!("/connector/v1/devices/{device}/check-ins"))
            .header("authorization", format!("Bearer {}", self.connector))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let (status, answer) = answer(router.oneshot(request).await.unwrap()).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
    }

    async fn define(&self, body: Value) {
        self.done(Method::POST, "/v1/fields", body).await;
    }

    /// Defines `name` as a device field the connector sets that makes groups, with `max`
    /// as the most it makes.
    async fn define_making(&self, name: &str, max: Option<u64>) {
        let mut body = json!({"on": "device", "name": name, "connector": true,
                              "must_be_known": false, "makes_groups": true});
        if let Some(max) = max {
            body["max_groups"] = json!(max);
        }
        self.define(body).await;
    }

    /// The groups, by name.
    async fn groups(&self) -> serde_json::Map<String, Value> {
        let listed = self.read("/v1/groups").await;
        listed["groups"]
            .as_array()
            .unwrap()
            .iter()
            .map(|group| (group["name"].as_str().unwrap().to_owned(), group.clone()))
            .collect()
    }

    async fn names(&self) -> Vec<String> {
        self.groups().await.keys().cloned().collect()
    }

    /// The change log's entries of `action`, oldest first.
    async fn logged(&self, action: &str) -> Vec<Value> {
        let log = self.read(&format!("/v1/change-log?action={action}")).await;
        log["entries"].as_array().unwrap().clone()
    }

    async fn set(&self, scope: &str, value: &str) {
        let path = format!("/v1/flags/new-radio/settings/{scope}");
        self.done(Method::PUT, &path, json!({"value": value})).await;
    }

    /// How `new-radio` resolves on `device`.
    async fn resolves(&self, device: &str) -> Value {
        self.read(&format!("/v1/devices/{device}")).await["flags"][0]["resolution"].clone()
    }
}

async fn answer(response: axum::response::Response) -> (StatusCode, Value) {
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn a_new_value_of_a_marked_field_makes_its_group_with_the_device_in_it() {
    let fleet = Fleet::new().await;
    fleet.define_making("site", None).await;

    fleet.checks_in("d1", Some(json!({"site": "oslo"}))).await;
    fleet.checks_in("d2", Some(json!({"site": "oslo"}))).await;
    fleet.checks_in("d3", Some(json!({"site": "bergen"}))).await;

    let groups = fleet.groups().await;
    let oslo = &groups["site=oslo"];
    assert_eq!(oslo["devices"], json!(["d1", "d2"]));
    assert_eq!(oslo["match"], json!({"site": "oslo"}));
    assert_eq!(oslo["made_by"], "site");
    assert_eq!(groups["site=bergen"]["devices"], json!(["d3"]));

    let made = fleet.logged("make_group").await;
    assert_eq!(made.len(), 2, "{made:?}");
    let bergen = &made[1];
    assert_eq!(
        bergen["detail"],
        json!({"group": "site=bergen", "field": "site", "value": "bergen", "device": "d3"})
    );
    assert_eq!(bergen["by"], "gateway");
    assert_eq!(bergen["by_kind"], "key");
}

#[tokio::test]
async fn a_made_group_takes_flag_settings_and_the_device_joins_it_at_that_check_in() {
    let fleet = Fleet::new().await;
    fleet.define_making("site", None).await;
    fleet.checks_in("d1", Some(json!({"site": "oslo"}))).await;
    fleet.set("groups/site=oslo", "on").await;

    fleet.checks_in("d2", Some(json!({"site": "oslo"}))).await;
    assert_eq!(fleet.resolves("d2").await, "on");
}

#[tokio::test]
async fn only_a_marked_field_the_connector_sets_makes_groups() {
    let fleet = Fleet::new().await;
    let connector = json!({"on": "device", "name": "tier", "connector": true,
                           "must_be_known": false});
    fleet.define(connector).await;
    fleet
        .define(json!({"on": "device", "name": "channel", "reported": true}))
        .await;
    fleet.define(json!({"on": "device", "name": "site"})).await;
    fleet.checks_in("d1", Some(json!({"tier": "vip"}))).await;
    fleet
        .done(
            Method::PUT,
            "/v1/devices/d1/fields",
            json!({"fields": {"site": "oslo"}}),
        )
        .await;
    fleet.checks_in("d1", None).await;
    assert!(fleet.names().await.is_empty());

    for (on, name, body) in [
        ("device", "site", json!({"makes_groups": true})),
        ("device", "channel", json!({"makes_groups": true})),
    ] {
        let path = format!("/v1/fields/{on}/{name}");
        let (status, answer) = fleet.call(Method::PATCH, &path, Some(body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{name}: {answer}");
    }
    for body in [
        json!({"on": "device", "name": "a", "makes_groups": true}),
        json!({"on": "device", "name": "b", "reported": true, "makes_groups": true}),
        json!({"on": "flag", "name": "c", "makes_groups": true}),
        json!({"on": "device", "name": "d", "connector": true, "must_be_known": false,
               "max_groups": 3}),
        json!({"on": "device", "name": "e", "connector": true, "must_be_known": false,
               "makes_groups": true, "max_groups": 0}),
    ] {
        let (status, answer) = fleet.call(Method::POST, "/v1/fields", Some(body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
    }
}

#[tokio::test]
async fn a_field_marked_later_makes_groups_and_taking_the_mark_off_leaves_them_ordinary() {
    let fleet = Fleet::new().await;
    let tier = json!({"on": "device", "name": "tier", "connector": true, "must_be_known": false});
    fleet.define(tier).await;
    fleet.checks_in("d1", Some(json!({"tier": "vip"}))).await;
    assert!(fleet.names().await.is_empty());

    let path = "/v1/fields/device/tier";
    fleet
        .done(
            Method::PATCH,
            path,
            json!({"makes_groups": true, "max_groups": 5}),
        )
        .await;
    let listed = fleet.read("/v1/fields").await;
    assert_eq!(listed["makes_groups"], json!({"tier": {"max_groups": 5}}));
    // The value already held makes its group at the next check-in.
    fleet.checks_in("d1", None).await;
    assert_eq!(fleet.groups().await["tier=vip"]["made_by"], "tier");

    fleet
        .done(Method::PATCH, path, json!({"makes_groups": false}))
        .await;
    let listed = fleet.read("/v1/fields").await;
    assert!(listed.get("makes_groups").is_none(), "{listed}");
    let group = &fleet.groups().await["tier=vip"];
    assert!(group.get("made_by").is_none(), "{group}");
    assert_eq!(group["devices"], json!(["d1"]));
    // An ordinary group's conditions change.
    fleet
        .done(
            Method::PUT,
            "/v1/groups/tier=vip/match",
            json!({"match": {"tier": "gold"}}),
        )
        .await;
    fleet.checks_in("d2", Some(json!({"tier": "basic"}))).await;
    assert!(!fleet.names().await.contains(&"tier=basic".to_owned()));

    let logged = fleet.logged("edit_field").await;
    assert_eq!(
        logged[1]["detail"]["after"],
        json!({"on": "device", "name": "tier", "connector": true, "must_be_known": false})
    );
    assert_eq!(
        logged[0]["detail"]["after"],
        json!({"on": "device", "name": "tier", "connector": true, "must_be_known": false,
               "makes_groups": true, "max_groups": 5})
    );
}

/// The groups a field made keep their names, by which settings and plugins know them, and a
/// value with a group makes no second one (IOF-407).
#[tokio::test]
async fn a_renamed_fields_groups_keep_their_names_and_settings_and_an_export_carries_them() {
    let fleet = Fleet::new().await;
    fleet.define_making("tier", Some(2)).await;
    fleet.checks_in("d1", Some(json!({"tier": "gold"}))).await;
    fleet.set("groups/tier=gold", "on").await;
    let renamed = json!({"name": "plan"});
    fleet
        .done(Method::PATCH, "/v1/fields/device/tier", renamed)
        .await;

    fleet.checks_in("d2", Some(json!({"plan": "gold"}))).await;
    assert_eq!(fleet.resolves("d2").await, "on");
    fleet.checks_in("d3", Some(json!({"plan": "basic"}))).await;
    // Both count toward the limit, so a third value makes none.
    fleet.checks_in("d4", Some(json!({"plan": "vip"}))).await;
    let groups = fleet.groups().await;
    assert_eq!(fleet.names().await, ["plan=basic", "tier=gold"]);
    assert_eq!(groups["tier=gold"]["made_by"], "plan");
    assert_eq!(groups["tier=gold"]["match"], json!({"plan": "gold"}));
    assert_eq!(groups["tier=gold"]["devices"], json!(["d1", "d2"]));

    let other = Fleet::new().await;
    let file = fleet.read("/v1/export").await;
    other.done(Method::POST, "/v1/import", file).await;
    other.checks_in("d2", Some(json!({"plan": "gold"}))).await;
    let groups = other.groups().await;
    assert_eq!(groups.len(), 2, "{groups:?}");
    assert_eq!(groups["tier=gold"]["made_by"], "plan");
    assert_eq!(other.resolves("d2").await, "on");
}

#[tokio::test]
async fn a_taken_name_and_a_value_that_is_no_group_name_make_no_group() {
    let fleet = Fleet::new().await;
    fleet.define_making("site", None).await;
    fleet
        .done(Method::POST, "/v1/groups", json!({"name": "site=oslo"}))
        .await;
    fleet
        .done(
            Method::PUT,
            "/v1/groups/site=oslo/devices",
            json!({"devices": ["d9"]}),
        )
        .await;

    fleet.checks_in("d1", Some(json!({"site": "oslo"}))).await;
    fleet
        .checks_in("d2", Some(json!({"site": "bergen "})))
        .await;

    let groups = fleet.groups().await;
    assert_eq!(groups.keys().collect::<Vec<_>>(), ["site=oslo"]);
    assert_eq!(groups["site=oslo"]["devices"], json!(["d9"]));
    assert!(groups["site=oslo"].get("made_by").is_none());
    assert!(fleet.logged("make_group").await.is_empty());
}

#[tokio::test]
async fn once_the_cap_is_reached_a_new_value_makes_no_group_and_an_emptied_one_still_counts() {
    let fleet = Fleet::new().await;
    fleet.define_making("site", Some(1)).await;
    fleet.checks_in("d1", Some(json!({"site": "oslo"}))).await;
    // d1 moves, so site=oslo is empty, and it still counts toward the cap.
    fleet.checks_in("d1", Some(json!({"site": "bergen"}))).await;
    assert_eq!(fleet.names().await, ["site=oslo"]);
    assert_eq!(fleet.groups().await["site=oslo"]["devices"], json!([]));

    // Removing it makes room.
    fleet
        .done(Method::DELETE, "/v1/groups/site=oslo", Value::Null)
        .await;
    fleet.checks_in("d1", None).await;
    assert_eq!(fleet.names().await, ["site=bergen"]);
}

#[tokio::test]
async fn an_emptied_group_keeps_its_settings_for_a_device_that_comes_back() {
    let fleet = Fleet::new().await;
    fleet.define_making("site", None).await;
    fleet.checks_in("d1", Some(json!({"site": "oslo"}))).await;
    fleet.set("groups/site=oslo", "on").await;

    fleet.checks_in("d1", Some(json!({"site": "bergen"}))).await;
    assert_eq!(fleet.resolves("d1").await, "off");
    assert_eq!(fleet.groups().await["site=oslo"]["devices"], json!([]));

    fleet.checks_in("d1", Some(json!({"site": "oslo"}))).await;
    assert_eq!(fleet.resolves("d1").await, "on");
}

#[tokio::test]
async fn a_removed_made_group_comes_back_at_the_next_check_in_with_its_value() {
    let fleet = Fleet::new().await;
    fleet.define_making("site", None).await;
    fleet.checks_in("d1", Some(json!({"site": "oslo"}))).await;

    fleet
        .done(Method::DELETE, "/v1/groups/site=oslo", Value::Null)
        .await;
    assert!(fleet.names().await.is_empty());
    let removed = fleet.logged("delete_group").await;
    assert_eq!(removed[0]["detail"], json!({"group": "site=oslo"}));

    fleet.checks_in("d1", None).await;
    assert_eq!(fleet.groups().await["site=oslo"]["devices"], json!(["d1"]));
}

#[tokio::test]
async fn a_made_groups_condition_and_devices_can_not_be_changed() {
    let fleet = Fleet::new().await;
    fleet.define_making("site", None).await;
    fleet.checks_in("d1", Some(json!({"site": "oslo"}))).await;

    for (method, path, body) in [
        (
            Method::PUT,
            "/v1/groups/site=oslo/match",
            json!({"match": {"site": "bergen"}}),
        ),
        (
            Method::PUT,
            "/v1/groups/site=oslo/match",
            json!({"conditions": []}),
        ),
        (
            Method::PUT,
            "/v1/groups/site=oslo/devices",
            json!({"devices": ["d2"]}),
        ),
    ] {
        let (status, answer) = fleet.call(method, path, Some(body)).await;
        assert_eq!(status, StatusCode::CONFLICT, "{path}: {answer}");
    }
    assert_eq!(
        fleet.groups().await["site=oslo"]["match"],
        json!({"site": "oslo"})
    );
}

#[tokio::test]
async fn a_group_is_removed_only_when_nothing_names_it() {
    let fleet = Fleet::new().await;
    fleet
        .done(Method::POST, "/v1/groups", json!({"name": "beta"}))
        .await;
    fleet.set("groups/beta", "on").await;
    let (status, answer) = fleet.call(Method::DELETE, "/v1/groups/beta", None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{answer}");
    assert!(
        answer["error"].as_str().unwrap().contains("new-radio"),
        "{answer}"
    );
    fleet.set("groups/beta", "unset").await;

    // An editor removes none.
    let editor = json!({"name": "bob", "kind": "operator", "role": "editor"});
    let bob = fleet.done(Method::POST, "/v1/keys", editor).await;
    let bob_key = bob["key"].as_str().unwrap();
    let (status, answer) = fleet
        .call_as(bob_key, Method::DELETE, "/v1/groups/beta", None)
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");

    fleet
        .done(Method::DELETE, "/v1/groups/beta", Value::Null)
        .await;
    let (status, _) = fleet.call(Method::DELETE, "/v1/groups/beta", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
