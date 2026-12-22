//! The schema the first migration creates: its columns, its seed row, the states it
//! refuses and the rows it deletes with a flag or a device. A later migration extends
//! these tests.

use sqlx::AnyConnection;

use iof_server::database::{self, Location};

use iof_server_test_support::database as test_database;

/// A migrated database, opened the way the server opens it.
async fn migrated() -> (tempfile::TempDir, AnyConnection) {
    let dir = tempfile::tempdir().unwrap();
    migrated_to(&test_database::database(dir.path()), dir).await
}

/// As `migrated`, on SQLite whatever the tests run on, for what only SQLite has.
async fn migrated_sqlite() -> (tempfile::TempDir, AnyConnection) {
    let dir = tempfile::tempdir().unwrap();
    migrated_to(&Location::Sqlite(dir.path().join("iof.db")), dir).await
}

async fn migrated_to(
    location: &Location,
    dir: tempfile::TempDir,
) -> (tempfile::TempDir, AnyConnection) {
    database::migrate(location).await.unwrap();
    let connection = database::open(location).await.unwrap();
    (dir, connection)
}

async fn columns(connection: &mut AnyConnection, table: &str) -> Vec<String> {
    sqlx::query_scalar("SELECT name FROM pragma_table_info($1) ORDER BY cid")
        .bind(table)
        .fetch_all(connection)
        .await
        .unwrap()
}

async fn run(connection: &mut AnyConnection, sql: &'static str) -> Result<(), String> {
    // The two ways SQLite writes bytes, as PostgreSQL does.
    let sql = match connection.backend_name() {
        "SQLite" => sql.to_owned(),
        _ => sql
            .replace("zeroblob(32)", "decode(repeat('00', 32), 'hex')")
            .replace("zeroblob(31)", "decode(repeat('00', 31), 'hex')")
            .replace("x'00'", "'\\x00'::bytea"),
    };
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
        .execute(connection)
        .await
        .map(|_| ())
        .map_err(|error| error.to_string())
}

async fn count(connection: &mut AnyConnection, table: &str) -> i64 {
    // The table names are the literals these tests pass.
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
        .fetch_one(connection)
        .await
        .unwrap()
}

/// Whether `error` is the refusal SQLite words as `refusal`.
fn refused_for(connection: &AnyConnection, error: &str, refusal: &str) -> bool {
    if connection.backend_name() == "SQLite" {
        return error.contains(refusal);
    }
    // PostgreSQL names the constraint, not its condition.
    error.contains(match refusal {
        "FOREIGN KEY constraint failed" => "violates foreign key constraint",
        _ if refusal.starts_with("UNIQUE") => "duplicate key value",
        _ if refusal.starts_with("cannot store") => "invalid input syntax for type bigint",
        _ => "violates check constraint",
    })
}

/// Rows the refusal tests build on: one flag, one device and one group.
const BASE: &str = "
    INSERT INTO flags (name, created_at) VALUES ('f', 1);
    INSERT INTO devices (id, first_check_in, last_check_in) VALUES ('d', 1, 1);
    INSERT INTO groups (name, created_at) VALUES ('g', 1);
";

#[tokio::test]
async fn every_table_has_the_columns_in_the_design() {
    let (_dir, mut connection) = migrated_sqlite().await;

    let expected: [(&str, &[&str]); 21] = [
        (
            "flags",
            &[
                "name",
                "description",
                "created_at",
                "project",
                "state_since",
                "state",
                "declared",
                "template",
            ],
        ),
        ("flag_templates", &["project", "name", "body", "created_at"]),
        (
            "flag_limits",
            &[
                "id",
                "flag",
                "kind",
                "value",
                "range_min",
                "range_max",
                "project",
            ],
        ),
        (
            "settings",
            &["flag", "scope", "scope_id", "value", "project"],
        ),
        (
            "disabled_flags",
            &["flag", "disabled_by", "disabled_at", "project"],
        ),
        (
            "frozen_flags",
            &["project", "flag", "number", "frozen_by", "frozen_at"],
        ),
        (
            "frozen_devices",
            &["project", "flag", "number", "device_id"],
        ),
        ("loose_freezes", &["number", "project", "flag", "ended"]),
        ("loose_devices", &["number", "project", "device_id"]),
        (
            "groups",
            &["name", "created_at", "project", "match_any", "made_by"],
        ),
        ("group_devices", &["group_name", "device_id", "project"]),
        (
            "devices",
            &[
                "id",
                "first_check_in",
                "last_check_in",
                "firmware_version",
                "hardware_revision",
                "protocol_major",
                "protocol_minor",
                "key_ids",
                "report_sequence",
                "held_set",
                "declared_flags",
                "full_report_requested",
                "project",
                "report_take",
                "report_digest",
                "supplied_at",
                "supply_started_at",
            ],
        ),
        (
            "device_flags",
            &[
                "device_id",
                "flag",
                "state",
                "waiting_for_restart",
                "revert_reason",
                "revert_number",
                "project",
                "confirmed_by_condition",
            ],
        ),
        (
            "retries",
            &[
                "device_id",
                "flag",
                "revert_number",
                "requested_by",
                "requested_at",
                "project",
            ],
        ),
        (
            "device_sets",
            &[
                "device_id",
                "number",
                "content_hash",
                "bytes",
                "key_id",
                "refusal_reason",
                "project",
            ],
        ),
        (
            "api_keys",
            &[
                "id",
                "name",
                "kind",
                "fingerprint",
                "created_by",
                "created_at",
                "revoked_at",
                "project",
                "system_admin",
                "role",
                "last_used_at",
            ],
        ),
        (
            "change_log",
            &[
                "id", "at", "key_name", "action", "detail", "by_kind", "by_id", "project",
            ],
        ),
        ("meta", &["id", "last_set_number", "outdated_through"]),
        (
            "decision_hooks",
            &[
                "id",
                "project",
                "url",
                "secret",
                "timeout_ms",
                "on_no_answer",
                "created_at",
            ],
        ),
        (
            "webhooks",
            &[
                "id",
                "project",
                "url",
                "events",
                "secret",
                "created_at",
                "held_until",
            ],
        ),
        (
            "webhook_deliveries",
            &[
                "id",
                "webhook",
                "event_id",
                "type",
                "body",
                "created_at",
                "state",
                "attempts",
                "next_attempt_at",
                "last_attempt_at",
                "response_status",
                "error",
            ],
        ),
    ];
    for (table, names) in expected {
        assert_eq!(
            columns(&mut connection, table).await,
            names,
            "table {table}"
        );
    }
}

