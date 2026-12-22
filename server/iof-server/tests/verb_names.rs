//! A database made when some actions were named with a verb the web UI design's list replaces
//! (design/ui/decisions/2026-12-18-one-set-of-verbs.md) reads each entry of its change logs
//! under the new name, the names inside an entry's detail included. It runs on SQLite, and on
//! PostgreSQL when `IOF_TEST_POSTGRES` is set.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use iof_server::database::Pool;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tower::ServiceExt;

use iof_server::database::{self, Location};
use iof_server_test_support::database::database as location;

/// The version of the migration that renames them in each directory: the install is made at
/// every migration before it.
const SQLITE_RENAMES: i64 = 42;
const POSTGRES_RENAMES: i64 = 29;

/// What an install held, under the names of before.
const HELD: &str = r#"
INSERT INTO change_log (id, at, key_name, action, detail) VALUES
    (1, 1, 'boss', 'remove_device', '{"device":"d1"}'),
    (2, 1, 'boss', 'remove_group', '{"group":"lab"}'),
    (3, 1, 'boss', 'update_team', '{"id":2,"name":"radio"}'),
    (4, 1, 'boss', 'set_role', '{"name":"stopper","permissions":["flags.disable"]}'),
    (5, 1, 'boss', 'set_webhook', '{"events":["flag.created"],"id":1,"url":"https://e.example"}'),
    (6, 1, 'boss', 'set_decision_hook', '{"id":1,"url":"https://d.example"}'),
    (7, 1, 'boss', 'set_flag_template', '{"name":"radio"}'),
    (8, 1, 'boss', 'import', '{"changes":[{"action":"set_flag_template","name":"radio"},{"action":"create_flag","name":"set_role"}],"flags":[]}'),
    (9, 1, 'boss', 'plugin_action', '{"action":"schedule-template-remove","plugin":"rollout-schedules"}'),
    (10, 1, 'boss', 'deny_change', '{"change":{"action":"change_group_devices"},"hooks":[]}'),
    (11, 1, 'boss', 'create_flag', '{"name":"remove_device"}');
INSERT INTO install_log (at, by_name, by_kind, by_id, action, detail) VALUES
    (1, 'boss', 'key', 1, 'update_plugin', '{"name":"watch"}'),
    (2, 'boss', 'key', 1, 'remove_plugin', '{"name":"watch"}');
INSERT INTO api_keys (id, name, kind, fingerprint, created_by, created_at, role, install_admin)
    VALUES (1, 'boss', 'operator', FINGERPRINT, 'test', 1, 'admin', 1);
"#;

/// An install in `HELD`'s state, as the schema before the renames holds it.
async fn earlier(location: &Location) {
    let mut connection = database::open(location.clone()).await.unwrap();
    let (mut before, renames, bytes): (_, _, fn(&str) -> String) = match location {
        Location::Sqlite(_) => (sqlx::migrate!(), SQLITE_RENAMES, |hex| format!("x'{hex}'")),
        Location::Postgres(_) => (
            sqlx::migrate!("./migrations-postgres"),
            POSTGRES_RENAMES,
            |hex| format!("'\\x{hex}'::bytea"),
        ),
    };
    before.migrations = before
        .iter()
        .filter(|migration| migration.version < renames)
        .cloned()
        .collect();
    before.run(&mut connection).await.unwrap();
    let held = HELD.replace(
        "FINGERPRINT",
        &bytes(&hex::encode(Sha256::digest(b"token"))),
    );
    sqlx::raw_sql(sqlx::AssertSqlSafe(held))
        .execute(&mut connection)
        .await
        .unwrap();
}

async fn get(pool: &Pool, path: &str) -> Value {
    let router = iof_server::api::router(pool.clone(), false, Arc::new(|| 5), Vec::new());
    let request = Request::get(path)
        .header("authorization", "Bearer token")
        .body(Body::empty())
        .unwrap();
    let response = router.oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    assert_eq!(status, StatusCode::OK, "{path}: {bytes:?}");
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn an_entry_made_under_an_old_name_reads_under_the_new_one() {
    let dir = tempfile::tempdir().unwrap();
    let location = location(dir.path());
    earlier(&location).await;

    database::migrate(location.clone()).await.unwrap();

    let pool = database::pool(location).await.unwrap();
    let log = get(&pool, "/v1/change-log").await;
    let entries: Vec<(&str, &Value)> = log["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| (entry["action"].as_str().unwrap(), &entry["detail"]))
        .collect();
    let expected = [
        ("delete_device", json!({"device": "d1"})),
        ("delete_group", json!({"group": "lab"})),
        ("edit_team", json!({"id": 2, "name": "radio"})),
        (
            "edit_role",
            json!({"name": "stopper", "permissions": ["flags.disable"]}),
        ),
        (
            "edit_webhook",
            json!({"events": ["flag.created"], "id": 1, "url": "https://e.example"}),
        ),
        (
            "edit_decision_hook",
            json!({"id": 1, "url": "https://d.example"}),
        ),
        ("edit_flag_template", json!({"name": "radio"})),
        (
            "import",
            // A name a person gave is left.
            json!({"changes": [
                {"action": "edit_flag_template", "name": "radio"},
                {"action": "create_flag", "name": "set_role"},
            ], "flags": []}),
        ),
        (
            "plugin_action",
            json!({"action": "schedule-template-delete", "plugin": "rollout-schedules"}),
        ),
        (
            "deny_change",
            json!({"change": {"action": "edit_group_devices"}, "hooks": []}),
        ),
        ("create_flag", json!({"name": "remove_device"})),
    ];
    let expected: Vec<(&str, &Value)> = expected.iter().map(|(a, d)| (*a, d)).collect();
    assert_eq!(entries, expected);
    let deleted = get(&pool, "/v1/change-log?action=delete_device").await;
    assert_eq!(deleted["entries"].as_array().unwrap().len(), 1);

    let install = get(&pool, "/v1/install/change-log").await;
    let actions: Vec<&str> = install["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["action"].as_str().unwrap())
        .collect();
    assert_eq!(actions, ["upgrade_plugin", "delete_plugin"]);
}
