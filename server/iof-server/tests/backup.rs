//! `iof-server backup <config> <path>` and `iof-server restore <config> <path>` run as an
//! operator runs them.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use sqlx::{Connection, SqliteConnection};

const BINARY: &str = env!("CARGO_BIN_EXE_iof-server");

struct Workspace {
    dir: tempfile::TempDir,
}

impl Workspace {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn config(&self) -> PathBuf {
        let path = self.path("iof.toml");
        let body = format!(
            "listen = \"127.0.0.1:0\"\ninsecure_http = true\ndatabase = \"{}\"\n\
             max_body_bytes = 65536\nrequest_timeout_seconds = 30\ndatabase_wait_ms = 10000\nrate_limit_requests = 1000\nrate_limit_window_seconds = 60\n\
             [signer]\nkind = \"file\"\npath = \"signing.pem\"\nkey_id = 1\n",
            self.path("iof.db").display()
        );
        std::fs::write(&path, body).unwrap();
        path
    }
}

fn run(args: &[&Path]) -> Output {
    Command::new(BINARY).args(args).output().unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

fn block_on<T>(future: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

fn execute(database: &Path, sql: &'static str) {
    block_on(async {
        let mut connection = iof_server::database::open(database).await.unwrap();
        sqlx::raw_sql(sql).execute(&mut connection).await.unwrap();
        // Waited for, since closing it writes the write-ahead log into the database.
        connection.close().await.unwrap();
    });
}

/// Every row of every table, the migration record included, as sorted text.
fn contents(database: &Path) -> Vec<String> {
    block_on(async {
        let url = format!("sqlite://{}?mode=ro", database.display());
        let mut connection = SqliteConnection::connect(&url).await.unwrap();
        let tables: Vec<String> = sqlx::query_scalar(
            "SELECT name FROM sqlite_schema WHERE type = 'table' \
             AND name NOT LIKE 'sqlite_%' ORDER BY name",
        )
        .fetch_all(&mut connection)
        .await
        .unwrap();
        let mut rows = Vec::new();
        for table in tables {
            let columns: Vec<String> =
                sqlx::query_scalar("SELECT name FROM pragma_table_info($1) ORDER BY cid")
                    .bind(&table)
                    .fetch_all(&mut connection)
                    .await
                    .unwrap();
            let row = columns
                .iter()
                .map(|column| format!("quote(\"{column}\")"))
                .collect::<Vec<_>>()
                .join(" || '|' || ");
            // The table and column names come from the database's own schema.
            let mut table_rows: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT '{table}: ' || {row} FROM \"{table}\""
            )))
            .fetch_all(&mut connection)
            .await
            .unwrap();
            rows.append(&mut table_rows);
        }
        rows.sort();
        rows
    })
}

fn flags_and_disabled(database: &Path) -> Vec<String> {
    contents(database)
        .into_iter()
        .filter(|row| row.starts_with("flags: ") || row.starts_with("disabled_flags: "))
        .collect()
}

#[test]
fn a_backup_restores_to_the_same_state() {
    let workspace = Workspace::new();
    let config = workspace.config();
    let database = workspace.path("iof.db");
    assert_eq!(run(&[Path::new("migrate"), &config]).status.code(), Some(0));
    execute(
        &database,
        "INSERT INTO flags (name, created_at) VALUES ('new-radio', 1);
         INSERT INTO disabled_flags (flag, disabled_by, disabled_at) VALUES ('new-radio', 'admin', 2);
         INSERT INTO devices (id, first_check_in, last_check_in) VALUES ('d1', 1, 3);
         UPDATE meta SET last_set_number = 7;",
    );
    let before = contents(&database);
    let backup = workspace.path("backup.db");

    let output = run(&[Path::new("backup"), &config, &backup]);
    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr(&output));

    // Later actions, disabling a flag included, are what a restore loses.
    execute(
        &database,
        "DELETE FROM disabled_flags; DELETE FROM devices; UPDATE meta SET last_set_number = 9;",
    );
    let restore = run(&[Path::new("restore"), &config, &backup]);
    assert_eq!(
        restore.status.code(),
        Some(0),
        "stderr: {}",
        stderr(&restore)
    );
    assert_eq!(run(&[Path::new("migrate"), &config]).status.code(), Some(0));

    assert_eq!(contents(&database), before);
    assert_eq!(
        flags_and_disabled(&database),
        [
            "disabled_flags: 'new-radio'|'admin'|2|'default'",
            "flags: 'new-radio'|''|1|'default'|NULL|'active'|0|NULL"
        ]
    );
}