/// SQLite's: PostgreSQL numbers sets from a sequence (IOF-408).
#[tokio::test]
async fn set_numbering_starts_at_zero_in_one_meta_row() {
    let (_dir, mut connection) = migrated_sqlite().await;

    let rows: Vec<(i64, i64)> = sqlx::query_as("SELECT id, last_set_number FROM meta")
        .fetch_all(&mut connection)
        .await
        .unwrap();

    assert_eq!(rows, [(1, 0)]);
}

#[tokio::test]
async fn the_rows_each_check_allows_are_accepted() {
    let (_dir, mut connection) = migrated().await;
    run(&mut connection, BASE).await.unwrap();

    for sql in [
        "INSERT INTO settings (flag, scope, scope_id, value) VALUES ('f', 'all', '', 'on')",
        "INSERT INTO settings (flag, scope, scope_id, value) VALUES ('f', 'group', 'g', 'off')",
        "INSERT INTO settings (flag, scope, scope_id, value) VALUES ('f', 'device', 'd', 'on')",
        "INSERT INTO flag_limits (flag, kind, value) VALUES ('f', 'firmware_exact', '1.2.3')",
        "INSERT INTO flag_limits (flag, kind, value) VALUES ('f', 'hardware', 'B')",
        "INSERT INTO flag_limits (flag, kind, range_min) VALUES ('f', 'firmware_range', '1.0.0')",
        "INSERT INTO device_flags (device_id, flag, state, revert_reason, revert_number) \
         VALUES ('d', 'f', 'reverted', 'failure', 1)",
        "INSERT INTO device_flags (device_id, flag, state) VALUES ('d', 'g', 'on_trial')",
        "INSERT INTO device_sets (device_id, number, content_hash, bytes, key_id, refusal_reason) VALUES ('d', 1, x'00', x'00', 1, 'older')",
        "INSERT INTO api_keys (name, kind, fingerprint, created_by, created_at) \
         VALUES ('k', 'operator', zeroblob(32), 'admin', 1)",
        "UPDATE devices SET key_ids = '[1]', declared_flags = '[[\"f\", true]]', \
         protocol_major = 1, protocol_minor = 0",
    ] {
        assert_eq!(run(&mut connection, sql).await, Ok(()), "{sql}");
    }
}

