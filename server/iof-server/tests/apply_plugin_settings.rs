//! `iof-server apply-plugin-settings`, on SQLite, or on PostgreSQL when
//! `IOF_TEST_POSTGRES` is set. That a serving copy follows is in `postgres.rs`, since on
//! SQLite the command runs with the server stopped.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use iof_protocol::vectors;
use iof_server::database::{self, Location};

use iof_server_test_support::database as test_database;

fn command(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_iof-server"))
        .args(args)
        .output()
        .unwrap()
}

fn said(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

fn secret(path: &Path, bytes: &[u8]) {
    std::fs::write(path, bytes).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
}

/// A configuration of the install in `dir`, with these plugin settings.
fn config(dir: &Path, location: &Location, name: &str, top: &str, table: &str) -> PathBuf {
    let database = match location {
        Location::Sqlite(path) => format!("database = \"{}\"", path.display()),
        Location::Postgres(url) => {
            secret(&dir.join("postgres-url"), url.as_bytes());
            format!(
                "postgres.url_file = \"{}\"\npostgres.connections = 2\n\
                 postgres.stop_notice_seconds = 0",
                dir.join("postgres-url").display()
            )
        }
    };
    secret(
        &dir.join("signing.pem"),
        &std::fs::read(vectors::path("keys/key-1-private.pem")).unwrap(),
    );
    let body = format!(
        "listen = \"127.0.0.1:0\"\ninsecure_http = true\n{database}\nmax_body_bytes = 65536\n\
         request_timeout_seconds = 30\ndatabase_wait_ms = 10000\nrate_limit_requests = 100000\n\
         rate_limit_window_seconds = 60\n{top}\
         [signer]\nkind = \"file\"\npath = \"{}\"\nkey_id = 1\n{table}",
        dir.join("signing.pem").display()
    );
    std::fs::write(dir.join(name), body).unwrap();
    dir.join(name)
}

/// The signature requirement, the most memory and the most call time the database holds.
async fn stored(location: &Location) -> (i64, Option<i64>, Option<i64>) {
    let mut connection = database::open(location).await.unwrap();
    sqlx::query_as("SELECT require_signatures, memory_bytes, call_timeout_ms FROM plugin_maximum")
        .fetch_one(&mut connection)
        .await
        .unwrap()
}

#[tokio::test]
async fn apply_plugin_settings_changes_each_setting() {
    let dir = tempfile::tempdir().unwrap();
    let location = test_database::database(dir.path());
    database::migrate(&location).await.unwrap();
    let strict = config(
        dir.path(),
        &location,
        "strict.toml",
        "require_plugin_signatures = true\n",
        "[plugin_maximum]\nmemory_bytes = 134217728\ncall_timeout_ms = 2000\n",
    );
    let loose = config(dir.path(), &location, "loose.toml", "", "");
    let apply = |config: &Path, more: &[&str]| {
        let mut args = vec!["apply-plugin-settings", config.to_str().unwrap()];
        args.extend(more);
        let output = command(&args);
        assert!(output.status.success(), "{}", said(&output.stderr));
        output
    };
    let changes = "require_plugin_signatures: false -> true\n\
                   [plugin_maximum] memory_bytes: none -> 134217728\n\
                   [plugin_maximum] call_timeout_ms: none -> 2000\n";

    let dry = apply(&strict, &["--dry-run"]);
    assert_eq!(said(&dry.stdout), changes);
    assert_eq!(stored(&location).await, (0, None, None));

    let applied = apply(&strict, &[]);
    assert_eq!(said(&applied.stdout), changes);
    assert_eq!(stored(&location).await, (1, Some(134217728), Some(2000)));

    let again = apply(&strict, &[]);
    assert_eq!(said(&again.stdout), "");
    assert_eq!(
        said(&again.stderr),
        "iof-server: the install already has these settings\n"
    );
    assert_eq!(stored(&location).await, (1, Some(134217728), Some(2000)));

    // No copy has served this install, and it holds what was applied all the same. On
    // SQLite a server takes the settings of its own file.
    if matches!(location, Location::Postgres(_)) {
        let other = command(&["serve", loose.to_str().unwrap()]);
        assert_eq!(other.status.code(), Some(2), "{}", said(&other.stderr));
        assert!(
            said(&other.stderr).contains(
                "require_plugin_signatures is false here and true for the install, and \
                 [plugin_maximum] memory_bytes is none here and 134217728 for the install, and \
                 [plugin_maximum] call_timeout_ms is none here and 2000 for the install"
            ),
            "{}",
            said(&other.stderr)
        );
    }

    let undone = apply(&loose, &[]);
    assert_eq!(
        said(&undone.stdout),
        "require_plugin_signatures: true -> false\n\
         [plugin_maximum] memory_bytes: 134217728 -> none\n\
         [plugin_maximum] call_timeout_ms: 2000 -> none\n"
    );
    assert_eq!(stored(&location).await, (0, None, None));
}
