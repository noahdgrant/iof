//! A database made when disabling a flag was called killing it keeps its disabled flags
//! disabled, and everything stored under an old name is found under the new one. It runs on
//! SQLite, and on PostgreSQL when `IOF_TEST_POSTGRES` is set.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::AnyPool;
use tower::ServiceExt;

use iof_server::database::{self, Location};
use iof_server_test_support::database::database as location;

/// The last migration of each directory before this release. One after it changes how the
/// change log is read, so the upgrade here goes through that one too.
const SQLITE_BEFORE: i64 = 20;
const POSTGRES_BEFORE: i64 = 6;

/// What an install held, in the words it was stored with. `new_ui` is killed, and its
/// settings say on.
const HELD: &str = r#"
INSERT INTO flags (name, description, created_at) VALUES ('new_ui', '', 1), ('other', '', 1);
INSERT INTO settings (flag, scope, scope_id, value) VALUES ('new_ui', 'all', '', 'on'), ('other', 'all', '', 'on');
INSERT INTO kills (flag, killed_by, killed_at) VALUES ('new_ui', 'boss', 2);
INSERT INTO devices (id, first_check_in, last_check_in, declared_flags) VALUES ('d1', 1, 2, '[["new_ui",false],["other",false]]');
INSERT INTO roles (project, name, permissions, created_at)
    VALUES ('default', 'stopper', '["devices.read","flags.kill"]', 1), ('default', 'flags.kill', '["flags.set"]', 1);
INSERT INTO webhooks (id, project, url, events, secret, created_at)
    VALUES (1, 'default', 'https://e.example/a', '["flag.killed","flag.kill_lifted","flag.created"]', SECRET, 1);
INSERT INTO webhook_deliveries (id, webhook, event_id, type, body, created_at, next_attempt_at)
    VALUES (1, 1, 'evt_1', 'flag.killed',
            '{"id":"evt_1","type":"flag.killed","created_at":1,"project":"default","data":{"by":"boss","by_kind":"key","flag":"flag.killed"}}', 1, 1),
           (2, 1, 'evt_2', 'flag.kill_lifted',
            '{"id":"evt_2","type":"flag.kill_lifted","created_at":1,"project":"default","data":{"flag":"new_ui"}}', 1, 1);
INSERT INTO plugins (id, name, component, sha256, description, memory_bytes, call_timeout_ms, installed_at, enabled, settings, grants)
    VALUES (1, 'watch', SECRET, 'a', '{"summary":"","settings":[],"actions":[]}', 1, 1, 1, 1, '{"word":"flag.killed"}',
            '{"projects":["default"],"role":"operator","groups":["flag.killed"],"own_flags":false,"events":["flag.killed","flag.kill_lifted"],"storage_bytes":9,"clock":true,"hosts":[],"decision_hook":null}'),
           (2, 'off', SECRET, 'b', '{"summary":"","settings":[],"actions":[]}', 1, 1, 1, 0, '{}',
            '{"projects":[],"role":null,"groups":null,"own_flags":false,"events":["flag.killed"],"storage_bytes":null,"clock":false,"hosts":[],"decision_hook":null}');
INSERT INTO plugin_storage (plugin, key, value) VALUES (1, 'kept', SECRET);
INSERT INTO plugin_events (plugin, body) VALUES (1, '{"type":"flag.killed"}');
INSERT INTO change_log (id, at, key_name, action, detail) VALUES
    (1, 1, 'boss', 'create_role', '{"name":"flags.kill","permissions":["flags.kill","flags.set"]}'),
    (2, 1, 'boss', 'create_webhook', '{"events":["flag.killed","flag.kill_lifted"],"id":1,"url":"https://e.example"}'),
    (3, 1, 'boss', 'kill', '{"flag":"kill"}'),
    (4, 1, 'boss', 'lift_kill', '{"flag":"kill","settings_cleared":2,"settings_kept":false}'),
    (5, 1, 'boss', 'deny_change', '{"change":{"settings_kept":false,"type":"flag.kill_lifted"},"flag":"new_ui","hooks":[]}'),
    (6, 1, 'boss', 'import', '{"changes":[{"action":"kill","flag":"new_ui"}],"flags":["new_ui"]}'),
    (7, 1, 'boss', 'create_flag', '{"name":"flags.kill"}');
INSERT INTO install_log (at, by_name, by_kind, by_id, action, detail) VALUES
    (1, 'boss', 'key', 1, 'set_plugin_grant', '{"grant":{"events":["flag.killed"],"groups":["flag.killed"]},"name":"watch"}');
INSERT INTO api_keys (id, name, kind, fingerprint, created_by, created_at, role, install_admin)
    VALUES (1, 'boss', 'operator', FINGERPRINT, 'test', 1, 'admin', 1);
"#;

/// An install in `HELD`'s state, as the schema before the change holds it.
async fn earlier(location: &Location) {
    let mut connection = database::open(location.clone()).await.unwrap();
    let (mut before, last, bytes): (_, _, fn(&str) -> String) = match location {
        Location::Sqlite(_) => (sqlx::migrate!(), SQLITE_BEFORE, |hex| format!("x'{hex}'")),
        Location::Postgres(_) => (
            sqlx::migrate!("./migrations-postgres"),
            POSTGRES_BEFORE,
            |hex| format!("'\\x{hex}'::bytea"),
        ),
    };
    before.migrations = before
        .iter()
        .filter(|migration| migration.version <= last)
        .cloned()
        .collect();
    before.run(&mut connection).await.unwrap();
    let held = HELD.replace("SECRET", &bytes(&"00".repeat(32))).replace(
        "FINGERPRINT",
        &bytes(&hex::encode(Sha256::digest(b"token"))),
    );
    sqlx::raw_sql(sqlx::AssertSqlSafe(held))
        .execute(&mut connection)
        .await
        .unwrap();
}