#[tokio::test]
async fn states_the_design_does_not_allow_are_refused() {
    let (_dir, mut connection) = migrated().await;
    run(&mut connection, BASE).await.unwrap();

    for (sql, refusal) in [
        // A setting is on or off.
        (
            "INSERT INTO settings (flag, scope, scope_id, value) VALUES ('f', 'all', '', 'maybe')",
            "value IN ('on', 'off')",
        ),
        (
            "INSERT INTO settings (flag, scope, scope_id, value) VALUES ('f', 'region', 'x', 'on')",
            "scope IN ('all', 'group', 'device')",
        ),
        // All devices has no scope ID, and a group or a device has one.
        (
            "INSERT INTO settings (flag, scope, scope_id, value) VALUES ('f', 'all', 'g', 'on')",
            "(scope = 'all') = (scope_id = '')",
        ),
        (
            "INSERT INTO settings (flag, scope, scope_id, value) VALUES ('f', 'group', '', 'on')",
            "(scope = 'all') = (scope_id = '')",
        ),
        // An exact version or a hardware revision has a value and no range; a range has
        // no value.
        (
            "INSERT INTO flag_limits (flag, kind) VALUES ('f', 'firmware_exact')",
            "(kind = 'firmware_range') = (value IS NULL)",
        ),
        (
            "INSERT INTO flag_limits (flag, kind, value) VALUES ('f', 'firmware_range', '1.2.3')",
            "(kind = 'firmware_range') = (value IS NULL)",
        ),
        (
            "INSERT INTO flag_limits (flag, kind, value, range_min) \
             VALUES ('f', 'hardware', 'B', '1.0.0')",
            "kind = 'firmware_range' OR (range_min IS NULL AND range_max IS NULL)",
        ),
        (
            "INSERT INTO flag_limits (flag, kind, value) VALUES ('f', 'software', '1')",
            "kind IN ('firmware_exact', 'firmware_range', 'hardware')",
        ),
        // A limit, a setting, a disable and a retry belong to a flag IoF has.
        (
            "INSERT INTO flag_limits (flag, kind, value) VALUES ('nope', 'hardware', 'B')",
            "FOREIGN KEY constraint failed",
        ),
        (
            "INSERT INTO settings (flag, scope, scope_id, value) VALUES ('nope', 'all', '', 'on')",
            "FOREIGN KEY constraint failed",
        ),
        (
            "INSERT INTO disabled_flags (flag, disabled_by, disabled_at) VALUES ('nope', 'admin', 1)",
            "FOREIGN KEY constraint failed",
        ),
        (
            "INSERT INTO frozen_flags VALUES ('default', 'nope', 1, 'admin', 1)",
            "FOREIGN KEY constraint failed",
        ),
        (
            "INSERT INTO frozen_devices VALUES ('default', 'f', 1, 'nope')",
            "FOREIGN KEY constraint failed",
        ),
        (
            "INSERT INTO retries (device_id, flag, revert_number, requested_by, requested_at) VALUES ('d', 'nope', 1, 'admin', 1)",
            "FOREIGN KEY constraint failed",
        ),
        (
            "INSERT INTO device_flags (device_id, flag, state) VALUES ('nope', 'f', 'off')",
            "FOREIGN KEY constraint failed",
        ),
        (
            "INSERT INTO device_flags (device_id, flag, state) VALUES ('d', 'f', 'enabled')",
            "state IN ('off', 'on_trial', 'confirmed', 'reverted')",
        ),
        (
            "INSERT INTO device_flags (device_id, flag, state, revert_reason) \
             VALUES ('d', 'f', 'reverted', 'bored')",
            "revert_reason IN ('reset', 'failure', 'lost_contact')",
        ),
        (
            "INSERT INTO device_flags (device_id, flag, state, waiting_for_restart) \
             VALUES ('d', 'f', 'off', 2)",
            "waiting_for_restart IN (0, 1)",
        ),
        (
            "INSERT INTO device_sets (device_id, number, content_hash, bytes, key_id, refusal_reason) VALUES ('d', 1, x'00', x'00', 1, 'bored')",
            "refusal_reason IN ('signature', 'device', 'older', 'too_large', 'version', 'malformed')",
        ),
        (
            "INSERT INTO api_keys (name, kind, fingerprint, created_by, created_at) \
             VALUES ('k', 'operator', zeroblob(31), 'admin', 1)",
            "length(fingerprint) = 32",
        ),
        (
            "INSERT INTO api_keys (name, kind, fingerprint, created_by, created_at) \
             VALUES ('k', 'device', zeroblob(32), 'admin', 1)",
            "kind IN ('operator', 'connector')",
        ),
        (
            "INSERT INTO api_keys (name, kind, fingerprint, created_by, created_at, role) \
             VALUES ('k', 'operator', zeroblob(32), 'admin', 1, 'operator')",
            "role IN ('viewer', 'editor', 'project_admin')",
        ),
        (
            "INSERT INTO change_log (at, key_name, action, detail, by_kind) \
             VALUES (1, 'k', 'a', '{}', 'robot')",
            "by_kind IN ('key', 'person', 'plugin', 'configuration')",
        ),
        (
            "INSERT INTO plugins (name, component, sha256, description, memory_bytes, call_timeout_ms, installed_at) \
             VALUES ('p', x'00', 'a', '{}', 0, 1, 1)",
            "memory_bytes > 0",
        ),
        (
            "INSERT INTO plugins (name, component, sha256, description, memory_bytes, call_timeout_ms, installed_at) \
             VALUES ('p', x'00', 'a', '{}', 1, 0, 1)",
            "call_timeout_ms > 0",
        ),
        (
            "INSERT INTO plugin_timers (plugin, name, due_at) VALUES (9, 't', 1)",
            "FOREIGN KEY constraint failed",
        ),
        ("UPDATE meta SET id = 2", "id = 1"),
        (
            "UPDATE devices SET key_ids = 'not json'",
            "key_ids IS NULL OR json_valid(key_ids)",
        ),
        (
            "UPDATE devices SET declared_flags = '['",
            "declared_flags IS NULL OR json_valid(declared_flags)",
        ),
        (
            "UPDATE devices SET protocol_major = 1",
            "(protocol_major IS NULL) = (protocol_minor IS NULL)",
        ),
        (
            "UPDATE devices SET full_report_requested = 2",
            "full_report_requested IN (0, 1)",
        ),
        // STRICT tables refuse a value of the wrong type.
        (
            "INSERT INTO flags (name, created_at) VALUES ('h', 'yesterday')",
            "cannot store TEXT value in INTEGER column flags.created_at",
        ),
    ] {
        let error = run(&mut connection, sql).await.expect_err(sql);
        assert!(refused_for(&connection, &error, refusal), "{sql}: {error}");
    }
}

#[tokio::test]
async fn two_api_keys_cannot_share_a_fingerprint() {
    let (_dir, mut connection) = migrated().await;
    run(
        &mut connection,
        "INSERT INTO api_keys (name, kind, fingerprint, created_by, created_at) \
         VALUES ('k', 'operator', zeroblob(32), 'admin', 1)",
    )
    .await
    .unwrap();

    let error = run(
        &mut connection,
        "INSERT INTO api_keys (name, kind, fingerprint, created_by, created_at) \
         VALUES ('other', 'operator', zeroblob(32), 'admin', 1)",
    )
    .await
    .unwrap_err();
    let refusal = "UNIQUE constraint failed: api_keys.fingerprint";
    assert!(refused_for(&connection, &error, refusal), "{error}");
}

