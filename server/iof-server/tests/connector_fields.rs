//! Field values a connector gives with a device's check-in (IOF-348, IOF-349, IOF-343):
//! through the connector's check-in call, and refused every other way. See "From the
//! connector" in `design/lookup.md` and `design/fields.md`.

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

use iof_protocol::vectors::{self, open_sign1};
use iof_server::config::SignerConfig;
use iof_server::roles::Role;
use iof_server::server::{App, routes};
use iof_server::signer::Signer;
use iof_server::{api, database, keys};

const NOW: i64 = 1_764_633_600_000;

struct Fleet {
    dir: tempfile::TempDir,
    pool: Pool,
    /// The key of the admin "alice".
    alice: String,
    /// A connector's key.
    connector: String,
}

/// A full report of `device`, protocol version [1, 0], which declares `new-radio`, with
/// `fields` under key 8 when given.
fn report(device: &str, sequence: u8, fields: Option<&[(&str, &str)]>) -> String {
    let mut e = minicbor::Encoder::new(Vec::new());
    e.map(4 + u64::from(fields.is_some())).unwrap();
    e.u8(0)
        .unwrap()
        .array(2)
        .unwrap()
        .u8(1)
        .unwrap()
        .u8(0)
        .unwrap();
    e.u8(1).unwrap().str(device).unwrap();
    e.u8(2).unwrap().u8(sequence).unwrap();
    e.u8(4).unwrap().map(3).unwrap();
    e.u8(0).unwrap().str("1.0.0").unwrap();
    e.u8(1).unwrap().str("A").unwrap();
    e.u8(2).unwrap().array(1).unwrap().array(2).unwrap();
    e.str("new-radio").unwrap().bool(false).unwrap();
    if let Some(fields) = fields {
        e.u8(8).unwrap().map(fields.len() as u64).unwrap();
        for (name, value) in fields {
            e.str(name).unwrap().str(value).unwrap();
        }
    }
    BASE64.encode(e.into_writer())
}

