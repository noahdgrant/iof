//! A database whose groups had conditions before `starts_with` keeps every condition once
//! migrated, on SQLite, where the migration builds the table again, and on PostgreSQL when
//! `IOF_TEST_POSTGRES` is set.

use iof_server::database::Pool;
use iof_server_test_support::database as test_database;
use sqlx::Row;

use iof_server::database::{self, Location};
use iof_server_test_support::database::database as location;

/// The last migration of each directory before `starts_with`.
const SQLITE_BEFORE: i64 = 32;
const POSTGRES_BEFORE: i64 = 18;

/// Two groups with a condition of each `op` there was, on two fields and on the firmware
/// version, which has no field.
const HELD: &str = r#"
INSERT INTO field_definitions (project, target, name, created_at, version) VALUES
    ('default', 'device', 'site', 1, 0), ('default', 'device', 'modem', 1, 1);
INSERT INTO groups (project, name, created_at, match_any) VALUES
    ('default', 'north', 1, 0), ('default', 'any-site', 1, 1);
INSERT INTO group_conditions (project, group_name, position, name, op, operands) VALUES
    ('default', 'north', 1, 'site', 'equals', '["oslo"]'),
    ('default', 'north', 2, 'site', 'not_in', '["lab","store"]'),
    ('default', 'north', 3, 'modem', 'range', '["1.0","2.0"]'),
    ('default', 'north', 4, NULL, 'at_least', '["1.2.3"]'),
    ('default', 'any-site', 1, 'site', 'in', '["oslo","bergen"]'),
    ('default', 'any-site', 2, 'site', 'not_equals', '["lab"]'),
    ('default', 'any-site', 3, 'modem', 'below', '["3"]');
"#;

type Row7 = (String, String, i64, String, Option<String>, String, String);

/// The server's database in `HELD`'s state, as the schema before `starts_with` holds it,
/// migrated.
async fn upgraded(dir: &tempfile::TempDir) -> Pool {
    let location = location(dir.path());
    let mut connection = database::open(location.clone()).await.unwrap();
    let (mut before, last) = match &location {
        Location::Sqlite(_) => (sqlx::migrate!(), SQLITE_BEFORE),
        Location::Postgres(_) => (sqlx::migrate!("./migrations-postgres"), POSTGRES_BEFORE),
    };
    before.migrations = before
        .iter()
        .filter(|migration| migration.version <= last)
        .cloned()
        .collect();
    before.run(&mut connection).await.unwrap();
    sqlx::raw_sql(HELD).execute(&mut connection).await.unwrap();
    drop(connection);
    database::migrate(location.clone()).await.unwrap();
    database::pool(location).await.unwrap()
}

async fn conditions(pool: &Pool) -> Vec<Row7> {
    sqlx::query(
        "SELECT project, group_name, position, target, name, op, operands \
         FROM group_conditions ORDER BY group_name, position",
    )
    .fetch_all(pool.raw())
    .await
    .unwrap()
    .iter()
    .map(|row| {
        (
            row.get(0),
            row.get(1),
            row.get(2),
            row.get(3),
            row.get(4),
            row.get(5),
            row.get(6),
        )
    })
    .collect()
}

async fn add(pool: &Pool, position: i64, name: &str, op: &str) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO group_conditions (project, group_name, position, name, op, operands) \
         VALUES ('default', 'any-site', $1, $2, $3, '[\"x\"]')",
    )
    .bind(position)
    .bind(name)
    .bind(op)
    .execute(&mut *test_database::connection(pool).await)
    .await
    .map(drop)
}

#[tokio::test]
async fn every_condition_stays_and_the_table_keeps_its_rules() {
    let dir = tempfile::tempdir().unwrap();
    let pool = upgraded(&dir).await;
    let row = |group: &str, position, name: Option<&str>, op: &str, operands: &str| {
        (
            "default".to_owned(),
            group.to_owned(),
            position,
            "device".to_owned(),
            name.map(str::to_owned),
            op.to_owned(),
            operands.to_owned(),
        )
    };
    let any_site = vec![
        row("any-site", 1, Some("site"), "in", r#"["oslo","bergen"]"#),
        row("any-site", 2, Some("site"), "not_equals", r#"["lab"]"#),
        row("any-site", 3, Some("modem"), "below", r#"["3"]"#),
    ];
    let north = vec![
        row("north", 1, Some("site"), "equals", r#"["oslo"]"#),
        row("north", 2, Some("site"), "not_in", r#"["lab","store"]"#),
        row("north", 3, Some("modem"), "range", r#"["1.0","2.0"]"#),
        row("north", 4, None, "at_least", r#"["1.2.3"]"#),
    ];
    assert_eq!(conditions(&pool).await, [any_site.clone(), north].concat());

    // A group's removal still takes its conditions with it.
    sqlx::query("DELETE FROM groups WHERE name = 'north'")
        .execute(&mut *test_database::connection(&pool).await)
        .await
        .unwrap();
    assert_eq!(conditions(&pool).await, any_site);

    // The new op is taken, and a field still has to be defined, an op known, and a
    // condition with no field one that compares versions.
    add(&pool, 4, "site", "starts_with").await.unwrap();
    assert!(add(&pool, 5, "undefined", "equals").await.is_err());
    assert!(add(&pool, 6, "site", "like").await.is_err());
    let no_field = sqlx::query(
        "INSERT INTO group_conditions (project, group_name, position, name, op, operands) \
         VALUES ('default', 'any-site', 7, NULL, 'starts_with', '[\"1.\"]')",
    )
    .execute(&mut *test_database::connection(&pool).await)
    .await;
    assert!(no_field.is_err());
    assert_eq!(conditions(&pool).await.len(), 4);
}