#[tokio::test]
async fn deleting_a_flag_deletes_its_limits_settings_disable_retries_and_owners() {
    let (_dir, mut connection) = migrated().await;
    run(&mut connection, BASE).await.unwrap();
    run(
        &mut connection,
        "INSERT INTO flag_limits (flag, kind, value) VALUES ('f', 'hardware', 'B');
         INSERT INTO settings (flag, scope, scope_id, value) VALUES ('f', 'all', '', 'on');
         INSERT INTO disabled_flags (flag, disabled_by, disabled_at) VALUES ('f', 'admin', 1);
         INSERT INTO frozen_flags VALUES ('default', 'f', 1, 'admin', 1);
         INSERT INTO frozen_devices VALUES ('default', 'f', 1, 'd');
         INSERT INTO retries (device_id, flag, revert_number, requested_by, requested_at) VALUES ('d', 'f', 1, 'admin', 1);
         INSERT INTO flag_owners (flag, kind, owner_id) VALUES ('f', 'key', 1);
         INSERT INTO device_flags (device_id, flag, state) VALUES ('d', 'f', 'confirmed');",
    )
    .await
    .unwrap();

    run(&mut connection, "DELETE FROM flags WHERE name = 'f'")
        .await
        .unwrap();

    for table in [
        "flag_limits",
        "settings",
        "disabled_flags",
        "frozen_flags",
        "frozen_devices",
        "retries",
        "flag_owners",
    ] {
        assert_eq!(count(&mut connection, table).await, 0, "table {table}");
    }
    // What a device reported stays: it can report a flag IoF has none for.
    assert_eq!(count(&mut connection, "device_flags").await, 1);
}

#[tokio::test]
async fn deleting_a_device_deletes_its_flags_retries_and_set() {
    let (_dir, mut connection) = migrated().await;
    run(&mut connection, BASE).await.unwrap();
    run(
        &mut connection,
        "INSERT INTO device_flags (device_id, flag, state) VALUES ('d', 'f', 'confirmed');
         INSERT INTO retries (device_id, flag, revert_number, requested_by, requested_at) VALUES ('d', 'f', 1, 'admin', 1);
         INSERT INTO device_sets (device_id, number, content_hash, bytes, key_id) \
         VALUES ('d', 1, x'00', x'00', 1);
         INSERT INTO frozen_devices VALUES ('default', 'f', 1, 'd');
         INSERT INTO group_devices (group_name, device_id) VALUES ('g', 'd');",
    )
    .await
    .unwrap();

    run(&mut connection, "DELETE FROM devices WHERE id = 'd'")
        .await
        .unwrap();

    for table in ["device_flags", "retries", "device_sets", "frozen_devices"] {
        assert_eq!(count(&mut connection, table).await, 0, "table {table}");
    }
    // A group can name a device that has not checked in, so membership stays.
    assert_eq!(count(&mut connection, "group_devices").await, 1);
}

#[tokio::test]
async fn deleting_a_group_deletes_its_members() {
    let (_dir, mut connection) = migrated().await;
    run(&mut connection, BASE).await.unwrap();
    run(
        &mut connection,
        "INSERT INTO group_devices (group_name, device_id) VALUES ('g', 'd')",
    )
    .await
    .unwrap();

    run(&mut connection, "DELETE FROM groups WHERE name = 'g'")
        .await
        .unwrap();

    assert_eq!(count(&mut connection, "group_devices").await, 0);
}

#[tokio::test]
async fn the_permissions_migration_keeps_each_role_and_session() {
    let dir = tempfile::tempdir().unwrap();
    let mut connection = database::open(&dir.path().join("iof.db")).await.unwrap();
    for migration in [
        include_str!("../migrations/0001_schema.sql"),
        include_str!("../migrations/0002_api_key_names.sql"),
        include_str!("../migrations/0003_roles.sql"),
        include_str!("../migrations/0004_people.sql"),
    ] {
        run(&mut connection, migration).await.unwrap();
    }
    run(
        &mut connection,
        "INSERT INTO api_keys (name, kind, fingerprint, created_by, created_at, role)
             VALUES ('bob', 'operator', zeroblob(32), 'test', 1, 'operator');
         INSERT INTO people (issuer, subject, name, role, access_from, first_sign_in,
                             last_sign_in)
             VALUES ('i', 's', 'Ann', 'admin', 'iof', 1, 1);
         INSERT INTO sessions VALUES (zeroblob(32), 1, 9);",
    )
    .await
    .unwrap();

    run(
        &mut connection,
        include_str!("../migrations/0005_permissions.sql"),
    )
    .await
    .unwrap();

    let key: (String, i64) = sqlx::query_as("SELECT role, own_flags FROM api_keys")
        .fetch_one(&mut connection)
        .await
        .unwrap();
    let person: (String, i64) = sqlx::query_as("SELECT role, own_flags FROM people")
        .fetch_one(&mut connection)
        .await
        .unwrap();
    assert_eq!(key, ("operator".to_owned(), 0));
    assert_eq!(person, ("admin".to_owned(), 0));
    assert_eq!(count(&mut connection, "sessions").await, 1);
}

