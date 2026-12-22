//! `iof-server migrate <config>` run as an operator runs it.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use sqlx::{Connection, SqliteConnection};

struct Workspace {
    dir: tempfile::TempDir,
}

impl Workspace {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn database(&self) -> PathBuf {
        self.dir.path().join("iof.db")
    }

    /// Writes a configuration file: `SERVING`, then `body` with `{database}` replaced by
    /// the database path.
    fn config(&self, body: &str) -> PathBuf {
        let path = self.dir.path().join("iof.toml");
        let database = self.database().display().to_string();
        let body = format!("{SERVING}{}", body.replace("{database}", &database));
        std::fs::write(&path, body).unwrap();
        path
    }
}

fn migrate(config: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_iof-server"))
        .arg("migrate")
        .arg(config)
        .output()
        .unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

fn tables(database: &Path) -> Vec<String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let url = format!("sqlite://{}?mode=ro", database.display());
            let mut connection = SqliteConnection::connect(&url).await.unwrap();
            sqlx::query_scalar(
                "SELECT name FROM sqlite_schema WHERE type = 'table' \
             AND name NOT LIKE 'sqlite_%' AND name NOT LIKE '_sqlx_%' ORDER BY name",
            )
            .fetch_all(&mut connection)
            .await
            .unwrap()
        })
}

/// The signer is not opened by `migrate`, so its key file need not exist.
const SIGNER: &str = "[signer]\nkind = \"file\"\npath = \"signing.pem\"\nkey_id = 1\n";

/// Keys every valid file needs that these tests do not vary.
const SERVING: &str = "listen = \"127.0.0.1:0\"\ninsecure_http = true\n\
                       request_timeout_seconds = 30\ndatabase_wait_ms = 10000\nrate_limit_requests = 1000\nrate_limit_window_seconds = 60\n";

const VALID: &str = "database = \"{database}\"\nmax_body_bytes = 65536\n";

fn valid() -> String {
    format!("{VALID}{SIGNER}")
}

#[test]
fn creates_the_database_with_every_table_in_the_design() {
    let workspace = Workspace::new();
    let output = migrate(&workspace.config(&valid()));

    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr(&output));
    assert_eq!(
        tables(&workspace.database()),
        [
            "api_keys",
            "change_log",
            "change_log_flags",
            "decision_hooks",
            "deleted_flags",
            "device_fields",
            "device_flags",
            "device_sets",
            "devices",
            "disabled_flags",
            "field_definitions",
            "flag_attachments",
            "flag_fields",
            "flag_limits",
            "flag_owners",
            "flag_templates",
            "flags",
            "frozen_devices",
            "frozen_flags",
            "group_conditions",
            "group_devices",
            "groups",
            "install_log",
            "loose_devices",
            "loose_freezes",
            "meta",
            "people",
            "person_access",
            "plugin_entries",
            "plugin_events",
            "plugin_maximum",
            "plugin_storage",
            "plugin_timers",
            "plugins",
            "projects",
            "publishers",
            "retries",
            "sessions",
            "settings",
            "sign_ins",
            "standing_exclusions",
            "team_members",
            "teams",
            "webhook_deliveries",
            "webhooks",
        ]
    );
}

#[test]
fn running_it_again_changes_nothing() {
    let workspace = Workspace::new();
    let config = workspace.config(&valid());
    assert_eq!(migrate(&config).status.code(), Some(0));

    let again = migrate(&config);

    assert_eq!(again.status.code(), Some(0), "stderr: {}", stderr(&again));
    assert_eq!(tables(&workspace.database()).len(), 45);
}

#[test]
fn refuses_a_configuration_without_max_body_bytes() {
    let workspace = Workspace::new();
    let output = migrate(&workspace.config(&format!("database = \"{{database}}\"\n{SIGNER}")));

    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("missing field `max_body_bytes`"),
        "stderr: {}",
        stderr(&output)
    );
    assert!(!workspace.database().exists());
}

#[test]
fn refuses_a_configuration_without_database() {
    let workspace = Workspace::new();
    let output = migrate(&workspace.config(&format!("max_body_bytes = 65536\n{SIGNER}")));

    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("has no database"),
        "stderr: {}",
        stderr(&output)
    );
}

#[test]
fn refuses_an_unknown_key_so_a_typo_is_not_ignored() {
    let workspace = Workspace::new();
    let output = migrate(&workspace.config(&format!("{VALID}max_body_byte = 1\n{SIGNER}")));

    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("unknown field `max_body_byte`"),
        "stderr: {}",
        stderr(&output)
    );
    assert!(!workspace.database().exists());
}

#[test]
fn refuses_a_configuration_file_that_is_not_there() {
    let workspace = Workspace::new();
    let missing = workspace.dir.path().join("absent.toml");
    let output = migrate(&missing);

    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).starts_with(&format!("iof-server: cannot read {}:", missing.display())),
        "stderr: {}",
        stderr(&output)
    );
}

#[test]
fn reports_a_database_it_cannot_create() {
    let workspace = Workspace::new();
    let config = workspace.config(&format!(
        "database = \"{{database}}/no/such/dir/iof.db\"\nmax_body_bytes = 65536\n{SIGNER}"
    ));
    let output = migrate(&config);

    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).starts_with("iof-server: cannot open the lock file"),
        "stderr: {}",
        stderr(&output)
    );
}

