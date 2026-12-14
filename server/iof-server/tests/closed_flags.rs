//! A database made when a flag was made default, deprecated or retired keeps what each
//! device runs, and its change log, once a flag is closed as kept or dropped instead. It
//! runs on SQLite, and on PostgreSQL when `IOF_TEST_POSTGRES` is set.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::AnyPool;
use tower::ServiceExt;

use iof_server::database::{self, Location};
use iof_server_test_support::database::database as location;

/// The last migration of each directory before the states changed.
const SQLITE_BEFORE: i64 = 23;
const POSTGRES_BEFORE: i64 = 8;

/// A flag in each state, and a disabled one in each, all declared by one device.
const HELD: &str = r#"
INSERT INTO flags (name, description, created_at, state, state_since) VALUES
    ('a-new', '', 1, 'active', 1), ('b-shipped', '', 1, 'made_default', 2),
    ('c-old', '', 1, 'deprecated', 3), ('d-gone', '', 1, 'retired', 4),
    ('e-new', '', 1, 'active', 5), ('f-shipped', '', 1, 'made_default', 6),
    ('g-old', '', 1, 'deprecated', 7), ('h-gone', '', 1, 'retired', 8);
INSERT INTO settings (flag, scope, scope_id, value) VALUES
    ('a-new', 'all', '', 'on'), ('b-shipped', 'all', '', 'on'), ('c-old', 'all', '', 'off'),
    ('d-gone', 'all', '', 'on'), ('e-new', 'all', '', 'on'), ('f-shipped', 'all', '', 'on'),
    ('g-old', 'all', '', 'on'), ('h-gone', 'all', '', 'on');
INSERT INTO disabled_flags (flag, disabled_by, disabled_at) VALUES
    ('e-new', 'boss', 11), ('f-shipped', 'boss', 12), ('g-old', 'boss', 13), ('h-gone', 'boss', 14);
INSERT INTO devices (id, first_check_in, last_check_in, declared_flags) VALUES
    ('d1', 1, 2, '[["a-new",false],["b-shipped",false],["c-old",false],["d-gone",false],
                   ["e-new",false],["f-shipped",false],["g-old",false],["h-gone",false]]');
INSERT INTO roles (project, name, permissions, created_at) VALUES
    ('default', 'finisher', '["devices.read","flags.delete"]', 1),
    ('default', 'setter', '["flags.set"]', 1);
INSERT INTO change_log (at, key_name, action, detail) VALUES
    (1, 'boss', 'set_state', '{"flag":"b-shipped","from":"active","state":"made_default"}'),
    (2, 'boss', 'set_state', '{"flag":"c-old","from":"active","state":"deprecated"}'),
    (3, 'boss', 'set_state', '{"devices":1,"flag":"d-gone","forced":true,"from":"deprecated","state":"retired"}'),
    (4, 'boss', 'delete_flag', '{"flag":"deleted"}');
INSERT INTO api_keys (id, name, kind, fingerprint, created_by, created_at, role, install_admin)
    VALUES (1, 'boss', 'operator', FINGERPRINT, 'test', 1, 'admin', 1);
"#;

/// The server on a database in `HELD`'s state, as the schema before the change holds it,
/// migrated.
async fn upgraded(dir: &tempfile::TempDir) -> AnyPool {
    let location = location(dir.path());
    let mut connection = database::open(location.clone()).await.unwrap();
    let token = hex::encode(Sha256::digest(b"token"));
    let (mut before, last, fingerprint) = match &location {
        Location::Sqlite(_) => (sqlx::migrate!(), SQLITE_BEFORE, format!("x'{token}'")),
        Location::Postgres(_) => (
            sqlx::migrate!("./migrations-postgres"),
            POSTGRES_BEFORE,
            format!("'\\x{token}'::bytea"),
        ),
    };
    before.migrations = before
        .iter()
        .filter(|migration| migration.version <= last)
        .cloned()
        .collect();
    before.run(&mut connection).await.unwrap();
    let held = HELD.replace("FINGERPRINT", &fingerprint);
    sqlx::raw_sql(sqlx::AssertSqlSafe(held))
        .execute(&mut connection)
        .await
        .unwrap();
    drop(connection);
    database::migrate(location.clone()).await.unwrap();
    database::pool(location).await.unwrap()
}