/// The access migrations give each key, person's access and plugin grant the role
/// nearest its old role and limits that grants no more than it had (IOF-233). The
/// PostgreSQL migration makes the same choices.
#[tokio::test]
async fn the_access_migrations_give_each_old_role_and_limit_a_role() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("iof.db");
    let earlier = dir.path().join("earlier");
    std::fs::create_dir(&earlier).unwrap();
    let migrations = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    for file in std::fs::read_dir(&migrations).unwrap() {
        let file = file.unwrap();
        if file.file_name().to_str().unwrap() < "0043" {
            std::fs::copy(file.path(), earlier.join(file.file_name())).unwrap();
        }
    }
    let mut connection = database::open(&path).await.unwrap();
    sqlx::migrate::Migrator::new(earlier.as_path())
        .await
        .unwrap()
        .run(&mut connection)
        .await
        .unwrap();
    // Name, role, groups and own flags, as each of the three held them.
    let shapes = [
        ("viewer", "'viewer'", "NULL", 0),
        ("operator", "'operator'", "NULL", 0),
        ("admin", "'admin'", "NULL", 0),
        ("own", "'admin'", "NULL", 1),
        ("lab", "'admin'", "'[\"lab\"]'", 0),
        ("custom", "'rollout'", "NULL", 0),
        ("none", "NULL", "NULL", 0),
    ];
    let mut rows = String::from(
        "INSERT INTO groups (name, created_at) VALUES ('lab', 1);
         INSERT INTO roles (name, permissions, created_at) VALUES ('rollout', '[]', 1);",
    );
    for (number, (name, role, groups, own_flags)) in shapes.iter().enumerate() {
        let id = number + 1;
        let kind = if *role == "NULL" {
            "connector"
        } else {
            "operator"
        };
        let grant_role = role.replace('\'', "\"");
        let grant_role = if grant_role == "NULL" {
            "null".to_owned()
        } else {
            grant_role
        };
        let grant_groups = if *groups == "NULL" {
            "null"
        } else {
            "[\"lab\"]"
        };
        let grant_own = if *own_flags == 1 { "true" } else { "false" };
        rows.push_str(&format!(
            "INSERT INTO api_keys (id, name, kind, fingerprint, created_by, created_at, role,
                 groups, own_flags, install_admin)
                 VALUES ({id}, '{name}', '{kind}', randomblob(32), 't', 1, {role}, {groups},
                 {own_flags}, {admin});
             INSERT INTO people (id, issuer, subject, name, access_from, first_sign_in,
                 last_sign_in, install_admin) VALUES ({id}, 'i', '{name}', '{name}', 'iof', 1, 1,
                 {admin});
             INSERT INTO person_access (person, project, role, groups, own_flags, access_from)
                 VALUES ({id}, 'default', {role}, {groups}, {own_flags}, 'iof');
             INSERT INTO plugins (id, name, component, sha256, description, memory_bytes,
                 call_timeout_ms, installed_at, grants)
                 VALUES ({id}, '{name}', x'00', 'h', '{{}}', 1, 1, 1,
                 '{{\"projects\":[\"default\"],\"role\":{grant_role},\"groups\":{grant_groups},\"own_flags\":{grant_own},\"clock\":true}}');",
            admin = i64::from(*name == "admin"),
        ));
    }
    sqlx::raw_sql(sqlx::AssertSqlSafe(rows))
        .execute(&mut connection)
        .await
        .unwrap();
    drop(connection);

    database::migrate(&Location::Sqlite(path.clone()))
        .await
        .unwrap();

    let mut connection = database::open(&path).await.unwrap();
    let expected: Vec<(String, Option<String>)> = [
        ("viewer", Some("viewer")),
        ("operator", Some("editor")),
        ("admin", Some("project_admin")),
        ("own", Some("editor")),
        ("lab", Some("viewer")),
        ("custom", Some("viewer")),
        ("none", None),
    ]
    .into_iter()
    .map(|(name, role)| (name.to_owned(), role.map(str::to_owned)))
    .collect();
    let keys: Vec<(String, Option<String>)> =
        sqlx::query_as("SELECT name, role FROM api_keys ORDER BY id")
            .fetch_all(&mut connection)
            .await
            .unwrap();
    let people: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT p.name, a.role FROM people p JOIN person_access a ON a.person = p.id
         ORDER BY p.id",
    )
    .fetch_all(&mut connection)
    .await
    .unwrap();
    let grants: Vec<(String, String)> =
        sqlx::query_as("SELECT name, grants FROM plugins ORDER BY id")
            .fetch_all(&mut connection)
            .await
            .unwrap();
    let grants: Vec<(String, Option<String>)> = grants
        .into_iter()
        .map(|(name, grants)| {
            let grants: serde_json::Value = serde_json::from_str(&grants).unwrap();
            for gone in ["level", "groups", "own_flags"] {
                assert!(grants.get(gone).is_none(), "{name}: {grants}");
            }
            assert_eq!(grants["clock"], true, "{name}: {grants}");
            (name, grants["role"].as_str().map(str::to_owned))
        })
        .collect();
    assert_eq!(keys, expected);
    assert_eq!(people, expected);
    assert_eq!(grants, expected);
    let admins: Vec<String> =
        sqlx::query_scalar("SELECT name FROM api_keys WHERE system_admin = 1")
            .fetch_all(&mut connection)
            .await
            .unwrap();
    assert_eq!(admins, ["admin"]);
    let people_admins: Vec<String> =
        sqlx::query_scalar("SELECT name FROM people WHERE system_admin = 1")
            .fetch_all(&mut connection)
            .await
            .unwrap();
    assert_eq!(people_admins, ["admin"]);
    let roles: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM sqlite_schema WHERE type = 'table' AND name = 'roles'",
    )
    .fetch_one(&mut connection)
    .await
    .unwrap();
    assert_eq!(roles, 0);
}