async fn get(pool: &AnyPool, path: &str) -> Value {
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
async fn a_flag_killed_before_the_names_changed_stays_disabled() {
    let dir = tempfile::tempdir().unwrap();
    let location = location(dir.path());
    earlier(&location).await;

    database::migrate(location.clone()).await.unwrap();

    let pool = database::pool(location).await.unwrap();
    let flags = get(&pool, "/v1/flags").await;
    assert_eq!(flags["flags"][0]["name"], "new_ui");
    assert_eq!(
        flags["flags"][0]["disabled"],
        json!({"by": "boss", "at": 2})
    );
    assert_eq!(flags["flags"][0]["settings"]["all_devices"], "on");
    assert_eq!(flags["flags"][1]["disabled"], Value::Null);
    let listed = get(&pool, "/v1/flags?disabled=true").await;
    assert_eq!(listed["flags"].as_array().unwrap().len(), 1);
    // What the device is to run, not only what is listed.
    let device = get(&pool, "/v1/devices/d1").await;
    assert_eq!(device["flags"][0]["resolution"], "disabled");
    assert_eq!(device["flags"][1]["resolution"], "on");
}

#[tokio::test]
async fn roles_endpoints_and_plugins_keep_what_they_were_given_under_the_new_names() {
    let dir = tempfile::tempdir().unwrap();
    let location = location(dir.path());
    earlier(&location).await;

    database::migrate(location.clone()).await.unwrap();

    let pool = database::pool(location).await.unwrap();
    let roles = get(&pool, "/v1/roles").await;
    let permissions = |name: &str| {
        let roles = roles["roles"].as_array().unwrap();
        roles.iter().find(|role| role["name"] == name).unwrap()["permissions"].clone()
    };
    assert_eq!(
        permissions("stopper"),
        json!(["devices.read", "flags.disable"])
    );
    // A name a person gave is left.
    assert_eq!(permissions("flags.kill"), json!(["flags.set"]));

    let events: String = sqlx::query_scalar("SELECT events FROM webhooks")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&events).unwrap(),
        json!(["flag.disabled", "flag.enabled", "flag.created"])
    );
    let deliveries: Vec<(String, String)> =
        sqlx::query_as("SELECT type, body FROM webhook_deliveries ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
    let body = |at: usize| serde_json::from_str::<Value>(&deliveries[at].1).unwrap();
    assert_eq!(deliveries[0].0, "flag.disabled");
    assert_eq!(body(0)["type"], "flag.disabled");
    assert_eq!(body(0)["data"]["flag"], "flag.killed");
    assert_eq!(deliveries[1].0, "flag.enabled");
    assert_eq!(body(1)["type"], "flag.enabled");

    let plugins: Vec<(String, String, Option<String>, Option<i64>)> =
        sqlx::query_as("SELECT settings, grants, failure, failed_at FROM plugins ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
    let grant = |at: usize| serde_json::from_str::<Value>(&plugins[at].1).unwrap();
    assert_eq!(plugins[0].0, r#"{"word":"flag.killed"}"#);
    assert_eq!(
        grant(0),
        json!({
            "projects": ["default"], "role": "operator", "groups": ["flag.killed"],
            "own_flags": false, "events": ["flag.disabled", "flag.enabled"], "storage_bytes": 9,
            "clock": true, "hosts": [], "decision_hook": null,
        })
    );
    assert_eq!(grant(1)["events"], json!(["flag.disabled"]));
    // The one that was on is stopped, since it was built for the old names. It keeps what it
    // stored.
    let why = plugins[0].2.as_deref().unwrap();
    assert!(why.contains("plugin interface"), "{why}");
    assert!(plugins[0].3.unwrap() > 1_700_000_000_000);
    assert_eq!((&plugins[1].2, plugins[1].3), (&None, None));
    let left: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM plugin_storage), (SELECT count(*) FROM plugin_events)",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(left, (1, 0));
}

#[tokio::test]
async fn the_change_logs_are_read_and_filtered_by_the_new_names() {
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
        (
            "create_role",
            json!({"name": "flags.kill", "permissions": ["flags.disable", "flags.set"]}),
        ),
        (
            "create_webhook",
            json!({"events": ["flag.disabled", "flag.enabled"], "id": 1, "url": "https://e.example"}),
        ),
        ("disable_flag", json!({"flag": "kill"})),
        (
            "enable_flag",
            json!({"flag": "kill", "settings_cleared": 2, "settings_kept": false}),
        ),
        (
            "deny_change",
            json!({"change": {"settings_kept": false, "type": "flag.enabled"}, "flag": "new_ui", "hooks": []}),
        ),
        (
            "import",
            json!({"changes": [{"action": "disable_flag", "flag": "new_ui"}], "flags": ["new_ui"]}),
        ),
        ("create_flag", json!({"name": "flags.kill"})),
    ];
    let expected: Vec<(&str, &Value)> = expected.iter().map(|(a, d)| (*a, d)).collect();
    assert_eq!(entries, expected);
    let disabled = get(&pool, "/v1/change-log?action=disable_flag").await;
    assert_eq!(disabled["entries"].as_array().unwrap().len(), 1);
    let of_flag = get(&pool, "/v1/change-log?flag=new_ui&action=import").await;
    assert_eq!(of_flag["entries"].as_array().unwrap().len(), 1);
    let install = get(&pool, "/v1/install/change-log").await;
    assert_eq!(
        install["entries"][0]["detail"],
        json!({"grant": {"events": ["flag.disabled"], "groups": ["flag.killed"]}, "name": "watch"})
    );
}