async fn call(pool: &AnyPool, method: Method, path: &str, body: Value) -> (StatusCode, Value) {
    let router = iof_server::api::router(pool.clone(), false, Arc::new(|| 5), Vec::new());
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header("authorization", "Bearer token")
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let response = router.oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or_default())
}

async fn get(pool: &AnyPool, path: &str) -> Value {
    let (status, answer) = call(pool, Method::GET, path, Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{path}: {answer}");
    answer
}

#[tokio::test]
async fn each_flag_gives_a_device_what_it_gave_and_retired_becomes_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let pool = upgraded(&dir).await;

    let flags = get(&pool, "/v1/flags").await;
    let device = get(&pool, "/v1/devices/d1").await;
    let each = |answer: &Value| answer["flags"].as_array().unwrap().clone();
    let held: Vec<Value> = std::iter::zip(each(&flags), each(&device))
        .map(|(flag, on_device)| {
            assert_eq!(flag["name"], on_device["name"]);
            let disabled = &flag["disabled"]["at"];
            json!([
                flag["name"],
                flag["state"],
                flag["state_since"],
                disabled,
                on_device["resolution"]
            ])
        })
        .collect();
    assert_eq!(
        held,
        [
            json!(["a-new", "active", 1, null, "on"]),
            json!(["b-shipped", "active", 2, null, "on"]),
            json!(["c-old", "active", 3, null, "off"]),
            json!(["d-gone", "dropped", 4, null, "dropped"]),
            json!(["e-new", "active", 5, 11, "disabled"]),
            json!(["f-shipped", "active", 6, 12, "disabled"]),
            json!(["g-old", "active", 7, 13, "disabled"]),
            json!(["h-gone", "dropped", 8, 14, "dropped"]),
        ]
    );

    // What was final before is reopened, and one that was disabled is so still.
    for (name, resolution) in [("d-gone", "on"), ("h-gone", "disabled")] {
        let path = format!("/v1/flags/{name}/state");
        let (status, answer) = call(&pool, Method::PUT, &path, json!({"state": "active"})).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{answer}");
        let device = get(&pool, "/v1/devices/d1").await;
        let flag = each(&device).into_iter().find(|flag| flag["name"] == name);
        assert_eq!(flag.unwrap()["resolution"], resolution, "{name}");
    }
}

#[tokio::test]
async fn who_could_retire_a_flag_can_close_one() {
    let dir = tempfile::tempdir().unwrap();
    let pool = upgraded(&dir).await;

    let roles = get(&pool, "/v1/roles").await;
    let permissions = |name: &str| {
        let roles = roles["roles"].as_array().unwrap();
        roles.iter().find(|role| role["name"] == name).unwrap()["permissions"].clone()
    };
    assert_eq!(
        permissions("finisher"),
        json!(["devices.read", "flags.close", "flags.delete"])
    );
    assert_eq!(permissions("setter"), json!(["flags.set"]));
}

#[tokio::test]
async fn the_change_log_keeps_the_states_it_was_written_with() {
    let dir = tempfile::tempdir().unwrap();
    let pool = upgraded(&dir).await;

    let log = get(&pool, "/v1/change-log?action=set_state").await;
    let details: Vec<&Value> = log["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| &entry["detail"])
        .collect();
    assert_eq!(
        details,
        [
            &json!({"flag": "b-shipped", "from": "active", "state": "made_default"}),
            &json!({"flag": "c-old", "from": "active", "state": "deprecated"}),
            &json!({"flag": "d-gone", "from": "deprecated", "state": "retired",
                    "forced": true, "devices": 1}),
        ]
    );
}

/// Nothing says which flags devices once declared, so none of them gives up its name.
#[tokio::test]
async fn a_flag_from_before_keeps_its_name_when_it_is_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let pool = upgraded(&dir).await;
    sqlx::query("DELETE FROM devices")
        .execute(&pool)
        .await
        .unwrap();

    let (status, answer) = call(&pool, Method::DELETE, "/v1/flags/a-new", Value::Null).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{answer}");

    let flag = json!({"name": "a-new"});
    let (status, answer) = call(&pool, Method::POST, "/v1/flags", flag).await;
    assert_eq!(status, StatusCode::CONFLICT, "{answer}");
}