/// The roles migration rewrites what the change logs say a key, a person or a plugin was
/// given: a `level` becomes a `role`, `member` becomes `editor`, and no level stays no role
/// (requirements/iof/decisions/2026-12-22-roles-and-editors.md). Other entries are left.
#[tokio::test]
async fn the_roles_migration_names_the_role_in_each_old_change_log_entry() {
    use serde_json::json;

    let dir = tempfile::tempdir().unwrap();
    let location = test_database::database(dir.path());
    let mut connection = database::open(&location).await.unwrap();
    let (mut before, roles) = match &location {
        Location::Sqlite(_) => (sqlx::migrate!(), 45),
        Location::Postgres(_) => (sqlx::migrate!("./migrations-postgres"), 32),
    };
    before.migrations = before
        .iter()
        .filter(|migration| migration.version < roles)
        .cloned()
        .collect();
    before.run(&mut connection).await.unwrap();
    run(
        &mut connection,
        r#"INSERT INTO change_log (id, at, key_name, action, detail) VALUES
            (1, 1, 'boss', 'create_key', '{"id":2,"kind":"operator","level":"member","name":"ci"}'),
            (2, 1, 'boss', 'create_key', '{"id":3,"kind":"connector","level":null,"name":"fleet"}'),
            (3, 1, 'boss', 'set_key_access', '{"id":2,"level":"project_admin","name":"ci"}'),
            (4, 1, 'boss', 'set_person_access', '{"id":1,"level":"member","name":"ada"}'),
            (5, 1, 'boss', 'set_person_access', '{"id":1,"level":null,"name":"ada"}'),
            (6, 1, 'boss', 'set_state', '{"flag":"radio","level":"member"}');
        INSERT INTO install_log (id, at, by_name, by_kind, by_id, action, detail) VALUES
            (1, 1, 'boss', 'key', 1, 'set_plugin_grant',
                '{"grant":{"clock":true,"level":"member","projects":["default"]},"name":"watch"}'),
            (2, 1, 'boss', 'key', 1, 'set_plugin_grant',
                '{"grant":{"clock":false,"level":null,"projects":[]},"name":"watch"}'),
            (3, 1, 'boss', 'key', 1, 'set_plugin_grant',
                '{"grant":{"clock":false,"level":"viewer","projects":[]},"name":"watch"}');"#,
    )
    .await
    .unwrap();
    drop(connection);

    database::migrate(&location).await.unwrap();

    let mut connection = database::open(&location).await.unwrap();
    let details = |rows: Vec<String>| -> Vec<serde_json::Value> {
        rows.iter()
            .map(|detail| serde_json::from_str(detail).unwrap())
            .collect()
    };
    let changes: Vec<String> = sqlx::query_scalar("SELECT detail FROM change_log ORDER BY id")
        .fetch_all(&mut connection)
        .await
        .unwrap();
    assert_eq!(
        details(changes),
        [
            json!({"id": 2, "kind": "operator", "role": "editor", "name": "ci"}),
            json!({"id": 3, "kind": "connector", "role": null, "name": "fleet"}),
            json!({"id": 2, "role": "project_admin", "name": "ci"}),
            json!({"id": 1, "role": "editor", "name": "ada"}),
            json!({"id": 1, "role": null, "name": "ada"}),
            json!({"flag": "radio", "level": "member"}),
        ]
    );
    let installs: Vec<String> = sqlx::query_scalar("SELECT detail FROM install_log ORDER BY id")
        .fetch_all(&mut connection)
        .await
        .unwrap();
    assert_eq!(
        details(installs),
        [
            json!({"grant": {"clock": true, "role": "editor", "projects": ["default"]}, "name": "watch"}),
            json!({"grant": {"clock": false, "role": null, "projects": []}, "name": "watch"}),
            json!({"grant": {"clock": false, "role": "viewer", "projects": []}, "name": "watch"}),
        ]
    );
}

/// A percentage is stored as its text, for all devices or a group (design/percentage.md).
#[tokio::test]
async fn a_setting_holds_a_percentage_for_all_devices_or_a_group_only() {
    let (_dir, mut connection) = migrated().await;
    run(&mut connection, BASE).await.unwrap();

    run(
        &mut connection,
        "INSERT INTO settings (flag, scope, scope_id, value)
         VALUES ('f', 'all', '', '0%'), ('f', 'group', 'g', '100%')",
    )
    .await
    .unwrap();
    for statement in [
        "INSERT INTO settings (flag, scope, scope_id, value) VALUES ('f', 'device', 'd', '5%')",
        "INSERT INTO settings (flag, scope, scope_id, value) VALUES ('f', 'group', 'h', '101%')",
        "INSERT INTO settings (flag, scope, scope_id, value) VALUES ('f', 'group', 'h', '05%')",
        "INSERT INTO settings (flag, scope, scope_id, value) VALUES ('f', 'group', 'h', '-1%')",
        "INSERT INTO settings (flag, scope, scope_id, value) VALUES ('f', 'group', 'h', '5')",
        "INSERT INTO settings (flag, scope, scope_id, value) VALUES ('f', 'group', 'h', 'maybe')",
    ] {
        let refused = run(&mut connection, statement).await.unwrap_err();
        let refusal = "CHECK constraint failed";
        assert!(refused_for(&connection, &refused, refusal), "{refused}");
    }
}