#[test]
fn a_backup_can_be_taken_while_the_server_holds_the_lock() {
    let workspace = Workspace::new();
    let config = workspace.config();
    assert_eq!(run(&[Path::new("migrate"), &config]).status.code(), Some(0));
    let _lock = iof_server::database::lock(&workspace.path("iof.db")).unwrap();
    let backup = workspace.path("backup.db");

    let output = run(&[Path::new("backup"), &config, &backup]);

    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr(&output));
    assert_eq!(contents(&backup), contents(&workspace.path("iof.db")));
}

#[test]
fn an_existing_file_is_not_overwritten() {
    let workspace = Workspace::new();
    let config = workspace.config();
    assert_eq!(run(&[Path::new("migrate"), &config]).status.code(), Some(0));
    let backup = workspace.path("backup.db");
    std::fs::write(&backup, "keep me").unwrap();

    let output = run(&[Path::new("backup"), &config, &backup]);

    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).starts_with(&format!(
            "iof-server: cannot back up {} to {}:",
            workspace.path("iof.db").display(),
            backup.display()
        )),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), "keep me");
}

#[test]
fn a_database_that_is_not_there_is_reported_and_not_created() {
    let workspace = Workspace::new();
    let config = workspace.config();

    let output = run(&[Path::new("backup"), &config, &workspace.path("backup.db")]);

    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).starts_with(&format!(
            "iof-server: cannot open the database {}:",
            workspace.path("iof.db").display()
        )),
        "stderr: {}",
        stderr(&output)
    );
    assert!(!workspace.path("iof.db").exists());
    assert!(!workspace.path("backup.db").exists());
}

#[cfg(unix)]
#[test]
fn a_target_that_is_not_utf8_is_reported() {
    use std::os::unix::ffi::OsStrExt;
    let workspace = Workspace::new();
    let config = workspace.config();
    assert_eq!(run(&[Path::new("migrate"), &config]).status.code(), Some(0));
    let backup = workspace
        .dir
        .path()
        .join(std::ffi::OsStr::from_bytes(b"\xff.db"));

    let output = run(&[Path::new("backup"), &config, &backup]);

    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).ends_with(": the path is not UTF-8\n"),
        "stderr: {}",
        stderr(&output)
    );
    assert!(!backup.exists());
}

/// Backs up a migrated database with one flag, then changes the database after it.
fn backed_up(workspace: &Workspace) -> (PathBuf, PathBuf) {
    let config = workspace.config();
    let database = workspace.path("iof.db");
    assert_eq!(run(&[Path::new("migrate"), &config]).status.code(), Some(0));
    execute(
        &database,
        "INSERT INTO flags (name, created_at) VALUES ('new-radio', 1);",
    );
    let backup = workspace.path("backup.db");
    assert_eq!(
        run(&[Path::new("backup"), &config, &backup]).status.code(),
        Some(0)
    );
    execute(&database, "DELETE FROM flags;");
    (config, backup)
}

/// Leaves `database` as a server that was stopped does: a change is in the `-wal` file
/// beside it, and not yet in it.
fn stop_after_a_change(workspace: &Workspace) {
    let database = workspace.path("iof.db");
    let names = ["iof.db", "iof.db-wal"].map(|name| workspace.path(name));
    let stopped = block_on(async {
        let mut connection = iof_server::database::open(&database).await.unwrap();
        sqlx::raw_sql("INSERT INTO flags (name, created_at) VALUES ('late', 2);")
            .execute(&mut connection)
            .await
            .unwrap();
        // As the files are while it is open: closing it writes the log into the database.
        let open = names.each_ref().map(|name| std::fs::read(name).unwrap());
        connection.close().await.unwrap();
        open
    });
    for (name, bytes) in names.iter().zip(stopped) {
        std::fs::write(name, bytes).unwrap();
    }
}

#[test]
fn a_restore_after_a_server_was_stopped_brings_back_the_backup_alone() {
    let workspace = Workspace::new();
    let (config, backup) = backed_up(&workspace);
    stop_after_a_change(&workspace);
    assert!(workspace.path("iof.db-wal").metadata().unwrap().len() > 0);

    let output = run(&[Path::new("restore"), &config, &backup]);

    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr(&output));
    assert!(!workspace.path("iof.db-wal").exists());
    assert_eq!(
        flags_and_disabled(&workspace.path("iof.db")),
        ["flags: 'new-radio'|''|1|'default'|NULL|'active'|0|NULL"]
    );
}

/// The names of the files in the workspace, but for the lock.
fn files(workspace: &Workspace) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(workspace.dir.path())
        .unwrap()
        .map(|file| file.unwrap().file_name().into_string().unwrap())
        .filter(|name| !name.ends_with(".lock"))
        .collect();
    names.sort();
    names
}