impl Fleet {
    /// A server with the flag `new-radio` and a connector's key, and the device "d1",
    /// which has checked in and declares the flag.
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
            .checks_in(json!({"report": report("d1", 1, None)}))
            .await;
        fleet
    }

    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let router = api::router(self.pool.clone(), false, Arc::new(|| NOW), Vec::new());
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {}", self.alice));
        let request = match body {
            Some(body) => request
                .header("content-type", "application/json")
                .body(Body::from(body.to_string())),
            None => request.body(Body::empty()),
        }
        .unwrap();
        answer(router.oneshot(request).await.unwrap()).await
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

    /// Checks "d1" in through the connector's call with the connector's key and `body`,
    /// and returns the status and the answer.
    async fn check_in_as(&self, token: &str, body: Value) -> (StatusCode, Value) {
        let router = routes(Arc::new(App::new(self.pool.clone(), self.signer())), false);
        let request = Request::post("/connector/v1/devices/d1/check-ins")
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        answer(router.oneshot(request).await.unwrap()).await
    }

    /// Checks "d1" in, which must succeed, and returns the answer.
    async fn checks_in(&self, body: Value) -> Value {
        let (status, answer) = self.check_in_as(&self.connector, body).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        answer
    }

    async fn define(&self, body: Value) {
        self.done(Method::POST, "/v1/fields", body).await;
    }

    /// Defines `name` as a device field the connector sets, which need not be known.
    async fn define_connector(&self, name: &str) {
        let body = json!({"on": "device", "name": name, "connector": true, "must_be_known": false});
        self.define(body).await;
    }

    /// Makes `group`, defined by `terms`.
    async fn matching(&self, group: &str, terms: Value) {
        self.done(Method::POST, "/v1/groups", json!({"name": group}))
            .await;
        let path = format!("/v1/groups/{group}/match");
        self.done(Method::PUT, &path, json!({"match": terms})).await;
    }

    async fn set(&self, scope: &str, value: &str) {
        let path = format!("/v1/flags/new-radio/settings/{scope}");
        self.done(Method::PUT, &path, json!({"value": value})).await;
    }

    /// The values of "d1", and where each came from; null for none.
    async fn values(&self) -> (Value, Value) {
        let shown = self.read("/v1/devices/d1").await;
        (shown["fields"].clone(), shown["field_sources"].clone())
    }

    /// How `new-radio` resolves on "d1".
    async fn resolves(&self) -> Value {
        self.read("/v1/devices/d1").await["flags"][0]["resolution"].clone()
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

/// Whether the set in a check-in's answer lists `new-radio` on. No flag here is disabled,
/// and a set of protocol version [1, 0] names its flags, so it names the flag only then.
fn lists_on(answer: &Value) -> bool {
    let set = BASE64.decode(answer["flag_set"].as_str().unwrap()).unwrap();
    let (_, payload, _) = open_sign1(&set);
    payload.windows(9).any(|bytes| bytes == b"new-radio")
}

#[tokio::test]
async fn a_value_the_connector_gives_joins_the_device_to_a_group_and_that_check_ins_set_follows_it()
{
    let fleet = Fleet::new().await;
    fleet.define_connector("channel").await;
    fleet.matching("beta", json!({"channel": "beta"})).await;
    fleet.set("groups/beta", "on").await;
    assert_eq!(fleet.resolves().await, "off");

    // The same report again, which is ignored as one, still carries the values.
    let body = json!({"report": report("d1", 1, None), "fields": {"channel": "beta"}});
    let answer = fleet.checks_in(body).await;
    assert!(lists_on(&answer), "{answer}");

    let (fields, sources) = fleet.values().await;
    assert_eq!(fields, json!({"channel": "beta"}));
    assert_eq!(sources["channel"]["source"], "connector");
    assert!(sources["channel"]["at"].as_i64().unwrap() > NOW);
    assert_eq!(fleet.resolves().await, "on");
}

#[tokio::test]
async fn fields_replace_the_connectors_values_and_a_check_in_without_them_keeps_them() {
    let fleet = Fleet::new().await;
    fleet.define_connector("channel").await;
    fleet.define_connector("tier").await;
    fleet.define(json!({"on": "device", "name": "site"})).await;
    fleet
        .done(
            Method::PUT,
            "/v1/devices/d1/fields",
            json!({"fields": {"site": "oslo"}}),
        )
        .await;

    let both = json!({"channel": "beta", "tier": "vip"});
    fleet.checks_in(json!({"fields": both})).await;
    let (_, sources) = fleet.values().await;
    let at = sources["channel"]["at"].clone();
    // With no fields, the values stay.
    fleet.checks_in(json!({})).await;
    fleet
        .checks_in(json!({"report": report("d1", 2, None)}))
        .await;
    assert_eq!(
        fleet.values().await.0,
        json!({"channel": "beta", "tier": "vip", "site": "oslo"})
    );
    // Fields replace every value the connector set; one it repeats keeps its time.
    fleet
        .checks_in(json!({"fields": {"channel": "beta"}}))
        .await;
    let (fields, sources) = fleet.values().await;
    assert_eq!(fields, json!({"channel": "beta", "site": "oslo"}));
    assert_eq!(sources["channel"]["at"], at);
    assert_eq!(sources["site"]["source"], "operator");
    // Empty fields clear them all, and leave the operator's.
    fleet.checks_in(json!({"fields": {}})).await;
    assert_eq!(fleet.values().await.0, json!({"site": "oslo"}));
}

/// A value an operator gave stays when the connector comes to set the field, until the
/// connector gives one of its own.
#[tokio::test]
async fn a_value_given_before_the_connector_set_the_field_stays_until_it_gives_one() {
    let fleet = Fleet::new().await;
    fleet.define(json!({"on": "device", "name": "site"})).await;
    let oslo = json!({"fields": {"site": "oslo"}});
    fleet.done(Method::PUT, "/v1/devices/d1/fields", oslo).await;
    let connector = json!({"connector": true, "must_be_known": false});
    fleet
        .done(Method::PATCH, "/v1/fields/device/site", connector)
        .await;

    fleet.checks_in(json!({"fields": {}})).await;
    let (fields, sources) = fleet.values().await;
    assert_eq!(fields, json!({"site": "oslo"}));
    assert_eq!(sources["site"]["given_by"], "operator");

    fleet.checks_in(json!({"fields": {"site": "bergen"}})).await;
    let (fields, sources) = fleet.values().await;
    assert_eq!(fields, json!({"site": "bergen"}));
    assert_eq!(sources["site"].get("given_by"), None);
    fleet.checks_in(json!({"fields": {}})).await;
    assert_eq!(fleet.values().await.0, Value::Null);
}

#[tokio::test]
async fn a_name_that_is_not_a_connector_field_is_ignored() {
    let fleet = Fleet::new().await;
    fleet.define_connector("channel").await;
    fleet.define(json!({"on": "device", "name": "site"})).await;
    fleet
        .define(json!({"on": "device", "name": "battery", "reported": true}))
        .await;
    fleet.define(json!({"on": "flag", "name": "team"})).await;
    let fields = json!({
        "channel": "beta",
        "site": "oslo",
        "battery": "low",
        "team": "radio",
        "nobody": 7,
    });
    fleet.checks_in(json!({"fields": fields})).await;
    assert_eq!(fleet.values().await.0, json!({"channel": "beta"}));
}

#[tokio::test]
async fn fields_that_do_not_fit_take_none_of_them_and_the_check_in_succeeds() {
    let fleet = Fleet::new().await;
    fleet.define_connector("channel").await;
    fleet.define_connector("tier").await;
    let good = json!({"channel": "beta", "tier": "vip"});
    fleet.checks_in(json!({"fields": good})).await;
    for bad in [
        json!("channel=dev"),
        json!(["channel", "dev"]),
        json!(7),
        json!({"channel": "dev", "tier": 3}),
        json!({"channel": "dev", "tier": ""}),
        json!({"channel": "dev", "tier": "a\nb"}),
        json!({"channel": "dev", "tier": null}),
    ] {
        let body = json!({"report": report("d1", 1, None), "fields": bad});
        let (status, answer) = fleet.check_in_as(&fleet.connector, body).await;
        assert_eq!(status, StatusCode::OK, "{bad}: {answer}");
        assert_eq!(fleet.values().await.0, good, "{bad}");
    }
}

#[tokio::test]
async fn only_the_connectors_check_in_sets_a_connector_field() {
    let fleet = Fleet::new().await;
    fleet.define_connector("channel").await;
    fleet.define(json!({"on": "device", "name": "site"})).await;

    // Not an operator's key, nor none.
    for token in ["", fleet.alice.as_str()] {
        let body = json!({"fields": {"channel": "beta"}});
        let (status, _) = fleet.check_in_as(token, body).await;
        assert!(status.is_client_error());
    }
    // Not an operator through the API.
    let (status, answer) = fleet
        .call(
            Method::PUT,
            "/v1/devices/d1/fields",
            Some(json!({"fields": {"channel": "beta"}})),
        )
        .await;
    assert_eq!(
        (status, answer),
        (
            StatusCode::CONFLICT,
            json!({"error": "the device field \"channel\" is set by the connector, so no operator sets it"})
        )
    );
    // Not the device, in its report.
    let body = json!({"report": report("d1", 2, Some(&[("channel", "dev")]))});
    fleet.checks_in(body).await;
    assert_eq!(fleet.values().await.0, Value::Null);

    // An operator replacing the values they set keeps the connector's.
    fleet
        .checks_in(json!({"fields": {"channel": "beta"}}))
        .await;
    fleet
        .done(
            Method::PUT,
            "/v1/devices/d1/fields",
            json!({"fields": {"site": "oslo"}}),
        )
        .await;
    fleet
        .done(Method::PUT, "/v1/devices/d1/fields", json!({"fields": {}}))
        .await;
    assert_eq!(fleet.values().await.0, json!({"channel": "beta"}));
    // A connector's values are not in the change log.
    let log = fleet.read("/v1/change-log").await.to_string();
    assert!(!log.contains("beta"), "{log}");
}

#[tokio::test]
async fn an_export_leaves_out_a_connector_fields_values_and_keeps_its_definition() {
    let fleet = Fleet::new().await;
    fleet.define_connector("channel").await;
    fleet
        .checks_in(json!({"fields": {"channel": "beta"}}))
        .await;
    let (status, exported) = fleet.call(Method::GET, "/v1/export", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        exported["fields"],
        json!([{"on": "device", "name": "channel", "connector": true, "must_be_known": false}])
    );
    assert_eq!(exported["devices"], json!([]));
}

#[tokio::test]
async fn a_connector_field_is_a_device_field_of_one_source_that_says_whether_it_must_be_known() {
    let fleet = Fleet::new().await;
    for (body, refusal) in [
        (
            json!({"on": "device", "name": "tier", "connector": true}),
            "a field the connector sets must say whether it must be known",
        ),
        (
            json!({"on": "flag", "name": "tier", "connector": true, "must_be_known": false}),
            "only a device field is set by the connector",
        ),
        (
            json!({"on": "device", "name": "tier", "connector": true, "reported": true,
                   "must_be_known": false}),
            "a field has one source: reported by devices, set by the connector or set by a plugin",
        ),
    ] {
        let answer = fleet.call(Method::POST, "/v1/fields", Some(body)).await;
        assert_eq!(
            answer,
            (StatusCode::BAD_REQUEST, json!({"error": refusal})),
            "{refusal}"
        );
    }
    fleet.define_connector("channel").await;
    let tier = json!({"on": "device", "name": "tier", "connector": true, "must_be_known": true});
    let created = fleet.done(Method::POST, "/v1/fields", tier.clone()).await;
    assert_eq!(created, tier);
    fleet
        .define(json!({"on": "device", "name": "site", "must_be_known": false}))
        .await;
    assert_eq!(
        fleet.read("/v1/fields").await,
        json!({
            "device": ["channel", "site", "tier"],
            "flag": [],
            "connector": ["channel", "tier"],
            "must_be_known": ["tier"],
        })
    );
}

#[tokio::test]
async fn a_device_with_no_value_for_a_connector_field_that_must_be_known_is_held_off_until_it_has_one()
 {
    let fleet = Fleet::new().await;
    let tier = json!({"on": "device", "name": "tier", "connector": true, "must_be_known": true});
    fleet.define(tier).await;
    fleet.matching("vip", json!({"tier": "vip"})).await;
    fleet.set("all", "on").await;
    fleet.set("groups/vip", "off").await;
    assert_eq!(fleet.resolves().await, "off");

    let answer = fleet
        .checks_in(json!({"fields": {"tier": "standard"}}))
        .await;
    assert!(lists_on(&answer), "{answer}");
    assert_eq!(fleet.resolves().await, "on");
    let answer = fleet.checks_in(json!({"fields": {"tier": "vip"}})).await;
    assert!(!lists_on(&answer), "{answer}");
}