/// Custom fields (design/fields/decisions/2026-12-09-richer-group-conditions.md): the
/// database refuses a value with no definition of
/// its kind, deleting a definition a group's condition uses, and takes values with their
/// flag or definition. A device's values need no device: an import may bring them before
/// its first check-in (design/import.md).
#[tokio::test]
async fn a_field_value_needs_its_definition_and_a_used_definition_stays() {
    let (_dir, mut connection) = migrated().await;
    run(&mut connection, BASE).await.unwrap();
    run(
        &mut connection,
        "INSERT INTO field_definitions (project, target, name, created_at)
             VALUES ('default', 'device', 'site', 1), ('default', 'device', 'tier', 1),
                    ('default', 'flag', 'ticket', 1);
         INSERT INTO device_fields (device_id, name, value)
             VALUES ('d', 'site', 'oslo'), ('d', 'tier', 'beta');
         INSERT INTO flag_fields (flag, name, value) VALUES ('f', 'ticket', '1');
         INSERT INTO group_conditions (group_name, position, name, op, operands)
             VALUES ('g', 1, 'site', 'equals', '[\"oslo\"]');",
    )
    .await
    .unwrap();

    for statement in [
        "INSERT INTO device_fields (device_id, name, value) VALUES ('d', 'ticket', '1')",
        "INSERT INTO flag_fields (flag, name, value) VALUES ('f', 'site', 'x')",
        "INSERT INTO group_conditions (group_name, position, name, op, operands) \
         VALUES ('g', 2, 'ticket', 'equals', '[\"1\"]')",
        "DELETE FROM field_definitions WHERE name = 'site'",
    ] {
        let refused = run(&mut connection, statement).await.unwrap_err();
        let refusal = "FOREIGN KEY constraint failed";
        assert!(refused_for(&connection, &refused, refusal), "{refused}");
    }

    run(
        &mut connection,
        "DELETE FROM field_definitions WHERE name = 'tier'",
    )
    .await
    .unwrap();
    assert_eq!(count(&mut connection, "device_fields").await, 1);
    assert_eq!(count(&mut connection, "group_members").await, 1);
    run(&mut connection, "DELETE FROM devices; DELETE FROM flags")
        .await
        .unwrap();
    assert_eq!(count(&mut connection, "device_fields").await, 1);
    assert_eq!(count(&mut connection, "flag_fields").await, 0);
    assert_eq!(count(&mut connection, "group_members").await, 0);
}

/// Only a device field is a version, and only a comparison of versions asks the firmware
/// version, which no field names.
#[tokio::test]
async fn a_version_mark_and_a_condition_with_no_field_are_held_to_what_they_fit() {
    let (_dir, mut connection) = migrated().await;
    run(&mut connection, BASE).await.unwrap();

    for statement in [
        "INSERT INTO field_definitions (project, target, name, created_at, version) \
         VALUES ('default', 'flag', 'release', 1, 1)",
        "INSERT INTO group_conditions (group_name, position, name, op, operands) \
         VALUES ('g', 1, NULL, 'equals', '[\"1.0.0\"]')",
    ] {
        let refused = run(&mut connection, statement).await.unwrap_err();
        let refusal = "CHECK constraint failed";
        assert!(refused_for(&connection, &refused, refusal), "{refused}");
    }

    run(
        &mut connection,
        "UPDATE devices SET firmware_version = '1.0.0';
         INSERT INTO group_conditions (group_name, position, name, op, operands)
             VALUES ('g', 1, NULL, 'at_least', '[\"1.0.0\"]');",
    )
    .await
    .unwrap();
    assert_eq!(count(&mut connection, "group_members").await, 1);
}

/// Only a device field must be known (design/fields.md).
#[tokio::test]
async fn only_a_device_field_is_marked_as_one_that_must_be_known() {
    let (_dir, mut connection) = migrated().await;

    let on_a_flag = "INSERT INTO field_definitions (project, target, name, created_at, must_be_known) \
                     VALUES ('default', 'flag', 'owner', 1, 1)";
    let refused = run(&mut connection, on_a_flag).await.unwrap_err();
    let refusal = "CHECK constraint failed";
    assert!(refused_for(&connection, &refused, refusal), "{refused}");

    let on_a_device = "INSERT INTO field_definitions (project, target, name, created_at, must_be_known) \
                       VALUES ('default', 'device', 'tier', 1, 1)";
    run(&mut connection, on_a_device).await.unwrap();
}

/// Only a device field is set by the connector, and never one devices report
/// (design/fields.md).
#[tokio::test]
async fn only_a_device_field_that_devices_do_not_report_is_set_by_the_connector() {
    let (_dir, mut connection) = migrated().await;
    for refused in [
        "INSERT INTO field_definitions (project, target, name, created_at, reported, connector) \
         VALUES ('default', 'flag', 'owner', 1, 0, 1)",
        "INSERT INTO field_definitions (project, target, name, created_at, reported, connector) \
         VALUES ('default', 'device', 'tier', 1, 1, 1)",
    ] {
        let failed = run(&mut connection, refused).await.unwrap_err();
        let refusal = "CHECK constraint failed";
        assert!(refused_for(&connection, &failed, refusal), "{failed}");
    }
    let taken = "INSERT INTO field_definitions (project, target, name, created_at, reported, \
                 connector) VALUES ('default', 'device', 'tier', 1, 0, 1)";
    run(&mut connection, taken).await.unwrap();
}

/// Only a field the connector sets makes groups, and only such a field has a cap, of 1 or
/// more (design/fields.md).
#[tokio::test]
async fn only_a_field_the_connector_sets_makes_groups_and_has_a_cap() {
    let (_dir, mut connection) = migrated().await;
    for refused in [
        "INSERT INTO field_definitions (project, target, name, created_at, makes_groups) \
         VALUES ('default', 'device', 'site', 1, 1)",
        "INSERT INTO field_definitions (project, target, name, created_at, connector, \
         max_groups) VALUES ('default', 'device', 'site', 1, 1, 3)",
        "INSERT INTO field_definitions (project, target, name, created_at, connector, \
         makes_groups, max_groups) VALUES ('default', 'device', 'site', 1, 1, 1, 0)",
    ] {
        let failed = run(&mut connection, refused).await.unwrap_err();
        let refusal = "CHECK constraint failed";
        assert!(refused_for(&connection, &failed, refusal), "{failed}");
    }
    let marked = "INSERT INTO field_definitions (project, target, name, created_at, connector, \
                  makes_groups, max_groups) VALUES ('default', 'device', 'site', 1, 1, 1, 3)";
    run(&mut connection, marked).await.unwrap();
}

