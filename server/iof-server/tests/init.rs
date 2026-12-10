//! `iof-server init <config> <name>` run as an operator runs it: it creates the first
//! admin key and prints it once.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use iof_server::database;
use iof_server::keys::{self, Kind};
use iof_server::roles::{Access, Role};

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

    fn config(&self) -> PathBuf {
        let path = self.dir.path().join("iof.toml");
        let body = format!(
            "listen = \"127.0.0.1:0\"\ninsecure_http = true\ndatabase = \"{}\"\nmax_body_bytes = 65536\n\
             request_timeout_seconds = 30\nrate_limit_requests = 1000\nrate_limit_window_seconds = 60\n\
             [signer]\nkind = \"file\"\npath = \"/etc/iof/signing.pem\"\nkey_id = 2\n",
            self.database().display()
        );
        std::fs::write(&path, body).unwrap();
        path
    }
}

fn init(config: &Path, name: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_iof-server"))
        .arg("init")
        .arg(config)
        .arg(name)
        .output()
        .unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

#[test]
fn prints_the_first_admin_key_once_on_stdout() {
    let workspace = Workspace::new();

    let output = init(&workspace.config(), "alice");

    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        text(&output.stderr)
    );
    let stdout = text(&output.stdout);
    let token = stdout.strip_suffix('\n').unwrap();
    assert!(token.starts_with("iof_operator_"), "{stdout}");
    assert_eq!(
        text(&output.stderr),
        "iof-server: created the admin key \"alice\". It is shown once: store it now.\n"
    );
    let caller = block_on(async {
        let mut connection = database::open(&workspace.database()).await.unwrap();
        keys::authenticate(&mut connection, token, Kind::Operator).await
    })
    .unwrap();
    assert_eq!(caller.name, "alice");
    assert_eq!((caller.role, caller.groups), (Some(Role::Admin), None));
    let created_by: String = block_on(async {
        let mut connection = database::open(&workspace.database()).await.unwrap();
        sqlx::query_scalar("SELECT created_by FROM api_keys WHERE id = $1")
            .bind(caller.id)
            .fetch_one(&mut connection)
            .await
    })
    .unwrap();
    assert_eq!(created_by, "iof-server init");
}

#[test]
fn refuses_when_an_admin_key_for_every_device_exists() {
    let workspace = Workspace::new();
    let config = workspace.config();
    assert_eq!(init(&config, "alice").status.code(), Some(0));

    let again = init(&config, "bob");

    assert_eq!(again.status.code(), Some(2));
    assert_eq!(text(&again.stdout), "");
    assert_eq!(
        text(&again.stderr),
        "iof-server: an admin key for every device already exists, so init created none. \
         An admin creates more keys with the operator API.\n"
    );
}

#[test]
fn works_again_once_no_admin_key_reaches_every_device() {
    let workspace = Workspace::new();
    let config = workspace.config();
    assert_eq!(init(&config, "alice").status.code(), Some(0));
    block_on(async {
        let mut connection = database::open(&workspace.database()).await.unwrap();
        sqlx::raw_sql("INSERT INTO groups (name, created_at) VALUES ('lab', 1)")
            .execute(&mut connection)
            .await
            .unwrap();
        keys::set_access(&mut connection, 1, &Access::limited(Role::Admin, &["lab"]))
            .await
            .unwrap();
        keys::create(
            &mut connection,
            "bob",
            Kind::Operator,
            Some(&Access::unlimited(Role::Operator)),
            "alice",
            2,
        )
        .await
        .unwrap();
    });

    let again = init(&config, "carol");

    assert_eq!(
        again.status.code(),
        Some(0),
        "stderr: {}",
        text(&again.stderr)
    );
}

#[test]
fn works_again_once_every_admin_key_is_revoked() {
    let workspace = Workspace::new();
    let config = workspace.config();
    assert_eq!(init(&config, "alice").status.code(), Some(0));
    block_on(async {
        let mut connection = database::open(&workspace.database()).await.unwrap();
        keys::revoke(&mut connection, 1, 1).await.unwrap();
    });

    let again = init(&config, "alice");

    assert_eq!(
        again.status.code(),
        Some(0),
        "stderr: {}",
        text(&again.stderr)
    );
}

#[test]
fn a_live_connector_key_does_not_block_init() {
    let workspace = Workspace::new();
    let config = workspace.config();
    assert_eq!(init(&config, "alice").status.code(), Some(0));
    block_on(async {
        let mut connection = database::open(&workspace.database()).await.unwrap();
        keys::create(
            &mut connection,
            "gateway",
            Kind::Connector,
            None,
            "alice",
            2,
        )
        .await
        .unwrap();
        keys::revoke(&mut connection, 1, 3).await.unwrap();
    });

    let again = init(&config, "bob");

    assert_eq!(
        again.status.code(),
        Some(0),
        "stderr: {}",
        text(&again.stderr)
    );
    let stdout = text(&again.stdout);
    let token = stdout.strip_suffix('\n').unwrap();
    assert!(token.starts_with("iof_operator_"), "{stdout}");
    let caller = block_on(async {
        let mut connection = database::open(&workspace.database()).await.unwrap();
        keys::authenticate(&mut connection, token, Kind::Operator).await
    })
    .unwrap();
    assert_eq!(caller.name, "bob");
}

#[test]
fn refuses_an_empty_name() {
    let workspace = Workspace::new();

    let output = init(&workspace.config(), "");

    assert_eq!(output.status.code(), Some(2));
    assert_eq!(text(&output.stdout), "");
    assert_eq!(text(&output.stderr), "iof-server: a key needs a name\n");
}

#[test]
fn refuses_while_the_server_holds_the_lock() {
    let workspace = Workspace::new();
    let config = workspace.config();
    let lock = database::lock(&workspace.database()).unwrap();

    let output = init(&config, "alice");

    assert_eq!(output.status.code(), Some(2));
    assert_eq!(text(&output.stdout), "");
    assert_eq!(
        text(&output.stderr),
        format!(
            "iof-server: another iof-server is using {}: {}.lock is locked\n",
            workspace.database().display(),
            workspace.database().display()
        )
    );
    drop(lock);
    let after = init(&config, "bob");
    assert_eq!(
        after.status.code(),
        Some(0),
        "the refused init created an operator key: {}",
        text(&after.stderr)
    );
}
