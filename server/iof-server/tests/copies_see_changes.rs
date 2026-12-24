//! What a copy remembers of a project is never older than the last change through any copy:
//! each kind of change through one is seen at the next check-in through another (IOF-53,
//! IOF-73, IOF-243). See "What a copy remembers" in `design/server.md`.
//!
//! Two servers on one database stand for two copies, on SQLite as on PostgreSQL.

use std::os::unix::fs::PermissionsExt;

use axum::http::{Method, StatusCode};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Value, json};

use iof_protocol::flag_set::listed_on;
use iof_protocol::report::{Declared, Full, Report};
use iof_server::config::SignerConfig;
use iof_server::sets::check_in;
use iof_server::signer::Signer;

// The support is shared with the tests of plugins, which use all of it.
#[allow(dead_code)]
#[path = "support/plugins.rs"]
mod support;
use support::Install;

/// The copy changes are made through, and the one the device `d1` checks in with.
struct Copies {
    changed: Install,
    served: Install,
}

impl Copies {
    /// `d1` has checked in through the second copy, which remembers the project and the key
    /// by now, and declares `radio` and `beam`. Only `radio` is there.
    async fn new() -> Self {
        let changed = Install::new().await;
        changed.flag("radio").await;
        let served = changed.restarted().await;
        let key = served.dir.path().join("signing.pem");
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
        let signer = Signer::open(&SignerConfig::File {
            path: key,
            key_id: 1,
        })
        .unwrap();
        let report = Report {
            version: (1, 0),
            device_id: "d1".to_owned(),
            sequence: 1,
            held_set: None,
            full: Some(Full {
                firmware_version: "1.0.0".to_owned(),
                hardware_revision: "B".to_owned(),
                declared: ["radio", "beam"]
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
        check_in(
            &served.pool,
            Some(&signer),
            "default",
            "d1",
            Some(&report),
            support::NOW,
        )
        .await
        .unwrap();
        let copies = Self { changed, served };
        copies.gets("radio", false, "nothing sets it").await;
        copies
    }

    /// A change through the first copy.
    async fn change(&self, method: Method, path: &str, body: Value) -> Value {
        let body = (!body.is_null()).then_some(body);
        self.changed.ok(method, path, body).await
    }

    async fn check_in(&self, key: &str) -> (StatusCode, Value) {
        self.served
            .call(
                key,
                "default",
                Method::POST,
                "/connector/v1/devices/d1/check-ins",
                Some(json!({})),
            )
            .await
    }

    /// Whether `flag` is on in the set the next check-in through the second copy gets.
    async fn gets(&self, flag: &str, on: bool, after: &str) {
        let (status, answer) = self.check_in(&self.served.connector).await;
        assert_eq!(status, StatusCode::OK, "after {after}: {answer}");
        let set = BASE64.decode(answer["flag_set"].as_str().unwrap()).unwrap();
        assert_eq!(
            listed_on(&set, flag).unwrap().is_some(),
            on,
            "after {after}"
        );
    }
}

#[tokio::test]
async fn each_kind_of_change_through_one_copy_is_seen_at_the_next_check_in_through_the_other() {
    use Method as M;
    let copies = Copies::new().await;
    let radio = |rest: &str| format!("/v1/flags/radio/{rest}");
    let changes = [
        (M::PUT, radio("settings/all"), json!({"value": "on"}), true),
        (M::PUT, radio("disable"), Value::Null, false),
        (M::DELETE, radio("disable"), Value::Null, false),
        (
            M::PUT,
            radio("settings/all"),
            json!({"value": "100%"}),
            true,
        ),
        (M::PUT, radio("limits"), json!({"hardware": ["A"]}), false),
        (M::PUT, radio("limits"), json!({"hardware": ["B"]}), true),
        (M::PUT, radio("freeze"), Value::Null, true),
        // Frozen, it is on for the devices it was on for, whatever its settings say.
        (M::PUT, radio("settings/all"), json!({"value": "off"}), true),
        (M::DELETE, radio("freeze"), Value::Null, false),
        (
            M::PUT,
            radio("settings/devices/d1"),
            json!({"value": "on"}),
            true,
        ),
        (
            M::PUT,
            radio("settings/devices/d1"),
            json!({"value": "unset"}),
            false,
        ),
        (
            M::POST,
            "/v1/fields".into(),
            json!({"on": "device", "name": "site"}),
            false,
        ),
        (M::POST, "/v1/groups".into(), json!({"name": "oslo"}), false),
        (
            M::PUT,
            radio("settings/groups/oslo"),
            json!({"value": "on"}),
            false,
        ),
        (
            M::PUT,
            "/v1/groups/oslo/devices".into(),
            json!({"devices": ["d1"]}),
            true,
        ),
        (
            M::PUT,
            "/v1/groups/oslo/devices".into(),
            json!({"devices": []}),
            false,
        ),
        (
            M::PUT,
            "/v1/groups/oslo/match".into(),
            json!({"match": {"site": "oslo"}}),
            false,
        ),
        (
            M::PUT,
            "/v1/devices/d1/fields".into(),
            json!({"fields": {"site": "oslo"}}),
            true,
        ),
        (
            M::PUT,
            "/v1/groups/oslo/match".into(),
            json!({"match": {"site": "rome"}}),
            false,
        ),
        (
            M::PUT,
            "/v1/groups/oslo/match".into(),
            json!({"conditions": ["site=oslo", "firmware.version>=2.0.0"], "any": true}),
            true,
        ),
        (
            M::PUT,
            "/v1/standing-exclusions/oslo".into(),
            json!({"why": "never"}),
            false,
        ),
        (
            M::DELETE,
            "/v1/standing-exclusions/oslo".into(),
            Value::Null,
            true,
        ),
        (
            M::PUT,
            radio("settings/groups/oslo"),
            json!({"value": "unset"}),
            false,
        ),
        // The device has no value for a field that must be known, which a group that keeps
        // some devices off uses.
        (M::PUT, radio("settings/all"), json!({"value": "on"}), true),
        (
            M::POST,
            "/v1/groups".into(),
            json!({"name": "listed"}),
            true,
        ),
        (
            M::POST,
            "/v1/fields".into(),
            json!({"on": "device", "name": "owner", "connector": true, "must_be_known": true}),
            true,
        ),
        (
            M::PUT,
            "/v1/groups/listed/match".into(),
            json!({"match": {"owner": "us"}}),
            true,
        ),
        (
            M::PUT,
            radio("settings/groups/listed"),
            json!({"value": "off"}),
            false,
        ),
        (
            M::PUT,
            radio("settings/groups/listed"),
            json!({"value": "unset"}),
            true,
        ),
        (M::PUT, radio("state"), json!({"state": "dropped"}), false),
        (M::PUT, radio("state"), json!({"state": "active"}), true),
        (M::PUT, radio("state"), json!({"state": "kept"}), true),
    ];
    for (method, path, body, on) in changes {
        let what = format!("{method} {path} {body}");
        copies.change(method, &path, body).await;
        copies.gets("radio", on, &what).await;
    }
    copies
        .change(M::POST, "/v1/flags", json!({"name": "beam"}))
        .await;
    copies.gets("beam", false, "beam is made").await;
    copies
        .change(
            M::PUT,
            "/v1/flags/beam/settings/all",
            json!({"value": "on"}),
        )
        .await;
    copies.gets("beam", true, "beam is on").await;
}

/// IOF-73: the copy that remembers a key refuses it at the first call after it is revoked
/// through another, applies nothing of that call, and accepts a key made since.
#[tokio::test]
async fn a_key_revoked_through_one_copy_is_refused_at_once_by_the_other() {
    let copies = Copies::new().await;
    let keys = copies.changed.ok(Method::GET, "/v1/keys", None).await;
    let connector = keys["keys"]
        .as_array()
        .unwrap()
        .iter()
        .find(|key| key["name"] == "lwm2m")
        .unwrap();
    let path = format!("/v1/keys/{}", connector["id"]);

    let (before, _) = copies.check_in(&copies.served.connector).await;
    copies.change(Method::DELETE, &path, Value::Null).await;
    // The device's set is still current, so one read would answer the check-in.
    let (current, _) = copies.check_in(&copies.served.connector).await;
    sqlx::query("DELETE FROM device_sets")
        .execute(&mut *iof_server_test_support::database::connection(&copies.changed.pool).await)
        .await
        .unwrap();
    let (status, _) = copies.check_in(&copies.served.connector).await;
    let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM device_sets")
        .fetch_one(copies.changed.pool.raw())
        .await
        .unwrap();
    let made = copies
        .change(
            Method::POST,
            "/v1/keys",
            json!({"name": "next", "kind": "connector"}),
        )
        .await;
    let (next, _) = copies.check_in(made["key"].as_str().unwrap()).await;
    let (again, _) = copies.check_in(&copies.served.connector).await;

    assert_eq!(
        (before, current),
        (StatusCode::OK, StatusCode::UNAUTHORIZED)
    );
    assert_eq!((status, kept), (StatusCode::UNAUTHORIZED, 0));
    assert_eq!((next, again), (StatusCode::OK, StatusCode::UNAUTHORIZED));
}

/// IOF-386: a key goes with its project when it is renamed, and another project given the
/// old name is not taken for it.
#[tokio::test]
async fn a_project_renamed_through_one_copy_keeps_its_key_and_settings_on_the_other() {
    let copies = Copies::new().await;
    copies
        .change(
            Method::PUT,
            "/v1/flags/radio/settings/all",
            json!({"value": "on"}),
        )
        .await;
    copies.gets("radio", true, "radio is on").await;

    copies
        .change(
            Method::PUT,
            "/v1/projects/default/name",
            json!({"name": "home"}),
        )
        .await;
    copies.gets("radio", true, "the rename").await;
    let old = json!({"name": "default"});
    let (made, answer) = copies
        .changed
        .call(
            &copies.changed.root,
            "home",
            Method::POST,
            "/v1/projects",
            Some(old),
        )
        .await;
    assert!(made.is_success(), "{answer}");
    copies.gets("radio", true, "another has the old name").await;
}