/// Only a device field is set by a plugin, and never one devices report or the connector
/// sets; such a field makes groups too (design/lookup.md).
#[tokio::test]
async fn only_a_device_field_of_no_other_source_is_set_by_a_plugin_and_it_makes_groups() {
    let (_dir, mut connection) = migrated().await;
    for refused in [
        "INSERT INTO field_definitions (project, target, name, created_at, plugin) \
         VALUES ('default', 'flag', 'owner', 1, 1)",
        "INSERT INTO field_definitions (project, target, name, created_at, reported, plugin) \
         VALUES ('default', 'device', 'tier', 1, 1, 1)",
        "INSERT INTO field_definitions (project, target, name, created_at, connector, plugin) \
         VALUES ('default', 'device', 'tier', 1, 1, 1)",
    ] {
        let failed = run(&mut connection, refused).await.unwrap_err();
        let refusal = "CHECK constraint failed";
        assert!(refused_for(&connection, &failed, refusal), "{failed}");
    }
    let taken = "INSERT INTO field_definitions (project, target, name, created_at, plugin, \
                 makes_groups, max_groups) VALUES ('default', 'device', 'tier', 1, 1, 1, 3)";
    run(&mut connection, taken).await.unwrap();
}

/// A count of the fleet asks for the groups of a few thousand devices at a time, and a check-in
/// for one's. Only SQLite says its plan so.
#[tokio::test]
async fn who_is_in_a_group_is_read_for_the_devices_asked_about_alone() {
    let (_dir, mut connection) = migrated().await;
    if connection.backend_name() != "SQLite" {
        return;
    }
    let plan: Vec<(i64, i64, i64, String)> = sqlx::query_as(
        "EXPLAIN QUERY PLAN SELECT group_name, device_id FROM group_members
         WHERE project = 'default' AND device_id > 'a' AND device_id <= 'b'",
    )
    .fetch_all(&mut connection)
    .await
    .unwrap();
    let steps: Vec<&str> = plan.iter().map(|(.., step)| step.as_str()).collect();
    let values: Vec<&&str> = steps
        .iter()
        .filter(|step| step.contains("device_fields"))
        .collect();
    assert!(!values.is_empty(), "{steps:#?}");
    for step in values {
        assert!(step.contains("device_id=?"), "{steps:#?}");
    }
    assert!(
        steps.iter().any(|step| step.contains("id>? AND id<?")),
        "{steps:#?}"
    );
}

/// The checks of the later migrations, which both backends make.
#[tokio::test]
async fn each_later_check_refuses_what_the_design_does_not_allow() {
    let (_dir, mut connection) = migrated().await;
    run(&mut connection, BASE).await.unwrap();
    run(
        &mut connection,
        "INSERT INTO people (id, issuer, subject, name, access_from, first_sign_in,
             last_sign_in) VALUES (1, 'i', 's', 'n', 'iof', 1, 1);
         INSERT INTO teams (id, name, created_at) VALUES (1, 't', 1)",
    )
    .await
    .unwrap();

    for sql in [
        "INSERT INTO person_access (person, project, role, access_from) \
         VALUES (1, 'default', 'admin', 'iof')",
        "INSERT INTO person_access (person, project, access_from) \
         VALUES (1, 'default', 'hand')",
        "UPDATE people SET system_admin = 2",
        "INSERT INTO team_members VALUES (1, 'plugin', 1, 1, 0)",
        "INSERT INTO team_members VALUES (1, 'key', 1, 0, 0)",
        "INSERT INTO flag_owners (flag, kind, owner_id) VALUES ('f', 'group', 1)",
        "INSERT INTO api_keys (name, kind, fingerprint, created_by, created_at, \
         system_admin) VALUES ('c', 'connector', zeroblob(32), 'a', 1, 1)",
        "INSERT INTO webhooks (project, url, events, secret, created_at) \
         VALUES ('default', 'u', '{}', zeroblob(32), 1)",
        "INSERT INTO webhooks (project, url, events, secret, created_at) \
         VALUES ('default', 'u', '[]', zeroblob(31), 1)",
        "INSERT INTO decision_hooks (project, url, secret, timeout_ms, on_no_answer, \
         created_at) VALUES ('default', 'u', zeroblob(32), 0, 'deny', 1)",
        "INSERT INTO decision_hooks (project, url, secret, timeout_ms, on_no_answer, \
         created_at) VALUES ('default', 'u', zeroblob(32), 1, 'wait', 1)",
        "INSERT INTO plugins (name, component, sha256, description, memory_bytes, \
         call_timeout_ms, installed_at, enabled) VALUES ('p', x'00', 'a', '{}', 1, 1, 1, 2)",
        "UPDATE plugin_maximum SET memory_bytes = 0",
        "UPDATE plugin_maximum SET call_timeout_ms = 0",
    ] {
        let error = run(&mut connection, sql).await.expect_err(sql);
        let refusal = "CHECK constraint failed";
        assert!(refused_for(&connection, &error, refusal), "{sql}: {error}");
    }
}

/// A project's rename defers every reference to the end of its transaction (IOF-386), so on
/// PostgreSQL each one, a later migration's included, can be deferred.
#[tokio::test]
async fn every_reference_on_postgresql_can_wait_for_the_end_of_a_transaction() {
    let (_dir, mut connection) = migrated().await;
    if connection.backend_name() == "SQLite" {
        return;
    }
    let fixed: Vec<String> = sqlx::query_scalar(
        "SELECT conname::text FROM pg_constraint
         WHERE contype = 'f' AND NOT condeferrable
           AND connamespace = current_schema()::regnamespace",
    )
    .fetch_all(&mut connection)
    .await
    .unwrap();
    assert_eq!(fixed, Vec::<String>::new());
}