#[test]
fn a_restore_from_a_copy_of_a_stopped_servers_files_holds_its_last_change() {
    use std::os::unix::fs::PermissionsExt;
    let workspace = Workspace::new();
    let (config, backup) = backed_up(&workspace);
    stop_after_a_change(&workspace);
    for side in ["", "-wal"] {
        std::fs::copy(
            workspace.path(&format!("iof.db{side}")),
            workspace.path(&format!("copy.db{side}")),
        )
        .unwrap();
    }
    let copy = workspace.path("copy.db");
    std::fs::set_permissions(&copy, std::fs::Permissions::from_mode(0o600)).unwrap();
    let copied =
        ["copy.db", "copy.db-wal"].map(|name| std::fs::read(workspace.path(name)).unwrap());
    let back = run(&[Path::new("restore"), &config, &backup]);
    assert_eq!(back.status.code(), Some(0), "stderr: {}", stderr(&back));

    let output = run(&[Path::new("restore"), &config, &copy]);

    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr(&output));
    assert_eq!(
        files(&workspace),
        ["backup.db", "copy.db", "copy.db-wal", "iof.db", "iof.toml"]
    );
    for (name, before) in ["copy.db", "copy.db-wal"].iter().zip(copied) {
        assert_eq!(
            std::fs::read(workspace.path(name)).unwrap(),
            before,
            "{name}"
        );
    }
    let database = workspace.path("iof.db");
    let mode = database.metadata().unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600, "as the copy's, which may be secret");
    assert_eq!(
        flags_and_disabled(&database),
        ["flags: 'late'|''|2|'default'|NULL|'active'|0|NULL"]
    );
}

#[test]
fn a_restore_leaves_no_other_file_beside_a_copy_with_no_log() {
    let workspace = Workspace::new();
    let (config, _) = backed_up(&workspace);
    // In the write-ahead mode, as a database is whose last connection closed.
    let copy = workspace.path("copy.db");
    std::fs::copy(workspace.path("iof.db"), &copy).unwrap();

    let output = run(&[Path::new("restore"), &config, &copy]);

    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr(&output));
    assert_eq!(
        files(&workspace),
        ["backup.db", "copy.db", "iof.db", "iof.toml"]
    );
}

#[test]
fn a_restore_after_a_migration_was_cut_off_brings_back_the_backup_alone() {
    let workspace = Workspace::new();
    let (config, backup) = backed_up(&workspace);
    let database = workspace.path("iof.db");
    let names = ["iof.db", "iof.db-journal"].map(|name| workspace.path(name));
    let cut_off = block_on(async {
        let mut connection = iof_server::database::open(&database).await.unwrap();
        // A file's first migration runs before it keeps a write-ahead log.
        sqlx::raw_sql("PRAGMA journal_mode = DELETE; BEGIN; CREATE TABLE half_made (a TEXT);")
            .execute(&mut connection)
            .await
            .unwrap();
        let open = names.each_ref().map(|name| std::fs::read(name).unwrap());
        connection.close().await.unwrap();
        open
    });
    for (name, bytes) in names.iter().zip(cut_off) {
        std::fs::write(name, bytes).unwrap();
    }

    let output = run(&[Path::new("restore"), &config, &backup]);

    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr(&output));
    assert!(!workspace.path("iof.db-journal").exists());
    assert_eq!(
        flags_and_disabled(&database),
        ["flags: 'new-radio'|''|1|'default'|NULL|'active'|0|NULL"]
    );
}

#[test]
fn a_backup_of_a_stopped_server_holds_its_last_change() {
    let workspace = Workspace::new();
    let (config, _) = backed_up(&workspace);
    stop_after_a_change(&workspace);
    let backup = workspace.path("late.db");

    let output = run(&[Path::new("backup"), &config, &backup]);

    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr(&output));
    assert_eq!(
        flags_and_disabled(&backup),
        ["flags: 'late'|''|2|'default'|NULL|'active'|0|NULL"]
    );
}

#[test]
fn a_restore_over_a_damaged_database_with_a_log_is_refused_until_it_is_moved() {
    let workspace = Workspace::new();
    let (config, backup) = backed_up(&workspace);
    stop_after_a_change(&workspace);
    let database = workspace.path("iof.db");
    std::fs::write(&database, "damaged by the disk, and no database").unwrap();
    let log = std::fs::read(workspace.path("iof.db-wal")).unwrap();

    let refused = run(&[Path::new("restore"), &config, &backup]);

    assert_eq!(refused.status.code(), Some(2));
    assert_eq!(
        stderr(&refused),
        format!(
            "iof-server: cannot restore over {}: what its server left beside it cannot be \
             rolled into it (file is not a database). Move it and the files whose names start \
             with its own elsewhere, then restore\n",
            database.display()
        )
    );
    assert_eq!(std::fs::read(workspace.path("iof.db-wal")).unwrap(), log);
    assert!(!workspace.path("iof.db.restoring").exists());

    for name in ["iof.db", "iof.db-wal", "iof.db-shm"] {
        let _ = std::fs::rename(workspace.path(name), workspace.path(&format!("old-{name}")));
    }
    let restored = run(&[Path::new("restore"), &config, &backup]);
    assert_eq!(
        restored.status.code(),
        Some(0),
        "stderr: {}",
        stderr(&restored)
    );
    assert_eq!(
        flags_and_disabled(&database),
        ["flags: 'new-radio'|''|1|'default'|NULL|'active'|0|NULL"]
    );
}