/// A plugin installed before the limits an admin gave were stored apart keeps, as given,
/// each limit that is not what it declares.
#[tokio::test]
async fn a_limit_of_before_that_is_not_the_declared_one_counts_as_given() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("iof.db");
    let mut connection = iof_server::database::open(&path).await.unwrap();
    let mut before = sqlx::migrate!();
    before.migrations = before
        .iter()
        .filter(|migration| migration.version <= 15)
        .cloned()
        .collect();
    before.run(&mut connection).await.unwrap();
    sqlx::raw_sql(
        "INSERT INTO plugins (name, component, sha256, description, memory_bytes,
             call_timeout_ms, declared_memory_bytes, declared_call_timeout_ms, installed_at)
         VALUES ('memory', x'00', 'a', '{}', 9, 5, 7, 5, 1),
                ('time', x'00', 'a', '{}', 7, 9, 7, 5, 1);",
    )
    .execute(&mut connection)
    .await
    .unwrap();

    iof_server::database::migrate(&path).await.unwrap();

    let given: Vec<(String, Option<i64>, Option<i64>)> = sqlx::query_as(
        "SELECT name, given_memory_bytes, given_call_timeout_ms FROM plugins ORDER BY name",
    )
    .fetch_all(&mut connection)
    .await
    .unwrap();
    assert_eq!(
        given,
        [
            ("memory".to_owned(), Some(9), None),
            ("time".to_owned(), None, Some(9))
        ]
    );
}

/// A group defined by fields before conditions had operators holds the same devices after.
#[tokio::test]
async fn a_match_of_before_becomes_conditions_that_each_equal_a_value() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("iof.db");
    let mut connection = iof_server::database::open(&path).await.unwrap();
    let mut before = sqlx::migrate!();
    before.migrations = before
        .iter()
        .filter(|migration| migration.version <= 12)
        .cloned()
        .collect();
    before.run(&mut connection).await.unwrap();
    sqlx::raw_sql(
        "INSERT INTO devices (id, first_check_in, last_check_in) VALUES ('d1', 1, 1), ('d2', 1, 1);
         INSERT INTO groups (name, created_at) VALUES ('north', 1);
         INSERT INTO field_definitions (project, target, name, created_at)
             VALUES ('default', 'device', 'site', 1), ('default', 'device', 'tier', 1);
         INSERT INTO device_fields (device_id, name, value)
             VALUES ('d1', 'site', 'oslo'), ('d1', 'tier', 'beta'), ('d2', 'site', 'oslo');
         INSERT INTO group_matches (group_name, name, value)
             VALUES ('north', 'tier', 'beta'), ('north', 'site', 'oslo');",
    )
    .execute(&mut connection)
    .await
    .unwrap();

    iof_server::database::migrate(&path).await.unwrap();

    let conditions: Vec<(i64, String, String, String)> = sqlx::query_as(
        "SELECT position, name, op, operands FROM group_conditions ORDER BY position",
    )
    .fetch_all(&mut connection)
    .await
    .unwrap();
    let equals = |position, name: &str, operands: &str| {
        (
            position,
            name.to_owned(),
            "equals".to_owned(),
            operands.to_owned(),
        )
    };
    assert_eq!(
        conditions,
        [
            equals(1, "site", "[\"oslo\"]"),
            equals(2, "tier", "[\"beta\"]")
        ]
    );
    let members: Vec<String> = sqlx::query_scalar("SELECT device_id FROM group_members")
        .fetch_all(&mut connection)
        .await
        .unwrap();
    assert_eq!(members, ["d1"]);
}

/// A field that made groups before a plugin's fields could keeps its mark and its cap, and
/// its values stay.
#[tokio::test]
async fn a_field_that_made_groups_before_a_plugins_fields_still_does() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("iof.db");
    let mut connection = iof_server::database::open(&path).await.unwrap();
    let mut before = sqlx::migrate!();
    before.migrations = before
        .iter()
        .filter(|migration| migration.version <= 35)
        .cloned()
        .collect();
    before.run(&mut connection).await.unwrap();
    sqlx::raw_sql(
        "INSERT INTO devices (id, first_check_in, last_check_in) VALUES ('d1', 1, 1);
         INSERT INTO field_definitions
             (project, target, name, created_at, connector, must_be_known, makes_groups, max_groups)
             VALUES ('default', 'device', 'site', 1, 1, 0, 1, 5),
                    ('default', 'device', 'tier', 1, 1, 1, 1, NULL),
                    ('default', 'device', 'room', 1, 0, 0, 0, NULL);
         INSERT INTO device_fields (device_id, name, value) VALUES ('d1', 'site', 'oslo');",
    )
    .execute(&mut connection)
    .await
    .unwrap();

    iof_server::database::migrate(&path).await.unwrap();

    let marked: Vec<(String, i64, Option<i64>, i64)> = sqlx::query_as(
        "SELECT name, makes_groups, max_groups, plugin FROM field_definitions ORDER BY name",
    )
    .fetch_all(&mut connection)
    .await
    .unwrap();
    assert_eq!(
        marked,
        [
            ("room".to_owned(), 0, None, 0),
            ("site".to_owned(), 1, Some(5), 0),
            ("tier".to_owned(), 1, None, 0)
        ]
    );
    let values: i64 = sqlx::query_scalar("SELECT count(*) FROM device_fields")
        .fetch_one(&mut connection)
        .await
        .unwrap();
    assert_eq!(values, 1);
}