#[test]
fn a_restore_is_refused_while_the_server_holds_the_lock() {
    let workspace = Workspace::new();
    let (config, backup) = backed_up(&workspace);
    let _lock = iof_server::database::lock(&workspace.path("iof.db")).unwrap();

    let output = run(&[Path::new("restore"), &config, &backup]);

    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).starts_with("iof-server: another iof-server is using "),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(
        flags_and_disabled(&workspace.path("iof.db")),
        Vec::<String>::new()
    );
}

#[test]
fn a_backup_that_is_not_there_is_reported() {
    let workspace = Workspace::new();
    let (config, _) = backed_up(&workspace);
    let missing = workspace.path("missing.db");

    let output = run(&[Path::new("restore"), &config, &missing]);

    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).starts_with(&format!(
            "iof-server: cannot restore {} over {}:",
            missing.display(),
            workspace.path("iof.db").display()
        )),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(
        flags_and_disabled(&workspace.path("iof.db")),
        Vec::<String>::new()
    );
}

/// Restores from `backup`, which is not a backup of an IoF database, and checks that the
/// database is left as it was and the operator is told why.
fn refused_as_not_a_backup(workspace: &Workspace, config: &Path, backup: &Path, reason: &str) {
    let database = workspace.path("iof.db");
    let before = std::fs::read(&database).unwrap();

    let output = run(&[Path::new("restore"), config, backup]);

    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        stderr(&output),
        format!(
            "iof-server: cannot restore {} over {}: it is not a backup of an IoF \
             database ({reason})\n",
            backup.display(),
            database.display()
        )
    );
    assert_eq!(std::fs::read(&database).unwrap(), before);
    assert!(!workspace.path("iof.db.restoring").exists());
}

#[test]
fn a_file_that_is_not_a_backup_is_refused() {
    let workspace = Workspace::new();
    let (config, _) = backed_up(&workspace);

    refused_as_not_a_backup(&workspace, &config, &config, "file is not a database");
}

#[test]
fn an_sqlite_database_that_is_not_iof_is_refused() {
    let workspace = Workspace::new();
    let (config, _) = backed_up(&workspace);
    let other = workspace.path("other.db");
    execute(&other, "CREATE TABLE notes (text TEXT);");

    refused_as_not_a_backup(&workspace, &config, &other, "it has no IoF migrations");
}

#[test]
fn an_sqlx_database_of_another_program_is_refused() {
    let workspace = Workspace::new();
    let (config, _) = backed_up(&workspace);
    let other = workspace.path("other.db");
    execute(
        &other,
        "CREATE TABLE _sqlx_migrations (version BIGINT PRIMARY KEY, description TEXT NOT NULL, \
         installed_on TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP, success BOOLEAN NOT NULL, \
         checksum BLOB NOT NULL, execution_time BIGINT NOT NULL); \
         INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time) \
         VALUES (1, 'schema', TRUE, x'00112233', 0); \
         CREATE TABLE notes (text TEXT);",
    );

    refused_as_not_a_backup(&workspace, &config, &other, "it has no IoF migrations");
}

#[test]
fn a_damaged_backup_is_refused() {
    let workspace = Workspace::new();
    let (config, backup) = backed_up(&workspace);
    // Cut the copy short: its header still names more pages than the file holds.
    let bytes = std::fs::read(&backup).unwrap();
    let page = usize::from(u16::from_be_bytes([bytes[16], bytes[17]]));
    std::fs::write(&backup, &bytes[..bytes.len() - page]).unwrap();

    let output = run(&[Path::new("restore"), &config, &backup]);

    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).starts_with(&format!(
            "iof-server: cannot restore {} over {}: it is not a backup of an IoF database (",
            backup.display(),
            workspace.path("iof.db").display()
        )),
        "stderr: {}",
        stderr(&output)
    );
    assert_eq!(
        flags_and_disabled(&workspace.path("iof.db")),
        Vec::<String>::new()
    );
}
