//! `iof` run the way an operator runs it: the built binary, its settings in the
//! environment, against a real operator API on a local port. Each test has its own server
//! and database.

use iof_server_test_support::database as test_database;

use std::io::{BufRead, Read, Write};
use std::process::{Command, Output};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::Json;
use axum::http::{StatusCode, Uri};
use axum::routing::post;
use iof_server::database::Pool;
use serde_json::{Value, json};

use iof_server_test_support::component::component;
use iof_server_test_support::source;

use iof_server::roles::Role;
use iof_server::{api, database, keys};

/// The time every server in these tests reads, in Unix milliseconds.
const NOW: i64 = 1_764_633_600_000;

struct Server {
    _dir: tempfile::TempDir,
    url: String,
    key: String,
    runtime: tokio::runtime::Runtime,
    pool: Pool,
}

impl Server {
    fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = test_database::database(dir.path());
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let (pool, key, listener) = runtime.block_on(async {
            database::migrate(&path).await.unwrap();
            let pool = database::pool(&path).await.unwrap();
            let mut connection = test_database::fixture(&pool).await;
            let (_, key) = keys::create(
                &mut connection,
                "alice",
                keys::Kind::Operator,
                Some(Role::ProjectAdmin),
                "test",
                0,
            )
            .await
            .unwrap();
            connection.commit().await.unwrap();
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            (pool, key, listener)
        });
        let url = format!("http://{}", listener.local_addr().unwrap());
        let router = api::router(pool.clone(), false, Arc::new(|| NOW), Vec::new());
        runtime.spawn(async move { axum::serve(listener, router).await });
        Self {
            _dir: dir,
            url,
            key,
            runtime,
            pool,
        }
    }

    /// Serves the API anew from a plugin host that trusts `published`'s certificate.
    fn reach(&mut self, published: &source::Source) {
        let mut options = iof_server::plugins::Options::default();
        options.sources.roots = vec![published.root.clone()];
        options.sources.iof_key = None;
        let listener = self
            .runtime
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        self.url = format!("http://{}", listener.local_addr().unwrap());
        let plugins =
            iof_server::plugins::Plugins::new(self.pool.clone(), Arc::new(|| NOW), options);
        let router = api::router_hosting(&plugins);
        self.runtime
            .spawn(async move { axum::serve(listener, router).await });
    }

    /// Runs `iof` with this server and alice's key in its environment.
    fn iof(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_iof"))
            .args(args)
            .env_clear()
            .env("IOF_SERVER", &self.url)
            .env("IOF_KEY", &self.key)
            .output()
            .unwrap()
    }

    /// Runs `iof` and expects exit 0 and nothing on stderr. Returns stdout as JSON, or
    /// `Null` when it is empty.
    fn ok(&self, args: &[&str]) -> Value {
        let output = self.iof(args);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(0), "{args:?}: {stderr}");
        assert_eq!(stderr, "", "{args:?}");
        if output.stdout.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&output.stdout).unwrap()
        }
    }

    /// Runs `iof` with --yes and expects exit 0, and returns what it says it does.
    fn warned(&self, args: &[&str]) -> String {
        let output = self.iof(&[args, &["--yes"]].concat());
        assert_eq!(output.status.code(), Some(0), "{args:?}: {output:?}");
        assert_eq!(output.stdout, b"", "{args:?}");
        stderr(&output)
    }

    /// A device on `firmware` that declares `flags` and reports none of them yet.
    fn declares(&self, id: &str, firmware: &str, flags: &[&str]) {
        let declared: Vec<Value> = flags.iter().map(|flag| json!([flag, false])).collect();
        self.runtime.block_on(async {
            sqlx::query(
                "INSERT INTO devices (id, first_check_in, last_check_in, firmware_version,
                     declared_flags) VALUES ($1, 0, 0, $2, $3)",
            )
            .bind(id)
            .bind(firmware)
            .bind(json!(declared).to_string())
            .execute(&mut *test_database::connection(&self.pool).await)
            .await
            .unwrap();
        });
    }

    /// Simulates a device checking in, which only a connector does.
    fn device(&self, id: &str) {
        self.runtime.block_on(async {
            sqlx::query(
                "INSERT INTO devices (id, first_check_in, last_check_in) VALUES ($1, 0, 0)",
            )
            .bind(id)
            .execute(&mut *test_database::connection(&self.pool).await)
            .await
            .unwrap();
        });
    }

    /// A person who has signed in with the provider's `groups`. Returns their ID.
    fn signed_in(&self, name: &str, groups: &[&str]) -> i64 {
        let identity = iof_server::oidc::Identity {
            subject: format!("sub-{name}"),
            name: name.to_owned(),
            groups: groups.iter().map(|group| (*group).to_owned()).collect(),
        };
        self.runtime.block_on(async {
            iof_server::people::sign_in(
                &self.pool,
                "https://id.example",
                &identity,
                &[],
                NOW,
                i64::MAX,
            )
            .await
            .unwrap()
            .person
        })
    }

    /// The change log's actions and details, oldest first.
    fn log(&self) -> Vec<(String, Value)> {
        self.ok(&["change-log", "show"])["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| {
                (
                    entry["action"].as_str().unwrap().to_owned(),
                    entry["detail"].clone(),
                )
            })
            .collect()
    }

    fn last(&self) -> (String, Value) {
        self.log().pop().unwrap()
    }
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn flag_new_prints_the_created_flag() {
    let server = Server::start();
    let flag = server.ok(&[
        "flag",
        "create",
        "dark-mode",
        "--description",
        "A darker screen",
    ]);
    assert_eq!(
        flag,
        json!({"name": "dark-mode", "description": "A darker screen", "created_at": NOW})
    );
}

#[test]
fn a_flag_is_created_with_field_values_over_its_templates() {
    let server = Server::start();
    for name in ["ticket", "team"] {
        server.ok(&["field", "create", "flag", name]);
    }
    let given = ["--field", "ticket=FW-1", "--field", "team=radio"];
    server.ok(&[["template", "create", "sensor"].as_slice(), &given].concat());
    let flag = server.ok(&["flag", "create", "alone", "--field", "ticket=UI-12"]);
    assert_eq!(flag["fields"], json!({"ticket": "UI-12"}));
    let flag = server.ok(&[
        "flag",
        "create",
        "over",
        "--template",
        "sensor",
        "--field",
        "ticket=FW-2",
        "--no-field",
        "team",
    ]);
    assert_eq!(flag["fields"], json!({"ticket": "FW-2"}));
}

#[test]
fn template_commands_and_a_flag_created_from_a_template() {
    let server = Server::start();
    server.ok(&["group", "create", "beta"]);
    let made = server.ok(&[
        "template",
        "create",
        "radio",
        "--description",
        "Behind a ticket",
        "--firmware-range",
        "2.0.0..",
        "--hardware",
        "B",
        "--owner",
        "key:1",
        "--all-devices",
        "25%",
        "--group",
        "beta=on",
    ]);
    let shown = json!({
        "name": "radio",
        "created_at": NOW,
        "description": "Behind a ticket",
        "limits": {"firmware": [{"min": "2.0.0"}], "hardware": ["B"]},
        "owners": [{"kind": "key", "id": 1, "name": "alice"}],
        "fields": {},
        "settings": {"all_devices": "25%", "groups": {"beta": "on"}},
        "attachments": [],
    });
    assert_eq!(made, shown);
    assert_eq!(server.ok(&["template", "show", "radio"]), shown);
    assert_eq!(
        server.ok(&["template", "list"]),
        json!({"templates": [shown]})
    );

    let flag = server.ok(&["flag", "create", "dark-mode", "--template", "radio"]);
    assert_eq!(flag["template"], "radio");
    assert_eq!(flag["description"], "Behind a ticket");
    assert_eq!(flag["settings"]["all_devices"], "25%");
    assert_eq!(flag["limits"]["hardware"], json!(["B"]));
    let flag = server.ok(&[
        "flag",
        "create",
        "other",
        "--template",
        "radio",
        "--description",
        "Mine",
    ]);
    assert_eq!(flag["description"], "Mine");

    // Limits given with a template narrow its limits (IOF-368, IOF-369, IOF-373).
    let flag = server.ok(&[
        "flag",
        "create",
        "limited",
        "--template",
        "radio",
        "--firmware",
        "1.0.0",
        "--firmware-range",
        "2.1.0..2.4.0",
        "--hardware",
        "A",
        "--hardware",
        "B",
    ]);
    assert_eq!(
        flag["limits"],
        json!({"firmware": [{"min": "2.1.0", "max": "2.4.0"}], "hardware": ["B"]})
    );
    let flag = server.ok(&["flag", "create", "plain", "--firmware", "nightly-7"]);
    assert_eq!(
        flag["limits"],
        json!({"firmware": [{"exact": "nightly-7"}], "hardware": []})
    );
    let output = server.iof(&[
        "flag",
        "create",
        "nowhere",
        "--template",
        "radio",
        "--hardware",
        "C",
    ]);
    assert_ne!(output.status.code(), Some(0));
    assert!(
        stderr(&output).contains("no hardware revision"),
        "{}",
        stderr(&output)
    );

    let twice = ["--group", "beta=on", "--group", "beta=off"];
    let output = server.iof(&[["template", "create", "two"].as_slice(), &twice].concat());
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert!(
        stderr(&output).contains(r#"give the group "beta" once"#),
        "{}",
        stderr(&output)
    );

    let output = server.iof(&["template", "edit", "radio"]);
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    let output = server.iof(&["template", "delete", "radio"]);
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert_eq!(server.ok(&["template", "show", "radio"]), shown);

    let changed = server.ok(&["template", "edit", "radio", "--group", "beta=off"]);
    assert_eq!(changed["settings"]["groups"], json!({"beta": "off"}));
    assert_eq!(changed["description"], "");
    let emptied = server.ok(&["template", "edit", "radio", "--yes"]);
    assert_eq!(emptied["settings"]["groups"], json!({}));
    assert_eq!(
        server.ok(&["template", "delete", "radio", "--yes"]),
        Value::Null
    );
    assert_eq!(server.ok(&["template", "list"]), json!({"templates": []}));
}

#[test]
fn templates_can_be_required_for_every_new_flag() {
    let server = Server::start();
    assert_eq!(
        server.ok(&["template", "requirement"]),
        json!({"required": false})
    );
    let output = server.iof(&["template", "require"]);
    assert_ne!(output.status.code(), Some(0));
    assert!(
        stderr(&output).contains("no flag template"),
        "{}",
        stderr(&output)
    );

    server.ok(&["template", "create", "radio"]);
    assert_eq!(
        server.ok(&["template", "require"]),
        json!({"required": true})
    );
    let output = server.iof(&["flag", "create", "bare"]);
    assert_ne!(output.status.code(), Some(0));
    assert!(
        stderr(&output).contains("requires every new flag"),
        "{}",
        stderr(&output)
    );
    let flag = server.ok(&["flag", "create", "fine", "--template", "radio"]);
    assert_eq!(flag["template"], "radio");

    assert_eq!(
        server.ok(&["template", "unrequire"]),
        json!({"required": false})
    );
    server.ok(&["flag", "create", "bare"]);
}

/// "costarring" and "liquid" share their 32-bit FNV-1a hash.
#[test]
fn flag_new_refuses_a_name_with_a_used_identifier_naming_both() {
    let server = Server::start();
    server.ok(&["flag", "create", "costarring"]);

    let output = server.iof(&["flag", "create", "liquid"]);

    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains(r#"the flags "costarring" and "liquid" have one identifier"#),
        "{}",
        stderr(&output)
    );
}

/// A folder of flag files, one for each of `files`.
fn flag_folder(files: &[&str]) -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    for file in files {
        std::fs::write(folder.path().join(file), "").unwrap();
    }
    folder
}

/// IOF-268: an active flag, one closed each way and an unknown one.
#[test]
fn flag_check_fails_on_unknown_flags_and_warns_of_closed_ones_which_strict_fails_too() {
    let server = Server::start();
    for name in ["active-one", "kept-one", "gone-one"] {
        server.ok(&["flag", "create", name]);
    }
    server.warned(&["flag", "close", "kept-one", "--kept"]);
    server.warned(&["flag", "close", "gone-one", "--dropped"]);
    let known = ["active-one.live", "kept-one.restart", "gone-one.live"];
    let known = flag_folder(&known);
    let path = known.path().to_str().unwrap();
    let gone = "gone-one: closed as dropped: remove its check and delete the behaviour";
    let kept = "kept-one: closed as kept: remove its check and keep the behaviour";
    let warnings = format!("iof: warning: {gone}\niof: warning: {kept}\n");

    let checked = server.iof(&["flag", "check", path]);
    assert_eq!(checked.status.code(), Some(0));
    assert_eq!(stderr(&checked), warnings);
    assert_eq!(
        serde_json::from_slice::<Value>(&checked.stdout).unwrap(),
        json!({"flags": [
            {"name": "active-one", "state": "active"},
            {"name": "gone-one", "state": "dropped"},
            {"name": "kept-one", "state": "kept"},
        ]})
    );
    let strict = server.iof(&["flag", "check", path, "--strict"]);
    assert_eq!(strict.status.code(), Some(1));
    assert_eq!(strict.stdout, b"");
    assert_eq!(
        stderr(&strict),
        format!(
            "iof: {path} declares flags the server does not have or that are closed:\n  \
             {gone}\n  {kept}\n"
        )
    );

    std::fs::write(known.path().join("never-made.live"), "").unwrap();
    let unknown = server.iof(&["flag", "check", path]);
    assert_eq!(unknown.status.code(), Some(1));
    assert_eq!(unknown.stdout, b"");
    assert_eq!(
        stderr(&unknown),
        format!(
            "{warnings}iof: {path} declares flags the server does not have:\n  \
             never-made: unknown to the server\n"
        )
    );

    // Active ones pass strictly, with nothing to say.
    let active = flag_folder(&["active-one.live"]);
    let path = active.path().to_str().unwrap();
    assert_eq!(
        server.ok(&["flag", "check", path, "--strict"]),
        json!({"flags": [{"name": "active-one", "state": "active"}]})
    );
}

#[test]
fn flag_check_does_not_pass_a_folder_the_build_would_not_read() {
    let server = Server::start();
    let empty = flag_folder(&[]);
    let stray = flag_folder(&["good.live", "notes.txt", "1st.live"]);

    for (folder, said) in [
        (empty.path().to_str().unwrap(), "holds no flag file"),
        (
            stray.path().to_str().unwrap(),
            "NAME.live or NAME.restart: 1st.live, notes.txt",
        ),
        ("/no/such/folder", "cannot read the folder of flag files"),
    ] {
        let output = server.iof(&["flag", "check", folder]);
        assert_eq!(output.status.code(), Some(2), "{folder}");
        assert!(stderr(&output).contains(said), "{}", stderr(&output));
    }
}

/// The flags of the project as (name, description, state), and the settings of each.
fn flag_rows(server: &Server) -> Vec<(String, String, String, Value)> {
    server.ok(&["flag", "list"])["flags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|flag| {
            (
                flag["name"].as_str().unwrap().to_owned(),
                flag["description"].as_str().unwrap().to_owned(),
                flag["state"].as_str().unwrap().to_owned(),
                flag["settings"].clone(),
            )
        })
        .collect()
}

/// IOF-374, IOF-375, IOF-376: a new flag, an existing one, a closed one, and an active one
/// the folder no longer declares.
#[test]
fn flag_sync_creates_only_new_flags_off_warns_of_closed_ones_and_lists_undeclared_ones() {
    let server = Server::start();
    for name in ["active-one", "kept-one", "old-one"] {
        server.ok(&["flag", "create", name, "--description", "Made by hand"]);
    }
    server.ok(&["flag", "set", "active-one", "on"]);
    server.warned(&["flag", "close", "kept-one", "--kept"]);
    let folder = flag_folder(&["active-one.live", "kept-one.restart", "bare-one.live"]);
    std::fs::write(
        folder.path().join("new-one.restart"),
        "#\n# Uses the new radio profile.\nconfirm-after-boots 3\n# A second line\n",
    )
    .unwrap();
    let path = folder.path().to_str().unwrap();
    let before = flag_rows(&server);
    let said = "iof: warning: kept-one: closed as kept: remove its check and keep the \
                behaviour\niof: note: old-one: active, and no longer declared: when no \
                firmware declares it, close it as kept or dropped\n";
    let report = |dry_run: bool| {
        json!({
            "dry_run": dry_run,
            "new": [
                {"name": "bare-one", "description": ""},
                {"name": "new-one", "description": "Uses the new radio profile."},
            ],
            "closed": [{"name": "kept-one", "state": "kept"}],
            "undeclared": ["old-one"],
        })
    };

    let dry = server.iof(&["flag", "sync", path, "--dry-run"]);
    assert_eq!(dry.status.code(), Some(0), "{}", stderr(&dry));
    assert_eq!(stderr(&dry), said);
    assert_eq!(
        serde_json::from_slice::<Value>(&dry.stdout).unwrap(),
        report(true)
    );
    assert_eq!(flag_rows(&server), before);

    let synced = server.iof(&["flag", "sync", path]);
    assert_eq!(synced.status.code(), Some(0), "{}", stderr(&synced));
    assert_eq!(stderr(&synced), said);
    assert_eq!(
        serde_json::from_slice::<Value>(&synced.stdout).unwrap(),
        report(false)
    );
    let off = json!({"all_devices": null, "devices": {}, "groups": {}});
    let mut after = before.clone();
    after.push((
        "bare-one".into(),
        String::new(),
        "active".into(),
        off.clone(),
    ));
    after.push((
        "new-one".into(),
        "Uses the new radio profile.".into(),
        "active".into(),
        off,
    ));
    after.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(flag_rows(&server), after);

    // Run again, it has nothing to create.
    let again = server.iof(&["flag", "sync", path]);
    assert_eq!(again.status.code(), Some(0));
    let again: Value = serde_json::from_slice(&again.stdout).unwrap();
    assert_eq!(again["new"], json!([]));
    let checked = server.iof(&["flag", "check", path]);
    assert_eq!(checked.status.code(), Some(0), "{}", stderr(&checked));
}

/// IOF-374: an editor's key, which creates flags and changes only its own, runs it.
#[test]
fn flag_sync_needs_only_an_editor() {
    let server = Server::start();
    let created = server.ok(&["key", "create", "firmware-ci", "editor"]);
    let key = created["key"].as_str().unwrap();
    let folder = flag_folder(&["new-one.live"]);

    let synced = Command::new(env!("CARGO_BIN_EXE_iof"))
        .args(["flag", "sync", folder.path().to_str().unwrap()])
        .env_clear()
        .env("IOF_SERVER", &server.url)
        .env("IOF_KEY", key)
        .output()
        .unwrap();

    assert_eq!(synced.status.code(), Some(0), "{}", stderr(&synced));
    assert_eq!(flag_rows(&server).len(), 1);
}

/// IOF-375.
#[test]
fn flag_sync_starts_from_a_template_and_gives_a_minimum_firmware() {
    let server = Server::start();
    server.ok(&[
        "template",
        "create",
        "radio",
        "--hardware",
        "B",
        "--firmware-range",
        "2.0.0..",
    ]);
    server.ok(&["template", "require"]);
    let folder = flag_folder(&["new-one.live"]);
    let path = folder.path().to_str().unwrap();

    for dry_run in [true, false] {
        let args = [
            &["flag", "sync", path][..],
            if dry_run { &["--dry-run"] } else { &[] },
        ];
        let refused = server.iof(&args.concat());
        assert_eq!(refused.status.code(), Some(1), "{}", stderr(&refused));
        assert_eq!(
            stderr(&refused),
            "iof: the project requires every new flag to be created from a flag template: \
             give one with --template\n"
        );
    }
    assert!(flag_rows(&server).is_empty());

    server.ok(&[
        "flag",
        "sync",
        path,
        "--template",
        "radio",
        "--min-firmware",
        "2.4.0",
    ]);
    let flag = server.ok(&["flag", "show", "new-one"]);
    assert_eq!(flag["template"], "radio");
    assert_eq!(
        flag["limits"],
        json!({"firmware": [{"min": "2.4.0"}], "hardware": ["B"]})
    );

    // Without a template, the minimum firmware is the flag's only limit.
    server.ok(&["template", "unrequire"]);
    let folder = flag_folder(&["other-one.live"]);
    let path = folder.path().to_str().unwrap();
    let synced = server.iof(&["flag", "sync", path, "--min-firmware", "3.0.0"]);
    assert_eq!(synced.status.code(), Some(0), "{}", stderr(&synced));
    let flag = server.ok(&["flag", "show", "other-one"]);
    assert_eq!(
        flag["limits"],
        json!({"firmware": [{"min": "3.0.0"}], "hardware": []})
    );
}

/// IOF-374: nothing is created from a folder with an error, or when any flag is refused.
#[test]
fn flag_sync_creates_nothing_when_anything_is_wrong() {
    let server = Server::start();
    let stray = flag_folder(&["new-one.live", "notes.txt"]);
    let output = server.iof(&["flag", "sync", stray.path().to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("notes.txt"), "{}", stderr(&output));

    // "costarring" and "liquid" share their identifier, so the second is refused.
    let folder = flag_folder(&["costarring.live", "liquid.live", "new-one.live"]);
    let output = server.iof(&["flag", "sync", folder.path().to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert!(flag_rows(&server).is_empty());
}

#[test]
fn closing_and_reopening_say_what_they_do_to_devices_and_need_yes() {
    let server = Server::start();
    server.ok(&["flag", "create", "dark-mode"]);
    server.ok(&["flag", "set", "dark-mode", "on", "--device", "d1"]);
    server.declares("d1", "1.0.0", &["dark-mode"]);
    server.declares("d2", "1.1.0", &["dark-mode"]);
    server.declares("d3", "1.1.0", &["dark-mode"]);
    let declared = "declared by 3 devices, on firmware 1.0.0 (1), 1.1.0 (2)";
    let revert = "firmware without the flag runs the behaviour with no automatic revert, on \
                  devices that reverted it too";
    let returns = "it returns to its settings: all devices not set, device \"d1\" on";
    let moves = [
        (
            vec!["flag", "close", "dark-mode", "--kept"],
            format!(
                "iof: this closes flag \"dark-mode\" as kept\n  turns it on for 2 devices\n  now kept \
                 off by: no setting (2)\n  on \
                 and not yet reported: 1 device\n  {declared}\n  {revert}"
            ),
            ("kept", "active"),
        ),
        (
            vec!["flag", "reopen", "dark-mode"],
            format!(
                "iof: this reopens flag \"dark-mode\"\n  turns it off for 2 devices\n  then kept off by: no setting (2)\n  on and not yet reported: 3 devices\n  {declared}\n  {returns}"
            ),
            ("active", "kept"),
        ),
        (
            vec!["flag", "close", "dark-mode", "--dropped"],
            format!(
                "iof: this closes flag \"dark-mode\" as dropped\n  turns it off for 1 device\n  on and not yet reported: 1 device\n  {declared}"
            ),
            ("dropped", "active"),
        ),
        (
            vec!["flag", "reopen", "dark-mode"],
            format!(
                "iof: this reopens flag \"dark-mode\"\n  turns it on for 1 device\n  {declared}\n  {returns}"
            ),
            ("active", "dropped"),
        ),
    ];
    for (args, says, (to, from)) in moves {
        let before = server.last();
        let refused = server.iof(&args);
        assert_eq!(refused.status.code(), Some(2), "{args:?}");
        assert_eq!(
            stderr(&refused),
            format!("{says}\nrun it again with --yes to do it\n")
        );
        assert_eq!(server.last(), before);

        assert_eq!(server.warned(&args), format!("{says}\n"));
        assert_eq!(
            server.last(),
            (
                "set_state".to_owned(),
                json!({"flag": "dark-mode", "state": to, "from": from, "devices": 3})
            )
        );
    }

    // One outcome, and only one, is given.
    for outcomes in [&[][..], &["--kept", "--dropped"]] {
        let args = [&["flag", "close", "dark-mode", "--yes"], outcomes].concat();
        assert_eq!(server.iof(&args).status.code(), Some(2), "{outcomes:?}");
    }
    server.ok(&["flag", "disable", "dark-mode"]);
    let said = server.warned(&["flag", "close", "dark-mode", "--kept"]);
    let disabled = "\n  it is disabled, so it stays off until it is enabled\n";
    assert!(said.ends_with(disabled), "{said}");
}

#[test]
fn flag_delete_says_to_close_it_and_needs_yes_and_force_for_a_declared_flag() {
    let server = Server::start();
    server.ok(&["flag", "create", "dark-mode"]);
    let says = "deletes flag \"dark-mode\" with its settings, limits and retries, which is for one \
                made by mistake; `iof flag close` finishes with a flag and keeps its record";
    let unconfirmed = server.iof(&["flag", "delete", "dark-mode"]);
    assert_eq!(unconfirmed.status.code(), Some(2));
    assert_eq!(
        stderr(&unconfirmed),
        format!(
            "iof: this {says}\n  no device changes at its next check-in\n  no device has \
             declared it, so its name is free again\nrun it again with --yes to do it\n"
        )
    );
    server.declares("d1", "1.0.0", &["dark-mode"]);

    let unforced = server.iof(&["flag", "delete", "dark-mode", "--yes"]);
    assert_eq!(unforced.status.code(), Some(1));
    assert!(
        stderr(&unforced).contains("1 device still reports declaring the flag \"dark-mode\""),
        "{}",
        stderr(&unforced)
    );
    let said = server.warned(&["flag", "delete", "dark-mode", "--force"]);
    assert_eq!(
        said,
        format!(
            "iof: this {says}\n  no device changes at its next check-in\n  declared by 1 \
             device, on firmware 1.0.0 (1)\n  devices have declared it, so the name \"dark-mode\" \
             is never used again\n"
        )
    );
    assert_eq!(
        server.last(),
        (
            "delete_flag".to_owned(),
            json!({"flag": "dark-mode", "forced": true, "devices": 1})
        )
    );
}

/// Each argument has a value of its own, and the flag it is for meets it by exactly that:
/// the ages are the thresholds, and three of four and one of four devices are on. An
/// argument dropped, or two swapped, changes what is stale.
#[test]
fn flag_stale_sends_each_argument_as_the_criterion_it_names() {
    let server = Server::start();
    for name in ["on-most", "on-few", "made", "gone"] {
        server.ok(&["flag", "create", name]);
    }
    server.warned(&["flag", "close", "made", "--kept"]);
    server.warned(&["flag", "close", "gone", "--dropped"]);
    server.runtime.block_on(async {
        for (name, days) in [("on-most", 4), ("on-few", 4), ("made", 3), ("gone", 1)] {
            sqlx::query("UPDATE flags SET state_since = $1 WHERE name = $2")
                .bind(NOW - days * 24 * 60 * 60 * 1000_i64)
                .bind(name)
                .execute(&mut *test_database::connection(&server.pool).await)
                .await
                .unwrap();
        }
        for device in 1..=4 {
            sqlx::query(
                "INSERT INTO devices (id, first_check_in, last_check_in, firmware_version,
                     declared_flags)
                 VALUES ($1, 0, 0, '1.0.0', '[[\"on-most\", false], [\"on-few\", false]]')",
            )
            .bind(format!("d{device}"))
            .execute(&mut *test_database::connection(&server.pool).await)
            .await
            .unwrap();
        }
        for (device, flag) in [
            ("d1", "on-most"),
            ("d2", "on-most"),
            ("d3", "on-most"),
            ("d1", "on-few"),
        ] {
            sqlx::query(
                "INSERT INTO device_flags (device_id, flag, state) VALUES ($1, $2, 'confirmed')",
            )
            .bind(device)
            .bind(flag)
            .execute(&mut *test_database::connection(&server.pool).await)
            .await
            .unwrap();
        }
    });
    let stale = |report: Value| -> Value {
        report["flags"]
            .as_array()
            .unwrap()
            .iter()
            .map(|flag| {
                (
                    flag["name"].as_str().unwrap().to_owned(),
                    flag["stale"].clone(),
                )
            })
            .collect::<serde_json::Map<_, _>>()
            .into()
    };

    let plain = server.ok(&["flag", "stale"]);
    let defined = server.ok(&[
        "flag",
        "stale",
        "--active-days",
        "4",
        "--kept-days",
        "3",
        "--dropped-days",
        "1",
        "--on-at-least",
        "75",
        "--on-at-most",
        "25",
        "--not-declared-from",
        "2.0.0",
    ]);

    assert_eq!(
        stale(plain),
        json!({"gone": [], "made": [], "on-few": [], "on-most": []})
    );
    assert_eq!(
        stale(defined),
        json!({
            "gone": ["age", "not_declared_from"],
            "made": ["age", "not_declared_from"],
            "on-few": ["age", "on_at_most", "not_declared_from"],
            "on-most": ["age", "on_at_least", "not_declared_from"],
        })
    );
}

#[test]
fn flag_show_and_flag_status_read_one_flag_and_its_devices() {
    let server = Server::start();
    server.ok(&["flag", "create", "dark-mode"]);
    server.ok(&["flag", "create", "night-mode"]);
    server.ok(&["flag", "set", "night-mode", "on"]);

    let shown = server.ok(&["flag", "show", "night-mode"]);
    assert_eq!(shown["name"], "night-mode");
    assert_eq!(shown["settings"]["all_devices"], "on");
    assert_eq!(
        server.ok(&["flag", "status", "night-mode"]),
        json!({
            "on_for": 0,
            "on_trial": 0,
            "confirmed": 0,
            "reverted": {"devices": 0, "reset": 0, "failure": 0, "lost_contact": 0},
            "not_yet_reported": 0,
            "turning_off": 0
        })
    );
}

#[test]
fn flag_delete_with_yes_deletes_the_flag() {
    let server = Server::start();
    server.ok(&["flag", "create", "dark-mode"]);
    server.warned(&["flag", "delete", "dark-mode"]);
    assert_eq!(
        server.last(),
        (
            "delete_flag".to_owned(),
            json!({"flag": "dark-mode", "forced": false, "devices": 0})
        )
    );
}

#[test]
fn flag_limit_replaces_the_limits() {
    let server = Server::start();
    server.ok(&["flag", "create", "dark-mode"]);
    let args = [
        "flag",
        "limit",
        "dark-mode",
        "--firmware",
        "2.0.0-rc1",
        "--firmware-range",
        "2.1.0..2.3.0",
        "--firmware-range",
        "3.0.0..",
        "--firmware-range",
        "..1.0.0",
        "--hardware",
        "B",
    ];
    assert_eq!(server.ok(&args), Value::Null);
    assert_eq!(
        server.last(),
        (
            "set_limits".to_owned(),
            json!({
                "flag": "dark-mode",
                "firmware": [
                    {"exact": "2.0.0-rc1"},
                    {"min": "2.1.0", "max": "2.3.0"},
                    {"min": "3.0.0"},
                    {"max": "1.0.0"},
                ],
                "hardware": ["B"],
            })
        )
    );
}

#[test]
fn flag_limit_with_none_removes_the_limits() {
    let server = Server::start();
    server.ok(&["flag", "create", "dark-mode"]);
    server.ok(&["flag", "limit", "dark-mode"]);
    assert_eq!(
        server.last(),
        (
            "set_limits".to_owned(),
            json!({"flag": "dark-mode", "firmware": [], "hardware": []})
        )
    );
}

#[test]
fn flag_limit_refuses_a_range_without_two_dots_or_ends() {
    let server = Server::start();
    server.ok(&["flag", "create", "dark-mode"]);
    for range in ["2.1.0", ".."] {
        let output = server.iof(&["flag", "limit", "dark-mode", "--firmware-range", range]);
        assert_eq!(output.status.code(), Some(2), "{range}");
        assert_eq!(
            stderr(&output),
            format!("iof: the firmware range \"{range}\" is not MIN..MAX, MIN.. or ..MAX\n")
        );
    }
    assert_eq!(server.last().0, "create_flag");
}

/// IOF-371, IOF-373.
#[test]
fn flag_limit_narrow_narrows_the_flags_chosen_after_a_dry_run() {
    let server = Server::start();
    for flag in ["radio-a", "radio-b", "screen"] {
        server.ok(&["flag", "create", flag]);
    }
    let narrowed = |effect: Option<Value>| {
        let flags: Vec<Value> = ["radio-a", "radio-b"]
            .iter()
            .map(|flag| {
                let mut one = json!({"flag": flag,
                    "before": {"firmware": [], "hardware": []},
                    "after": {"firmware": [{"min": "2.1.0"}], "hardware": []}});
                if let Some(effect) = &effect {
                    one["effect"] = effect.clone();
                }
                one
            })
            .collect();
        flags
    };
    let args = [
        "flag",
        "limit",
        "--narrow",
        "--matching",
        "radio-*",
        "--state",
        "active",
        "--firmware-range",
        "2.1.0..",
    ];
    let none = json!({"turns_on": 0, "turns_off": 0, "reverted": 0, "on_trial": 0,
        "not_yet_reported": 0, "declaring": 0, "versions": [],
        "kept_off_now": [], "kept_off_after": []});
    let preview = server.ok(&[&args[..], &["--dry-run"]].concat());
    assert_eq!(
        preview,
        json!({"devices": 0, "flags": narrowed(Some(none))})
    );
    assert_eq!(server.last().0, "create_flag");

    assert_eq!(server.ok(&args), json!({"flags": narrowed(None)}));
    let (action, detail) = server.last();
    assert_eq!(action, "narrow_limits");
    assert_eq!(detail["flags"], json!(["radio-a", "radio-b"]));

    server.ok(&["flag", "limit", "--narrow", "screen", "--hardware", "B"]);
    assert_eq!(server.last().1["flags"], json!(["screen"]));
}

/// IOF-389, IOF-391.
#[test]
fn flag_set_on_many_flags_sets_the_flags_chosen_after_a_dry_run() {
    let server = Server::start();
    server.ok(&["group", "create", "vip-devices"]);
    for flag in ["radio-a", "radio-b", "screen"] {
        server.ok(&["flag", "create", flag]);
    }
    server.ok(&["flag", "set", "radio-b", "on", "--group", "vip-devices"]);
    let args = [
        "flag",
        "set",
        "--all",
        "--state",
        "active",
        "--group",
        "vip-devices",
        "off",
        "--skip-set",
    ];
    let none = json!({"turns_on": 0, "turns_off": 0, "reverted": 0, "on_trial": 0,
        "not_yet_reported": 0, "declaring": 0, "versions": [],
        "kept_off_now": [], "kept_off_after": []});
    let set = |flag: &str| json!({"flag": flag, "before": "unset", "after": "off"});
    let skipped = json!([{"flag": "radio-b", "setting": "on"}]);
    let preview = server.ok(&[&args[..], &["--dry-run"]].concat());
    let mut flags = json!([set("radio-a"), set("screen")]);
    for flag in flags.as_array_mut().unwrap() {
        flag["effect"] = none.clone();
    }
    assert_eq!(
        preview,
        json!({"devices": 0, "flags": flags, "skipped": skipped})
    );
    assert_eq!(server.last().0, "set_setting");

    assert_eq!(
        server.ok(&args),
        json!({"flags": [set("radio-a"), set("screen")], "skipped": skipped})
    );
    let (action, detail) = server.last();
    assert_eq!(action, "set_settings");
    assert_eq!(detail["flags"], json!(["radio-a", "screen"]));

    // Two names set both; one name alone sets it as before.
    server.ok(&["flag", "set", "radio-a", "screen", "on"]);
    assert_eq!(server.last().1["flags"], json!(["radio-a", "screen"]));
    assert_eq!(server.ok(&["flag", "set", "screen", "off"]), Value::Null);
    assert_eq!(server.last().0, "set_setting");
}

#[test]
fn flag_limit_without_narrow_takes_one_flag_and_no_selector() {
    let server = Server::start();
    server.ok(&["flag", "create", "a"]);
    server.ok(&["flag", "create", "b"]);
    for args in [&["flag", "limit"][..], &["flag", "limit", "a", "b"]] {
        let output = server.iof(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert_eq!(
            stderr(&output),
            "iof: give one flag's name, or --narrow to narrow the limits of many\n"
        );
    }
    let output = server.iof(&["flag", "limit", "a", "--all"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(server.last().0, "create_flag");
}

#[test]
fn flag_set_sets_all_devices_a_group_or_a_device() {
    let server = Server::start();
    server.ok(&["flag", "create", "dark-mode"]);
    server.ok(&["group", "create", "beta"]);
    assert_eq!(server.ok(&["flag", "set", "dark-mode", "on"]), Value::Null);
    server.ok(&["flag", "set", "dark-mode", "off", "--group", "beta"]);
    server.ok(&["flag", "set", "dark-mode", "unset", "--device", "sensor-17"]);
    let log = server.log();
    assert_eq!(
        log[2..],
        [
            (
                "set_setting".to_owned(),
                json!({"flag": "dark-mode", "scope": "all", "value": "on"})
            ),
            (
                "set_setting".to_owned(),
                json!({"flag": "dark-mode", "scope": "group", "group": "beta", "value": "off"})
            ),
            (
                "set_setting".to_owned(),
                json!({"flag": "dark-mode", "scope": "device", "device": "sensor-17", "value": "unset"})
            ),
        ]
    );
}

/// IOF-57, IOF-181, IOF-182: set, raise and lower a percentage, and see who is in.
#[test]
fn flag_set_sets_a_percentage_and_flag_list_shows_how_many_devices_are_in() {
    let server = Server::start();
    server.ok(&["flag", "create", "new_ui"]);
    server.ok(&["group", "create", "beta"]);
    // Their buckets of new_ui are 29 and 66.
    server.device("d1");
    server.device("d6");
    server.ok(&["group", "set", "beta", "d6"]);
    let counted = |value: &str| {
        assert_eq!(server.ok(&["flag", "set", "new_ui", value]), Value::Null);
        server.ok(&["flag", "list", "--counts"])["flags"][0]["rollouts"]["all_devices"].clone()
    };

    assert_eq!(counted("30%"), json!({"in": 1, "devices": 2}));
    assert_eq!(counted("67%"), json!({"in": 2, "devices": 2}));
    assert_eq!(counted("29%"), json!({"in": 0, "devices": 2}));
    server.ok(&["flag", "set", "new_ui", "100%", "--group", "beta"]);
    let flag = server.ok(&["flag", "list", "--counts"])["flags"][0].clone();
    let status = server.ok(&["flag", "status", "new_ui"]);
    assert_eq!(flag["counts"], status);
    assert_eq!(flag["settings"]["groups"], json!({"beta": "100%"}));
    assert_eq!(
        flag["rollouts"]["groups"],
        json!({"beta": {"in": 1, "devices": 1}})
    );
    assert_eq!(
        server.last(),
        (
            "set_setting".to_owned(),
            json!({"flag": "new_ui", "scope": "group", "group": "beta", "value": "100%"})
        )
    );
}

#[test]
fn group_add_remove_and_devices_change_and_list_a_groups_devices() {
    let server = Server::start();
    server.ok(&["group", "create", "beta"]);
    server.device("d1");
    let added = server.ok(&["group", "add", "beta", "d1", "unseen", "d1"]);
    assert_eq!(added, json!({"added": 2, "removed": 0}));
    assert_eq!(
        server.last(),
        (
            "add_group_devices".to_owned(),
            json!({"group": "beta", "devices": ["d1", "unseen"]})
        )
    );
    let listed = server.ok(&[
        "group", "devices", "beta", "--search", "UNS", "--limit", "5",
    ]);
    assert_eq!(
        listed,
        json!({"devices": [{"id": "unseen", "device": null}], "total": 1})
    );
    let listed = server.ok(&["group", "devices", "beta"]);
    assert_eq!(listed["devices"][0]["device"]["id"], "d1");

    let removed = server.ok(&["group", "remove", "beta", "unseen", "never"]);
    assert_eq!(removed, json!({"added": 0, "removed": 1}));
    assert_eq!(
        server.last(),
        (
            "remove_group_devices".to_owned(),
            json!({"group": "beta", "devices": ["unseen"]})
        )
    );
}

#[test]
fn flag_set_refuses_a_percentage_for_one_device() {
    let server = Server::start();
    server.ok(&["flag", "create", "new_ui"]);

    let output = server.iof(&["flag", "set", "new_ui", "5%", "--device", "d1"]);

    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("a percentage is for all devices or a group, not for one device"),
        "{stderr}"
    );
}

#[test]
fn flag_set_refuses_a_value_that_is_no_setting() {
    let server = Server::start();

    for value in ["maybe", "101%", "-1%", "5.5%", "50", "%", "+5%"] {
        let output = server.iof(&["flag", "set", "new_ui", "--", value]);

        assert_eq!(output.status.code(), Some(2), "{value}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("on, off, unset or a percentage from 0% to 100%"),
            "{value}: {stderr}"
        );
    }
}

#[test]
fn flag_set_refuses_a_group_and_a_device_together() {
    let server = Server::start();
    let output = server.iof(&[
        "flag",
        "set",
        "dark-mode",
        "on",
        "--group",
        "beta",
        "--device",
        "sensor-17",
    ]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("'--group <GROUP>' cannot be used with '--device <DEVICE>'"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn flag_disable_and_enable() {
    let server = Server::start();
    server.ok(&["flag", "create", "dark-mode"]);
    server.ok(&["flag", "set", "dark-mode", "on"]);
    assert_eq!(server.ok(&["flag", "disable", "dark-mode"]), Value::Null);
    assert_eq!(
        server.last(),
        ("disable_flag".to_owned(), json!({"flag": "dark-mode"}))
    );
    assert_eq!(
        server.ok(&["flag", "enable", "dark-mode", "--yes"]),
        Value::Null
    );
    assert_eq!(
        server.last(),
        (
            "enable_flag".to_owned(),
            json!({"flag": "dark-mode", "settings_kept": false, "settings_cleared": 1})
        )
    );
}

#[test]
fn flag_freeze_and_unfreeze_say_what_they_do_to_devices() {
    let server = Server::start();
    server.ok(&["flag", "create", "dark-mode"]);
    server.ok(&["flag", "set", "dark-mode", "on", "--device", "d1"]);
    server.declares("d1", "1.0.0", &["dark-mode"]);
    let before = server.last();
    // The device has not been sent it yet, so it has none to keep.
    let preview = server.ok(&["flag", "freeze", "dark-mode", "--dry-run"]);
    assert_eq!(preview["keeps"], 0);
    assert_eq!(preview["effect"]["turns_off"], 1);
    assert_eq!(server.last(), before);

    assert_eq!(
        server.ok(&["flag", "freeze", "dark-mode"]),
        json!({"devices": 0})
    );
    let frozen = (
        "freeze_flag".to_owned(),
        json!({"flag": "dark-mode", "devices": 0}),
    );
    assert_eq!(server.last(), frozen);
    let shown = server.ok(&["flag", "show", "dark-mode"]);
    assert_eq!(shown["frozen"], json!({"by": "alice", "at": NOW}));

    let unfreeze = ["flag", "unfreeze", "dark-mode"];
    let preview = server.ok(&[&unfreeze[..], &["--dry-run"]].concat());
    assert_eq!(preview["effect"]["turns_on"], 1);
    let says = "iof: this unfreezes flag \"dark-mode\"\n  turns it on for 1 device\n  declared \
                by 1 device, on firmware 1.0.0 (1)\n  it returns to its settings: all devices \
                not set, device \"d1\" on";
    let refused = server.iof(&unfreeze);
    assert_eq!(refused.status.code(), Some(2));
    assert_eq!(
        stderr(&refused),
        format!("{says}\nrun it again with --yes to do it\n")
    );
    assert_eq!(server.last(), frozen);

    assert_eq!(server.warned(&unfreeze), format!("{says}\n"));
    assert_eq!(
        server.last(),
        ("unfreeze_flag".to_owned(), json!({"flag": "dark-mode"}))
    );

    server.ok(&["flag", "freeze", "dark-mode"]);
    let said = server.warned(&["flag", "close", "dark-mode", "--dropped"]);
    assert!(
        said.ends_with("\n  it is frozen, and this ends the freeze\n"),
        "{said}"
    );
}

#[test]
fn flag_enable_without_yes_changes_nothing() {
    let server = Server::start();
    server.ok(&["flag", "create", "dark-mode"]);
    server.ok(&["flag", "disable", "dark-mode"]);
    let output = server.iof(&["flag", "enable", "dark-mode"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        stderr(&output),
        "iof: this enables flag \"dark-mode\". By default this clears its settings and ends \
         its freeze, so it stays off until you choose who gets it; if the server has \
         restore_on_enable, both stay and the devices they turn on get it again. A flag \
         closed as kept keeps its settings either way and is on again for every device that \
         declares it; run it again with --yes to do it\n"
    );
    assert_eq!(server.last().0, "disable_flag");
}

#[test]
fn a_dry_run_says_what_each_change_reaches_and_makes_none() {
    let server = Server::start();
    server.ok(&["flag", "create", "dark-mode"]);
    server.ok(&["group", "create", "beta"]);
    server.ok(&["group", "set", "beta", "sensor-17", "sensor-18"]);
    server.device("pump-3");
    let before = (server.ok(&["flag", "list"]), server.last());
    // The one device that has checked in declares nothing, so no change turns it on.
    let none = json!({"turns_on": 0, "turns_off": 0, "reverted": 0, "on_trial": 0,
        "not_yet_reported": 0, "declaring": 0, "versions": [],
        "kept_off_now": [], "kept_off_after": []});
    let all = json!({"reach": "all_devices", "devices": 1, "effect": none});
    let ending = all.clone();
    let mut deleted = ending.clone();
    deleted["name_stays_taken"] = json!(false);
    let group = json!({"reach": "group", "devices": 2, "effect": none});
    let one = json!({"reach": "device", "devices": 1, "effect": none});

    let cases: &[(&[&str], &Value)] = &[
        (&["flag", "set", "dark-mode", "on"], &all),
        (
            &["flag", "set", "dark-mode", "on", "--group", "beta"],
            &group,
        ),
        (
            &["flag", "set", "dark-mode", "off", "--device", "sensor-17"],
            &one,
        ),
        (&["flag", "disable", "dark-mode"], &all),
        (&["flag", "limit", "dark-mode", "--hardware", "A"], &all),
        (
            &["flag", "retry", "dark-mode", "--device", "sensor-17"],
            &json!({"reach": "device", "devices": 0}),
        ),
        // What needs --yes to be done needs none to be previewed.
        (&["flag", "close", "dark-mode", "--kept"], &ending),
        (&["flag", "close", "dark-mode", "--dropped"], &ending),
        (&["flag", "reopen", "dark-mode"], &ending),
        (&["flag", "delete", "dark-mode"], &deleted),
    ];
    for (args, reach) in cases {
        let args = [*args, &["--dry-run"]].concat();
        assert_eq!(&server.ok(&args), *reach, "{args:?}");
    }
    assert_eq!(
        server.ok(&["flag", "set", "dark-mode", "100%", "--dry-run"]),
        json!({"reach": "all_devices", "devices": 1, "picked": {"in": 1, "devices": 1},
            "effect": none})
    );
    assert_eq!(
        server.ok(&["flag", "retry", "dark-mode", "--dry-run"]),
        json!({"reach": "reverted", "devices": 0})
    );
    assert_eq!((server.ok(&["flag", "list"]), server.last()), before);

    server.ok(&["flag", "disable", "dark-mode"]);
    assert_eq!(
        server.ok(&["flag", "enable", "dark-mode", "--dry-run"]),
        all
    );
    assert_eq!(server.last().0, "disable_flag");
}

#[test]
fn a_dry_run_of_a_change_that_would_be_refused_is_refused() {
    let server = Server::start();
    server.ok(&["flag", "create", "dark-mode"]);
    let output = server.iof(&["flag", "enable", "dark-mode", "--dry-run"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stderr(&output),
        "iof: the server refused the request (409): the flag \"dark-mode\" is not disabled\n"
    );
}

/// A file of one flag and one group, on lines of their own.
const FLEET: &str = "{\"version\": 1,
\"flags\": [{\"name\": \"dark-mode\",
  \"settings\": {\"groups\": {\"beta\": \"on\"}}}],
\"groups\": [{\"name\": \"beta\", \"devices\": [\"sensor-17\"]}]}
";

#[test]
fn import_makes_the_file_s_changes_and_its_dry_run_only_prints_them() {
    let server = Server::start();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("fleet.json");
    std::fs::write(&file, FLEET).unwrap();
    let file = file.to_str().unwrap();

    server.declares("sensor-17", "1.0.0", &["dark-mode"]);
    server.declares("sensor-18", "1.1.0", &["dark-mode"]);
    let mut dry = server.ok(&["import", file, "--dry-run"]);
    let counts = dry.as_object_mut().unwrap().remove("counts").unwrap();
    assert_eq!(counts.as_array().unwrap().len(), 1, "{counts}");
    assert_eq!(counts[0]["flag"], "dark-mode");
    let effect = &counts[0]["effect"];
    assert_eq!(
        (&effect["turns_on"], &effect["turns_off"]),
        (&json!(1), &json!(0))
    );
    assert_eq!(server.ok(&["flag", "list"]), json!({"flags": []}));
    assert_eq!(server.log(), []);
    assert_eq!(
        dry["changes"],
        json!([
            {"line": 4, "action": "create_group", "group": "beta"},
            {"line": 4, "action": "set_group_devices", "group": "beta",
             "added": ["sensor-17"], "removed": []},
            {"line": 2, "action": "create_flag", "flag": "dark-mode", "name": "dark-mode",
             "description": ""},
            {"line": 3, "action": "set_setting", "flag": "dark-mode", "scope": "group",
             "group": "beta", "value": "on", "from": "unset"},
        ])
    );

    assert_eq!(server.ok(&["import", file]), dry);
    assert_eq!(server.last().0, "import");
    let flag = server.ok(&["flag", "show", "dark-mode"]);
    assert_eq!(flag["settings"]["groups"], json!({"beta": "on"}));
}

/// What could not be counted is null in an object that is whole, and no failure: the dry run
/// says what it was asked. The changes are printed while the devices are being counted.
#[test]
fn a_dry_run_prints_the_changes_before_the_counts_and_without_them() {
    let nothing = json!({"created": 0, "changed": 0, "unchanged": 0});
    let preview = json!({
        "summary": {"fields": nothing, "groups": nothing, "standing_exclusions": nothing,
                    "templates": nothing, "flags": nothing, "devices": nothing},
        "changes": [{"line": 2, "action": "disable_flag", "flag": "dark-mode"}],
        "warnings": [], "digest": "d1",
    });
    // Counts until it is let go, and then gives up.
    let (give_up, given_up) = tokio::sync::watch::channel(false);
    let asked = Arc::new(std::sync::Mutex::new(String::new()));
    let (answer, query) = (preview.clone(), asked.clone());
    let router = axum::Router::new()
        .route("/v1/import/preview", post(async move || Json(answer)))
        .route(
            "/v1/import/preview/counts",
            post(async move |uri: Uri| {
                *query.lock().unwrap() = uri.query().unwrap_or_default().to_owned();
                given_up.clone().wait_for(|up| *up).await.unwrap();
                let refusal = json!({"error": "no time left"});
                (StatusCode::REQUEST_TIMEOUT, Json(refusal))
            }),
        );
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    runtime.spawn(async move { axum::serve(listener, router).await });
    let mut dry = Command::new(env!("CARGO_BIN_EXE_iof"))
        .args(["import", "-", "--dry-run"])
        .env_clear()
        .env("IOF_SERVER", &url)
        .env("IOF_KEY", "key")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    dry.stdin
        .take()
        .unwrap()
        .write_all(b"{\"version\": 1}")
        .unwrap();
    let mut out = std::io::BufReader::new(dry.stdout.take().unwrap());
    let mut printed = String::new();
    while !printed.contains("\"digest\": \"d1\"") {
        assert!(out.read_line(&mut printed).unwrap() > 0, "{printed}");
    }
    give_up.send(true).unwrap();
    out.read_to_string(&mut printed).unwrap();
    let output = dry.wait_with_output().unwrap();

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        stderr(&output),
        "iof: the devices were not counted: the server refused the request (408): no time left\n"
    );
    let mut whole = preview.clone();
    whole["counts"] = Value::Null;
    assert_eq!(serde_json::from_str::<Value>(&printed).unwrap(), whole);
    assert_eq!(*asked.lock().unwrap(), "expected=d1");
}

#[test]
fn import_refuses_a_file_whole_naming_its_line() {
    let server = Server::start();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("fleet.json");
    std::fs::write(&file, FLEET.replace("{\"beta\"", "{\"bata\"")).unwrap();

    let output = server.iof(&["import", file.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stderr(&output),
        "iof: the server refused the request (400): line 3: no group is named \"bata\", in the \
         project or in the file\n"
    );
    assert_eq!(server.log(), []);

    let missing = server.iof(&["import", "/no/such.json"]);
    assert_eq!(missing.status.code(), Some(2));
    assert!(stderr(&missing).starts_with("iof: cannot read /no/such.json: "));
}

/// `iof export` prints the server's own text, so a file is the same however it is read, and
/// `iof import -` takes it.
#[test]
fn export_prints_a_file_that_import_reads_from_standard_input() {
    let server = Server::start();
    server.ok(&["flag", "create", "dark-mode"]);
    let exported = server.iof(&["export"]);
    assert_eq!(exported.status.code(), Some(0));
    let text = String::from_utf8(exported.stdout).unwrap();
    assert!(text.starts_with("{\n  \"version\": 1,\n"), "{text}");
    assert!(text.ends_with("}\n") && !text.ends_with("\n\n"), "{text}");

    server.warned(&["flag", "delete", "dark-mode"]);
    let mut import = Command::new(env!("CARGO_BIN_EXE_iof"))
        .args(["import", "-"])
        .env_clear()
        .env("IOF_SERVER", &server.url)
        .env("IOF_KEY", &server.key)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    std::io::Write::write_all(&mut import.stdin.take().unwrap(), text.as_bytes()).unwrap();
    assert!(import.wait().unwrap().success());
    assert_eq!(server.iof(&["export"]).stdout, text.as_bytes());
}

#[test]
fn flag_retry_on_every_device_or_one() {
    let server = Server::start();
    server.ok(&["flag", "create", "dark-mode"]);
    assert_eq!(
        server.ok(&["flag", "retry", "dark-mode"]),
        json!({"retried": 0})
    );
    assert_eq!(
        server.last(),
        (
            "retry".to_owned(),
            json!({"flag": "dark-mode", "device": null, "retried": 0})
        )
    );
    server.ok(&["flag", "retry", "dark-mode", "--device", "sensor-17"]);
    assert_eq!(
        server.last(),
        (
            "retry".to_owned(),
            json!({"flag": "dark-mode", "device": "sensor-17", "retried": 0})
        )
    );
}

#[test]
fn group_new_and_set() {
    let server = Server::start();
    assert_eq!(
        server.ok(&["group", "create", "beta"]),
        json!({"name": "beta", "created_at": NOW})
    );
    assert_eq!(
        server.ok(&["group", "set", "beta", "sensor-17", "sensor-18"]),
        Value::Null
    );
    assert_eq!(
        server.last(),
        (
            "set_group_devices".to_owned(),
            json!({"group": "beta", "devices": ["sensor-17", "sensor-18"]})
        )
    );
    server.ok(&["group", "set", "beta"]);
    assert_eq!(
        server.last(),
        (
            "set_group_devices".to_owned(),
            json!({"group": "beta", "devices": []})
        )
    );
}

#[test]
fn device_list_show_report_and_remove() {
    let server = Server::start();
    server.device("sensor-17");
    let listed = server.ok(&["device", "list"]);
    assert_eq!(listed["devices"].as_array().unwrap().len(), 1);
    assert_eq!(listed["devices"][0]["id"], "sensor-17");
    let shown = server.ok(&["device", "show", "sensor-17"]);
    assert_eq!(shown["id"], "sensor-17");
    assert_eq!(shown["full_report_requested"], false);

    assert_eq!(server.ok(&["device", "report", "sensor-17"]), Value::Null);
    assert_eq!(
        server.ok(&["device", "show", "sensor-17"])["full_report_requested"],
        true
    );

    assert_eq!(
        server.ok(&["device", "delete", "sensor-17", "--yes"]),
        Value::Null
    );
    assert_eq!(server.ok(&["device", "list"]), json!({"devices": []}));
}

#[test]
fn device_remove_without_yes_changes_nothing() {
    let server = Server::start();
    server.device("sensor-17");
    let output = server.iof(&["device", "delete", "sensor-17"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        stderr(&output),
        "iof: this removes device \"sensor-17\" with its settings and group membership; \
         run it again with --yes to do it\n"
    );
    assert_eq!(
        server.ok(&["device", "show", "sensor-17"])["id"],
        "sensor-17"
    );
}

#[test]
fn key_new_prints_the_key_once_and_revoke_refuses_it() {
    let server = Server::start();
    let created = server.ok(&["key", "create", "bob", "editor"]);
    assert_eq!(created["name"], "bob");
    assert_eq!(created["kind"], "operator");
    assert_eq!(created["role"], "editor");
    let id = created["id"].as_i64().unwrap().to_string();
    let key = created["key"].as_str().unwrap();

    let as_bob = Command::new(env!("CARGO_BIN_EXE_iof"))
        .args(["device", "list"])
        .env_clear()
        .env("IOF_SERVER", &server.url)
        .env("IOF_KEY", key)
        .output()
        .unwrap();
    assert_eq!(as_bob.status.code(), Some(0), "{}", stderr(&as_bob));

    let output = server.iof(&["key", "revoke", &id]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        stderr(&output),
        format!(
            "iof: this revokes key {id}, after which it is refused; run it again with --yes to do it\n"
        )
    );
    assert_eq!(server.ok(&["key", "revoke", &id, "--yes"]), Value::Null);
    assert_eq!(
        server.last(),
        (
            "revoke_key".to_owned(),
            json!({"id": created["id"], "name": "bob"})
        )
    );

    let connector = server.ok(&["key", "create", "bridge", "connector"]);
    assert_eq!(connector["kind"], "connector");
    assert_eq!(connector["role"], Value::Null);
}

/// IOF-161: a key is made with each role of a project, and `key set` gives it another.
#[test]
fn key_create_gives_each_role_and_set_changes_it() {
    let server = Server::start();

    for (given, role) in [
        ("viewer", "viewer"),
        ("editor", "editor"),
        ("project-admin", "project_admin"),
    ] {
        let created = server.ok(&["key", "create", &format!("key-{given}"), given]);
        assert_eq!(
            (created["kind"].clone(), created["role"].clone()),
            (json!("operator"), json!(role)),
            "{given}"
        );
    }
    let id = server.ok(&["key", "create", "bob", "viewer"])["id"]
        .as_i64()
        .unwrap();
    for (given, role) in [
        ("project-admin", "project_admin"),
        ("editor", "editor"),
        ("viewer", "viewer"),
    ] {
        assert_eq!(
            server.ok(&["key", "set", &id.to_string(), given]),
            Value::Null
        );
        assert_eq!(
            server.last(),
            (
                "set_key_access".to_owned(),
                json!({"id": id, "name": "bob", "role": role})
            )
        );
        let listed = server.ok(&["key", "list"]);
        let bob = listed["keys"]
            .as_array()
            .unwrap()
            .iter()
            .find(|key| key["id"] == id)
            .unwrap()
            .clone();
        assert_eq!(bob["role"], role, "{given}");
    }
}

#[test]
fn flag_list_and_group_list_print_what_the_server_holds() {
    let server = Server::start();
    server.ok(&["flag", "create", "dark-mode"]);
    server.ok(&["group", "create", "beta"]);
    server.ok(&["group", "set", "beta", "sensor-17"]);
    server.ok(&["flag", "set", "dark-mode", "on", "--group", "beta"]);

    assert_eq!(
        server.ok(&["flag", "list"]),
        json!({"flags": [{
            "name": "dark-mode",
            "description": "",
            "created_at": NOW,
            "disabled": null,
            "frozen": null,
            "limits": {"firmware": [], "hardware": []},
            "settings": {"all_devices": null, "groups": {"beta": "on"}, "devices": {}},
            "owners": [{"kind": "key", "id": 1, "name": "alice"}],
            "owned": true,
            "state": "active",
            "state_since": NOW,
            "last_change": {
                "id": 4,
                "at": NOW,
                "by": "alice",
                "by_kind": "key",
                "by_id": 1,
                "action": "set_setting",
                "detail": {"flag": "dark-mode", "scope": "group", "group": "beta", "value": "on"},
            },
        }]})
    );
    assert_eq!(
        server.ok(&["group", "list"]),
        json!({"groups": [{"name": "beta", "created_at": NOW, "devices": ["sensor-17"]}]})
    );
}

#[test]
fn person_list_and_set_change_a_persons_access() {
    let server = Server::start();
    let id = server.runtime.block_on(async {
        let identity = iof_server::oidc::Identity {
            subject: "sub-ann".to_owned(),
            name: "Ann".to_owned(),
            groups: vec![],
        };
        iof_server::people::sign_in(
            &server.pool,
            "https://id.example",
            &identity,
            &[],
            NOW,
            i64::MAX,
        )
        .await
        .unwrap()
        .person
    });

    for (given, role) in [
        ("viewer", "viewer"),
        ("project-admin", "project_admin"),
        ("editor", "editor"),
    ] {
        assert_eq!(
            server.ok(&["person", "set", &id.to_string(), given]),
            Value::Null
        );
        assert_eq!(
            server.last(),
            (
                "set_person_access".to_owned(),
                json!({"id": id, "name": "Ann", "role": role})
            )
        );
    }

    assert_eq!(
        server.ok(&["person", "list"]),
        json!({"people": [{
            "id": id,
            "issuer": "https://id.example",
            "subject": "sub-ann",
            "name": "Ann",
            "role": "editor",
            "access_from": "iof",
            "first_sign_in": NOW,
            "last_sign_in": NOW,
        }]})
    );
}

/// No key or person is limited to groups or to its own flags: those flags are gone.
#[test]
fn a_limit_to_groups_or_owned_flags_is_a_usage_mistake() {
    let server = Server::start();

    for args in [
        &["key", "create", "bridge", "connector", "--group", "lab"][..],
        &["key", "create", "bob", "editor", "--own-flags"],
        &["key", "create", "bob", "operator"],
        &["key", "set", "1", "admin"],
    ] {
        let output = server.iof(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
    }
    assert_eq!(
        server.ok(&["key", "list"])["keys"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn a_refusal_says_what_the_call_needed_with_exit_1() {
    let server = Server::start();
    let viewer = server.ok(&["key", "create", "vera", "viewer"]);

    let output = Command::new(env!("CARGO_BIN_EXE_iof"))
        .args(["flag", "create", "dark-mode"])
        .env_clear()
        .env("IOF_SERVER", &server.url)
        .env("IOF_KEY", viewer["key"].as_str().unwrap())
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stderr(&output),
        "iof: the server refused the request (403): this needs the permission flags.create, and the key \"vera\" is a viewer\n"
    );
}

#[test]
fn api_show_prints_the_openapi_document() {
    let server = Server::start();
    let document = server.ok(&["api", "show"]);
    assert_eq!(
        document,
        serde_json::from_str::<Value>(api::OPENAPI).unwrap()
    );
}

#[test]
fn a_name_is_sent_as_one_path_segment() {
    let server = Server::start();
    server.ok(&["flag", "create", "a/b ?#"]);
    server.ok(&["flag", "disable", "a/b ?#"]);
    assert_eq!(
        server.last(),
        ("disable_flag".to_owned(), json!({"flag": "a/b ?#"}))
    );
}

/// A URL drops a path segment of `.`, climbs out of `..`, and strips a tab, line feed or
/// carriage return, so the call would reach another name or route. `iof` refuses such a
/// name before it calls anything.
#[test]
fn a_dot_name_cannot_run_and_reaches_no_other_route() {
    let server = Server::start();
    server.ok(&["flag", "create", "disable"]);
    server.ok(&["flag", "disable", "disable"]);
    server.ok(&["flag", "create", "dark-mode"]);
    server.ok(&["flag", "disable", "dark-mode"]);
    server.ok(&["flag", "create", ".."]);
    server.ok(&["flag", "create", "."]);
    // A URL drops a tab, line feed or carriage return, so these names become dots, or another
    // flag's name, in it.
    server.ok(&["flag", "create", ".\t."]);
    server.ok(&["flag", "create", "..\n"]);
    server.ok(&["flag", "create", "\r."]);
    server.ok(&["flag", "create", "dark\t-mode"]);
    server.device("d1");
    let before = server.log();
    for args in [
        &["flag", "enable", "..", "--yes"][..],
        &["flag", "disable", "."],
        &["device", "show", ".."],
        &["device", "show", "."],
        &["flag", "enable", ".\t.", "--yes"],
        &["flag", "set", ".\t.", "on"],
        &["flag", "disable", "..\n"],
        &["flag", "disable", "\r."],
        &["device", "show", "\t."],
        &["flag", "enable", "dark\t-mode", "--yes"],
    ] {
        let output = server.iof(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert_eq!(output.stdout, b"", "{args:?}");
        let name = args[2];
        assert_eq!(
            stderr(&output),
            format!("iof: the name {name:?} cannot be sent in a URL path\n"),
            "{args:?}"
        );
    }
    assert_eq!(server.log(), before);
}

#[test]
fn a_refusal_prints_the_servers_reason_and_exits_1() {
    let server = Server::start();
    let output = server.iof(&["flag", "disable", "missing"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stdout, b"");
    assert_eq!(
        stderr(&output),
        "iof: the server refused the request (404): no flag is named \"missing\"\n"
    );
}

#[test]
fn a_wrong_key_is_refused_with_exit_1() {
    let server = Server::start();
    let output = Command::new(env!("CARGO_BIN_EXE_iof"))
        .args(["device", "list"])
        .env_clear()
        .env("IOF_SERVER", &server.url)
        .env("IOF_KEY", "not-a-key")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).starts_with("iof: the server refused the request (401): "),
        "{}",
        stderr(&output)
    );
}

#[test]
fn the_server_can_come_from_a_flag() {
    let server = Server::start();
    let output = Command::new(env!("CARGO_BIN_EXE_iof"))
        .args(["--server", &server.url, "device", "list"])
        .env_clear()
        .env("IOF_KEY", &server.key)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(output.stdout, b"{\n  \"devices\": []\n}\n");
}

#[test]
fn without_a_server_or_a_key_it_cannot_run() {
    let iof = |env: &[(&str, &str)]| {
        Command::new(env!("CARGO_BIN_EXE_iof"))
            .args(["device", "list"])
            .env_clear()
            .envs(env.iter().copied())
            .output()
            .unwrap()
    };
    let output = iof(&[("IOF_KEY", "k")]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        stderr(&output),
        "iof: no server: set IOF_SERVER or pass --server\n"
    );

    let output = iof(&[("IOF_SERVER", "http://127.0.0.1:1")]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(stderr(&output), "iof: no operator key: set IOF_KEY\n");

    let output = iof(&[("IOF_SERVER", "ftp://example.net"), ("IOF_KEY", "k")]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        stderr(&output),
        "iof: the server URL \"ftp://example.net\" is not an http or https URL\n"
    );
}

#[test]
fn a_usage_mistake_exits_2() {
    let output = Command::new(env!("CARGO_BIN_EXE_iof"))
        .args(["flag", "sett"])
        .env_clear()
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("tip: some similar subcommands exist: 'status', 'set'"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn key_revoke_with_a_non_numeric_id_is_a_usage_mistake() {
    let server = Server::start();
    let before = server.log();
    let output = server.iof(&["key", "revoke", "abc", "--yes"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("invalid value 'abc' for '<ID>'"),
        "{}",
        stderr(&output)
    );
    assert_eq!(server.log(), before);
}

#[test]
fn team_edit_keeps_the_provider_link_unless_told_otherwise() {
    let server = Server::start();
    server.ok(&["team", "create", "radio", "--provider-group", "radio-devs"]);
    let ann = server.signed_in("Ann", &["radio-devs"]);
    let listed = |name: &str, provider_group: Value, members: Value| {
        json!({"teams": [{
            "id": 1, "name": name, "provider_group": provider_group, "members": members,
        }]})
    };
    let from_provider = json!([
        {"kind": "person", "id": ann, "name": "Ann", "by_hand": false, "from_provider": true}
    ]);

    server.ok(&["team", "edit", "1", "modem"]);
    assert_eq!(
        server.ok(&["team", "list"]),
        listed("modem", json!("radio-devs"), from_provider)
    );
    assert_eq!(
        server.last(),
        (
            "edit_team".to_owned(),
            json!({"id": 1, "name": "modem", "provider_group": "radio-devs"})
        )
    );

    server.ok(&["team", "edit", "1", "modem", "--no-provider-group"]);
    assert_eq!(
        server.ok(&["team", "list"]),
        listed("modem", Value::Null, json!([]))
    );

    server.ok(&[
        "team",
        "edit",
        "1",
        "modem",
        "--provider-group",
        "modem-devs",
    ]);
    assert_eq!(
        server.ok(&["team", "list"]),
        listed("modem", json!("modem-devs"), json!([]))
    );

    let both = server.iof(&[
        "team",
        "edit",
        "1",
        "modem",
        "--provider-group",
        "a",
        "--no-provider-group",
    ]);
    assert_eq!(both.status.code(), Some(2));
}

#[test]
fn a_person_is_a_team_member_and_a_flag_owner() {
    let server = Server::start();
    server.ok(&["flag", "create", "dark-mode"]);
    server.ok(&["team", "create", "radio"]);
    let ann = server.signed_in("Ann", &[]);

    server.ok(&["team", "set", "1", "--person", &ann.to_string()]);
    assert_eq!(
        server.ok(&["team", "list"])["teams"][0]["members"],
        json!([
            {"kind": "person", "id": ann, "name": "Ann", "by_hand": true, "from_provider": false}
        ])
    );
    server.ok(&["flag", "own", "dark-mode", "person", &ann.to_string()]);
    assert_eq!(
        server.ok(&["flag", "list"])["flags"][0]["owners"],
        json!([
            {"kind": "key", "id": 1, "name": "alice"},
            {"kind": "person", "id": ann, "name": "Ann"},
        ])
    );
}

#[test]
fn team_commands_and_flag_ownership() {
    let server = Server::start();
    server.ok(&["flag", "create", "dark-mode"]);
    let team = server.ok(&["team", "create", "radio", "--provider-group", "radio-devs"]);
    assert_eq!(
        team,
        json!({"id": 1, "name": "radio", "provider_group": "radio-devs", "members": []})
    );
    assert_eq!(
        server.ok(&["team", "edit", "1", "modem", "--no-provider-group"]),
        Value::Null
    );
    assert_eq!(server.ok(&["team", "set", "1", "--key", "1"]), Value::Null);
    assert_eq!(
        server.ok(&["team", "list"]),
        json!({"teams": [{
            "id": 1,
            "name": "modem",
            "provider_group": null,
            "members": [
                {"kind": "key", "id": 1, "name": "alice", "by_hand": true, "from_provider": false}
            ],
        }]})
    );

    assert_eq!(
        server.ok(&["flag", "own", "dark-mode", "team", "1"]),
        Value::Null
    );
    assert_eq!(
        server.ok(&["flag", "disown", "dark-mode", "key", "1"]),
        Value::Null
    );
    assert_eq!(
        server.ok(&["flag", "list"])["flags"][0]["owners"],
        json!([{"kind": "team", "id": 1, "name": "modem"}])
    );

    let output = server.iof(&["team", "delete", "1"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        stderr(&output),
        "iof: this removes team 1 with its members and its ownership of flags; run it again with --yes to do it\n"
    );
    let output = server.iof(&["team", "delete", "1", "--yes"]);
    assert_eq!(output.status.code(), Some(1));

    server.ok(&["flag", "own", "dark-mode", "key", "1"]);
    assert_eq!(server.ok(&["team", "delete", "1", "--yes"]), Value::Null);
    assert_eq!(server.ok(&["team", "list"]), json!({"teams": []}));
}

// Projects: IOF-194. See design/projects.md.

impl Server {
    /// A new system admin key.
    fn system_admin(&self) -> String {
        self.runtime.block_on(async {
            let mut connection = test_database::fixture(&self.pool).await;
            let (_, token) = keys::create_system_admin(&mut connection, "root", "test", 0)
                .await
                .unwrap();
            connection.commit().await.unwrap();
            token
        })
    }

    /// Runs `iof` with `key` and, when given, `IOF_PROJECT`.
    fn as_key(&self, key: &str, project: Option<&str>, args: &[&str]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_iof"));
        command
            .args(args)
            .env_clear()
            .env("IOF_SERVER", &self.url)
            .env("IOF_KEY", key);
        if let Some(project) = project {
            command.env("IOF_PROJECT", project);
        }
        command.output().unwrap()
    }
}

/// The JSON a successful run printed, or `Null` when it printed nothing.
fn answer(output: Output) -> Value {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    serde_json::from_slice(&output.stdout).unwrap_or(Value::Null)
}

#[test]
fn the_option_and_the_environment_choose_the_project() {
    let server = Server::start();
    let root = server.system_admin();
    let root = |project, args: &[&str]| answer(server.as_key(&root, project, args));
    server.ok(&["flag", "create", "new_ui"]);

    let created = root(None, &["project", "create", "lab"]);
    root(None, &["flag", "create", "new_ui", "--project", "lab"]);
    root(Some("lab"), &["flag", "disable", "new_ui"]);

    assert_eq!(created, json!({"name": "lab", "created_at": NOW}));
    let lab = root(Some("lab"), &["flag", "list"]);
    assert!(lab["flags"][0]["disabled"].is_object());
    // The option wins over the environment, and an empty variable names no project.
    for args in [
        (Some("lab"), vec!["flag", "list", "--project", "default"]),
        (Some(""), vec!["flag", "list"]),
        (None, vec!["flag", "list"]),
    ] {
        let default = root(args.0, &args.1);
        assert_eq!(default["flags"][0]["disabled"], Value::Null, "{args:?}");
    }
    let projects = root(None, &["project", "list"]);
    assert_eq!(projects["projects"][1]["name"], "lab");
}

#[test]
fn a_system_admin_renames_a_project_from_the_command_line() {
    let server = Server::start();
    let key = server.system_admin();
    let root = |project, args: &[&str]| answer(server.as_key(&key, project, args));
    root(None, &["project", "create", "demo"]);
    root(None, &["flag", "create", "new_ui", "--project", "demo"]);

    let renamed = root(None, &["project", "rename", "demo", "prod"]);

    assert_eq!(renamed, json!({"name": "prod", "created_at": NOW}));
    let prod = root(Some("prod"), &["flag", "list"]);
    assert_eq!(prod["flags"][0]["name"], "new_ui");
    // The default project is renamed too, and the list says it is the default.
    let main = root(None, &["project", "rename", "default", "main"]);
    assert_eq!(
        main,
        json!({"name": "main", "created_at": 0, "default": true})
    );
    let listed = root(None, &["project", "list"]);
    assert_eq!(listed["projects"][0], main);
}

#[test]
fn a_key_of_one_project_is_refused_another_with_exit_1() {
    let server = Server::start();
    let root = server.system_admin();
    answer(server.as_key(&root, None, &["project", "create", "lab"]));

    for args in [
        vec!["flag", "list", "--project", "lab"],
        vec!["flag", "create", "sneaky", "--project", "lab"],
        vec!["project", "create", "mine"],
        vec!["project", "rename", "lab", "mine"],
        vec!["install-log", "show"],
        vec!["system-admin", "add", "1"],
    ] {
        let output = server.iof(&args);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{args:?}: {stderr}");
        assert!(stderr.contains("(403): this needs"), "{args:?}: {stderr}");
        assert!(output.stdout.is_empty(), "{args:?}");
    }
}

#[test]
fn system_admins_and_the_install_log_are_managed_from_the_command_line() {
    let server = Server::start();
    let root = server.system_admin();
    let ann = server.signed_in("Ann", &[]).to_string();
    let run = |args: &[&str]| answer(server.as_key(&root, None, args));

    run(&["system-admin", "add", &ann]);
    let listed = run(&["person", "list"]);
    let refused = server.as_key(&root, None, &["system-admin", "remove", &ann]);
    run(&["system-admin", "remove", &ann, "--yes"]);

    assert_eq!(
        (
            listed["people"][0]["system_admin"].clone(),
            listed["people"][0]["role"].clone()
        ),
        (json!(true), json!("project_admin"))
    );
    assert_eq!(refused.status.code(), Some(2));
    assert_eq!(
        String::from_utf8_lossy(&refused.stderr),
        format!(
            "iof: this stops person {ann} being a system admin; run it again with --yes to do it\n"
        )
    );
    let actions: Vec<Value> = run(&["install-log", "show"])["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["action"].clone())
        .collect();
    assert_eq!(actions, ["set_system_admin", "set_system_admin"]);
    for old in [
        &["install-admin", "add", ann.as_str()][..],
        &["key", "create", "old", "install-admin"],
        &["key", "create", "ops", "system-admin"],
    ] {
        let output = server.as_key(&root, None, old);
        assert_eq!(output.status.code(), Some(2), "{old:?}");
    }
}

#[test]
fn webhook_commands_register_change_list_and_remove_an_endpoint() {
    let server = Server::start();

    let made = server.ok(&[
        "webhook",
        "create",
        "https://hooks.example/a",
        "flag.disabled",
    ]);
    server.ok(&[
        "webhook",
        "edit",
        "1",
        "https://hooks.example/b",
        "flag.created",
        "flag.disabled",
    ]);
    server.ok(&["flag", "create", "dark-mode"]);

    assert!(made["secret"].as_str().unwrap().starts_with("whsec_"));
    assert_eq!(
        server.ok(&["webhook", "list"]),
        json!({"webhooks": [{
            "id": 1,
            "url": "https://hooks.example/b",
            "events": ["flag.created", "flag.disabled"],
            "created_at": NOW,
        }]})
    );
    let deliveries = server.ok(&["delivery", "list", "1"]);
    assert_eq!(deliveries["deliveries"][0]["type"], "flag.created");
    assert_eq!(deliveries["deliveries"][0]["state"], "pending");

    let kept = server.iof(&["webhook", "delete", "1"]);
    assert_eq!(kept.status.code(), Some(2));
    assert_eq!(
        stderr(&kept),
        "iof: this removes webhook 1 with its secret and its deliveries; run it again with \
         --yes to do it\n"
    );
    assert_eq!(server.ok(&["webhook", "delete", "1", "--yes"]), Value::Null);
    assert_eq!(server.ok(&["webhook", "list"]), json!({"webhooks": []}));
}

#[test]
fn a_webhook_the_server_refuses_exits_1_with_its_reason() {
    let server = Server::start();

    let refused = server.iof(&[
        "webhook",
        "create",
        "http://hooks.example/a",
        "flag.disabled",
    ]);

    assert_eq!(refused.status.code(), Some(1));
    assert!(
        stderr(&refused).contains("this server takes only https endpoints"),
        "{}",
        stderr(&refused)
    );
}

#[test]
fn delivery_list_shows_what_was_delivered_and_what_failed() {
    let server = Server::start();
    server.runtime.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let receiver = format!("http://{}", listener.local_addr().unwrap());
        let routes = axum::Router::new().route("/up", axum::routing::post(|| async {}));
        tokio::spawn(async move { axum::serve(listener, routes).await });
        let mut connection = test_database::fixture(&server.pool).await;
        // The receiver is local, so it is http: registered as a server that allows it would.
        for path in ["up", "gone"] {
            iof_server::webhooks::create(
                &mut connection,
                "default",
                &format!("{receiver}/{path}"),
                &["flag.created".to_owned()],
                iof_server::webhooks::Registration { allow_http: true },
                NOW,
            )
            .await
            .unwrap();
        }
        connection.commit().await.unwrap();
    });
    server.ok(&["flag", "create", "dark-mode"]);
    server.runtime.block_on(async {
        let settings = iof_server::config::Webhooks {
            timeout: std::time::Duration::from_secs(60),
            attempts: 1,
            first_retry: std::time::Duration::from_secs(1),
            keep: std::time::Duration::from_secs(3600),
            allow_http: true,
        };
        let dispatcher = iof_server::webhooks::delivery::Dispatcher::new(
            server.pool.clone(),
            settings,
            Arc::new(|| NOW),
        )
        .unwrap();
        Arc::new(dispatcher).deliver_due().await;
    });

    let delivered = server.ok(&["delivery", "list", "1"]);
    let failed = server.ok(&["delivery", "list", "2"]);

    let shown = |listed: &Value| {
        let delivery = &listed["deliveries"][0];
        (
            delivery["state"].clone(),
            delivery["attempts"].clone(),
            delivery["response_status"].clone(),
        )
    };
    assert_eq!(
        shown(&delivered),
        (json!("delivered"), json!(1), json!(200))
    );
    assert_eq!(shown(&failed), (json!("failed"), json!(1), json!(404)));
}

#[test]
fn decision_hook_commands_register_change_list_and_remove_a_hook() {
    let server = Server::start();

    let made = server.ok(&[
        "decision-hook",
        "create",
        "https://decide.example/a",
        "2000",
        "deny",
    ]);
    server.ok(&[
        "decision-hook",
        "edit",
        "1",
        "https://decide.example/b",
        "500",
        "allow",
    ]);

    assert!(made["secret"].as_str().unwrap().starts_with("whsec_"));
    assert_eq!(
        server.ok(&["decision-hook", "list"]),
        json!({"hooks": [{
            "id": 1,
            "url": "https://decide.example/b",
            "timeout_ms": 500,
            "on_no_answer": "allow",
            "created_at": NOW,
        }], "plugins": []})
    );
    let kept = server.iof(&["decision-hook", "delete", "1"]);
    assert_eq!(kept.status.code(), Some(2));
    assert_eq!(
        stderr(&kept),
        "iof: this removes decision hook 1, so no change is put to it again; run it again \
         with --yes to do it\n"
    );
    assert_eq!(
        server.ok(&["decision-hook", "delete", "1", "--yes"]),
        Value::Null
    );
    assert_eq!(
        server.ok(&["decision-hook", "list"]),
        json!({"hooks": [], "plugins": []})
    );
}

#[test]
fn a_change_a_hook_does_not_let_through_exits_1_with_its_reason() {
    let server = Server::start();
    server.ok(&["flag", "create", "dark-mode"]);
    // Nothing listens on port 1.
    server.ok(&[
        "decision-hook",
        "create",
        "https://127.0.0.1:1/decide",
        "5000",
        "deny",
    ]);

    let refused = server.iof(&["flag", "set", "dark-mode", "on"]);
    server.ok(&["flag", "set", "dark-mode", "off"]);
    server.ok(&["flag", "disable", "dark-mode"]);

    assert_eq!(refused.status.code(), Some(1));
    let said = stderr(&refused);
    assert!(
        said.contains(
            "the decision hook 1 (https://127.0.0.1:1) gave no decision (cannot reach it"
        ),
        "{said}"
    );
}

#[test]
fn field_commands_define_set_match_show_and_remove() {
    let server = Server::start();
    server.ok(&["flag", "create", "dark-mode"]);
    server.device("pump-3");
    server.ok(&["group", "create", "north"]);

    assert_eq!(
        server.ok(&["field", "create", "device", "site"]),
        json!({"on": "device", "name": "site"})
    );
    server.ok(&["field", "create", "flag", "ticket"]);
    assert_eq!(
        server.ok(&["field", "list"]),
        json!({"device": ["site"], "flag": ["ticket"]})
    );
    assert_eq!(
        server.ok(&["device", "fields", "pump-3", "site=oslo"]),
        Value::Null
    );
    // A value may hold the sign that ends the name.
    server.ok(&["flag", "fields", "dark-mode", "ticket=a=b"]);
    server.ok(&["group", "match", "north", "site=oslo"]);

    assert_eq!(
        server.ok(&["device", "show", "pump-3"])["fields"],
        json!({"site": "oslo"})
    );
    assert_eq!(
        server.ok(&["flag", "list"])["flags"][0]["fields"],
        json!({"ticket": "a=b"})
    );
    assert_eq!(
        server.ok(&["group", "list"])["groups"][0],
        json!({"name": "north", "created_at": NOW, "devices": ["pump-3"],
               "match": {"site": "oslo"}})
    );

    server.ok(&["group", "match", "north", "--yes"]);
    server.ok(&["device", "fields", "pump-3", "--yes"]);
    assert_eq!(
        server.last(),
        (
            "set_device_fields".to_owned(),
            json!({"device": "pump-3", "fields": {}})
        )
    );
    server.ok(&["field", "delete", "flag", "ticket", "--yes"]);
    assert_eq!(server.last().0, "delete_field");
}

#[test]
fn a_field_command_that_does_not_fit_changes_nothing() {
    let server = Server::start();
    server.device("pump-3");
    server.ok(&["field", "create", "device", "site"]);

    for (args, why) in [
        (
            &["field", "delete", "device", "site"][..],
            "iof: this removes the device field \"site\" and its value on every device; \
             run it again with --yes to do it\n",
        ),
        // No value reads like asking what is there, so it removes nothing unconfirmed.
        (
            &["device", "fields", "pump-3"][..],
            "iof: this removes every field value of device \"pump-3\"; \
             run it again with --yes to do it\n",
        ),
        (
            &["flag", "fields", "dark-mode"][..],
            "iof: this removes every field value of flag \"dark-mode\"; \
             run it again with --yes to do it\n",
        ),
        (
            &["group", "match", "north"][..],
            "iof: this removes the match of group \"north\", which then holds no device; \
             run it again with --yes to do it\n",
        ),
        (
            &["device", "fields", "pump-3", "site=a", "site=b"][..],
            "iof: give the field \"site\" once\n",
        ),
    ] {
        let output = server.iof(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert_eq!(stderr(&output), why);
    }
    let output = server.iof(&["device", "fields", "pump-3", "site"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("give name=value"),
        "{}",
        stderr(&output)
    );
    assert_eq!(server.last().0, "create_field");
}

#[test]
fn group_match_takes_conditions_any_of_them_and_a_field_marked_as_a_version() {
    let server = Server::start();
    server.device("pump-3");
    server.ok(&["group", "create", "north"]);
    server.ok(&["field", "create", "device", "site"]);

    assert_eq!(
        server.ok(&["field", "create", "device", "modem", "--as-version"]),
        json!({"on": "device", "name": "modem", "version": true})
    );
    assert_eq!(
        server.ok(&["field", "list"]),
        json!({"device": ["modem", "site"], "flag": [], "versions": ["modem"]})
    );
    server.ok(&["device", "fields", "pump-3", "modem=2.1.0", "site=bergen"]);
    server.ok(&[
        "group",
        "match",
        "north",
        "site in oslo,bergen",
        "site not in oslo",
    ]);
    assert_eq!(
        server.ok(&["group", "list"])["groups"][0],
        json!({"name": "north", "created_at": NOW, "devices": ["pump-3"],
               "conditions": [{"field": "site", "op": "in", "values": ["oslo", "bergen"]},
                              {"field": "site", "op": "not_in", "values": ["oslo"]}]})
    );
    server.ok(&[
        "group",
        "match",
        "north",
        "--any",
        "site!=oslo",
        "modem>=2.0.0",
    ]);

    assert_eq!(
        server.ok(&["group", "list"])["groups"][0],
        json!({"name": "north", "created_at": NOW, "devices": ["pump-3"], "any": true,
               "conditions": [{"field": "site", "op": "not_equals", "value": "oslo"},
                              {"field": "modem", "op": "at_least", "value": "2.0.0"}]})
    );

    for (args, why, code) in [
        (
            &["field", "create", "flag", "release", "--as-version"][..],
            "iof: only a device field is marked as a version\n",
            2,
        ),
        (
            &["group", "match", "north", "site>=1.0.0"][..],
            "iof: the server refused the request (400): the field \"site\" is not marked as a version\n",
            1,
        ),
    ] {
        let output = server.iof(args);
        assert_eq!(output.status.code(), Some(code), "{args:?}");
        assert_eq!(stderr(&output), why);
    }
}

#[test]
fn group_match_takes_a_prefix_compared_as_text_case_included() {
    let server = Server::start();
    server.ok(&["field", "create", "device", "database"]);
    for (device, database) in [
        ("pump-1", Some("ups_eu")),
        ("pump-2", Some("ups_")),
        ("pump-3", Some("upsx")),
        ("pump-4", Some("UPS_EU")),
        ("pump-5", Some("ups%a")),
        ("pump-6", Some("1FTX")),
        ("pump-7", None),
    ] {
        server.device(device);
        if let Some(database) = database {
            server.ok(&["device", "fields", device, &format!("database={database}")]);
        }
    }
    server.ok(&["group", "create", "ups"]);

    for (conditions, devices) in [
        (&["database^=ups_"][..], json!(["pump-1", "pump-2"])),
        (
            &["database^=ups_,1FT"][..],
            json!(["pump-1", "pump-2", "pump-6"]),
        ),
        (&["database^=ups%"][..], json!(["pump-5"])),
        (&["database^=UPS"][..], json!(["pump-4"])),
    ] {
        let mut args = vec!["group", "match", "ups"];
        args.extend(conditions);
        server.ok(&args);
        let group = &server.ok(&["group", "list"])["groups"][0];
        assert_eq!(group["devices"], devices, "{conditions:?}");
    }
    assert_eq!(
        server.ok(&["group", "list"])["groups"][0]["conditions"],
        json!([{"field": "database", "op": "starts_with", "values": ["UPS"]}])
    );
    let output = server.iof(&["group", "match", "ups", "database^=a,,b"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stderr(&output),
        "iof: the server refused the request (400): a listed value of the field \"database\" \
         is empty\n"
    );
}

#[test]
fn plugin_commands_install_grant_set_show_and_remove_a_plugin() {
    let server = Server::start();
    let admin = server.system_admin();
    let run = |args: &[&str]| server.as_key(&admin, None, args);
    let done = |args: &[&str]| {
        let output = run(args);
        assert_eq!(
            output.status.code(),
            Some(0),
            "{args:?}: {}",
            stderr(&output)
        );
        assert!(output.stdout.is_empty(), "{args:?}");
    };
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("watch.wasm");
    std::fs::write(&file, component("example")).unwrap();
    let file = file.to_str().unwrap();

    let made = answer(run(&[
        "plugin",
        "install",
        file,
        "--as",
        "watch",
        "--memory",
        "33554432",
        "--call-timeout",
        "60000",
    ]));
    assert_eq!(
        (&made["name"], &made["state"], &made["memory_bytes"]),
        (&json!("watch"), &json!("off"), &json!(33_554_432))
    );
    done(&[
        "plugin",
        "grant",
        "watch",
        "--in-project",
        "default",
        "--role",
        "editor",
        "--event",
        "flag.disabled",
        "--storage-bytes",
        "65536",
        "--clock",
        "--host",
        "example.net:443",
        "--hook",
        "deny",
    ]);
    done(&[
        "plugin",
        "limit",
        "watch",
        "--memory",
        "16777216",
        "--call-timeout",
        "500",
    ]);
    done(&["plugin", "set", "watch", "group=beta", "freeze=false"]);
    done(&["plugin", "enable", "watch"]);

    let shown = answer(run(&["plugin", "show", "watch"]));
    assert_eq!(
        shown["grant"],
        json!({
            "projects": ["default"], "role": "editor",
            "events": ["flag.disabled"], "storage_bytes": 65536, "clock": true,
            "hosts": ["example.net:443"], "decision_hook": {"on_no_answer": "deny"},
            "field_source": null,
        })
    );
    assert_eq!(shown["state"], "running");
    assert_eq!(
        shown["settings"],
        json!({"freeze": "false", "group": "beta"})
    );
    assert_eq!(shown["settings_schema"][0]["name"], "group");
    assert_eq!(shown["call_timeout_ms"], 500);
    assert_eq!(shown["status"], json!([]));
    assert_eq!(answer(run(&["plugin", "list"]))["plugins"][0], shown);

    done(&["plugin", "disable", "watch"]);
    done(&[
        "plugin",
        "grant",
        "watch",
        "--in-project",
        "default",
        "--field-source-timeout",
        "800",
        "--field-source-max-concurrent",
        "4",
    ]);
    assert_eq!(
        answer(run(&["plugin", "show", "watch"]))["grant"]["field_source"],
        json!({"timeout_ms": 800, "max_concurrent": 4})
    );
    let half = run(&["plugin", "grant", "watch", "--field-source-timeout", "800"]);
    assert_eq!(half.status.code(), Some(2));
    done(&["plugin", "grant", "watch"]);
    let shown = answer(run(&["plugin", "show", "watch"]));
    assert_eq!(
        (&shown["state"], &shown["grant"]["projects"]),
        (&json!("off"), &json!([]))
    );

    let unconfirmed = run(&["plugin", "delete", "watch"]);
    assert_eq!(unconfirmed.status.code(), Some(2));
    assert!(
        stderr(&unconfirmed).contains("run it again with --yes"),
        "{}",
        stderr(&unconfirmed)
    );
    done(&["plugin", "delete", "watch", "--yes"]);
    assert_eq!(answer(run(&["plugin", "list"])), json!({"plugins": []}));
}

#[test]
fn plugin_commands_say_why_they_do_not_run() {
    let server = Server::start();
    let admin = server.system_admin();
    let run = |args: &[&str]| server.as_key(&admin, None, args);

    let missing = run(&["plugin", "install", "/no/such.wasm"]);
    assert_eq!(missing.status.code(), Some(2));
    assert!(
        stderr(&missing).contains("cannot read /no/such.wasm"),
        "{}",
        stderr(&missing)
    );
    let unpaired = run(&["plugin", "set", "a", "group"]);
    assert_eq!(unpaired.status.code(), Some(2));
    assert!(stderr(&unpaired).contains("is not NAME=VALUE"));
    let unknown = run(&["plugin", "enable", "a"]);
    assert_eq!(unknown.status.code(), Some(1));
    assert!(stderr(&unknown).contains("no plugin is named \"a\""));
    // A key of a project admin is not a system admin's.
    let refused = server.iof(&["plugin", "list"]);
    assert_eq!(refused.status.code(), Some(1));
    assert!(stderr(&refused).contains("this needs a system admin"));
}

/// A plugin's action takes its inputs as options, with help made from what the plugin
/// describes, and no code for that plugin here (IOF-44, IOF-393).
#[test]
fn plugin_act_takes_an_actions_inputs_as_options() {
    let server = Server::start();
    let admin = server.system_admin();
    let root = |args: &[&str]| server.as_key(&admin, None, args);
    server.ok(&["flag", "create", "radio"]);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("probe.wasm");
    std::fs::write(&file, component("probe")).unwrap();
    answer(root(&[
        "plugin",
        "install",
        file.to_str().unwrap(),
        "--as",
        "watch",
    ]));
    answer(root(&[
        "plugin",
        "grant",
        "watch",
        "--in-project",
        "default",
        "--role",
        "editor",
    ]));
    answer(root(&["plugin", "enable", "watch"]));

    let listed = answer(server.iof(&["plugin", "actions"]));
    let names: Vec<&str> = listed["actions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|action| action["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["look", "change", "tune", "places", "regroup"]);

    let own = server.iof(&["plugin", "act", "--help"]);
    assert!(
        String::from_utf8_lossy(&own.stdout).contains("iof plugin act <name> <action> --help"),
        "{}",
        stderr(&own)
    );
    let help = server.iof(&["plugin", "act", "watch", "tune", "--help"]);
    assert_eq!(help.status.code(), Some(0), "{}", stderr(&help));
    let help = String::from_utf8_lossy(&help.stdout);
    for said in [
        "Takes a field of each kind",
        "--flag <FLAG>",
        "--other <FLAG>",
        "--group <GROUP>",
        "--count <INTEGER>",
        "[possible values: slow, fast]",
        "--steps <JSON>",
        // The choices `places` lists, by label.
        "everywhere: Everywhere",
    ] {
        assert!(help.contains(said), "{said}: {help}");
    }
    let tuned = answer(server.iof(&[
        "plugin",
        "act",
        "watch",
        "tune",
        "--flag",
        "radio",
        "--speed",
        "fast",
        "--loud",
        "--tags",
        "a",
        "--tags",
        "b",
        "--steps",
        r#"{"percent":5}"#,
    ]));
    assert_eq!(
        tuned["body"],
        json!({"flag": "radio", "count": 3, "note": "hello", "speed": "fast", "loud": true,
               "tags": ["a", "b"], "steps": [{"percent": 5}]})
    );
    // Raw JSON is still the body as it is, for scripts, and the server holds it to the input.
    let refused = server.iof(&["plugin", "act", "watch", "tune", r#"{"flag":"radio"}"#]);
    assert_eq!(refused.status.code(), Some(1));
    assert!(
        stderr(&refused).contains("\"count\" is required"),
        "{}",
        stderr(&refused)
    );
    let unknown = server.iof(&["plugin", "act", "watch", "nope", "--flag", "radio"]);
    assert_eq!(unknown.status.code(), Some(2));
    assert!(
        stderr(&unknown).contains("iof plugin actions"),
        "{}",
        stderr(&unknown)
    );
}

// The lookup plugin's actions, `changed` and `try` (IOF-340, IOF-345, IOF-346, IOF-347).

/// `iof plugin act lookup changed` and `try`, which only a project admin may run: a viewer and
/// an editor are refused, naming what they lack.
#[test]
fn the_lookup_plugins_actions_are_run_by_a_project_admin_alone() {
    let server = Server::start();
    let admin = server.system_admin();
    let root = |args: &[&str]| answer(server.as_key(&admin, None, args));
    // The consumer's service, which knows every device's channel.
    let listener = server
        .runtime
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let service = axum::Router::new().route(
        "/devices",
        post(async || Json(json!({"fields": {"channel": "beta", "tier": "vip"}}))),
    );
    server
        .runtime
        .spawn(async move { axum::serve(listener, service).await });
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("lookup.wasm");
    std::fs::write(&file, component("lookup")).unwrap();
    root(&["plugin", "install", file.to_str().unwrap()]);
    root(&[
        "plugin",
        "grant",
        "lookup",
        "--in-project",
        "default",
        "--role",
        "viewer",
        "--storage-bytes",
        "1048576",
        "--clock",
        "--host",
        &address,
        "--field-source-timeout",
        "5000",
        "--field-source-max-concurrent",
        "2",
    ]);
    let url = format!("url=http://{address}/devices");
    root(&[
        "plugin",
        "set",
        "lookup",
        &url,
        "secret=s3cret",
        "timeout_ms=2000",
        "refresh_seconds=3600",
        "retry_seconds=60",
        "allow_http=true",
    ]);
    root(&["plugin", "enable", "lookup"]);
    server.ok(&[
        "field",
        "create",
        "device",
        "channel",
        "--plugin",
        "--may-be-unknown",
    ]);
    server.device("d1");
    server.device("d2");

    let tried = answer(server.iof(&["plugin", "act", "lookup", "try", "--device", "d1"]));
    assert_eq!(
        tried,
        json!({"device": "d1", "status": 200, "takes": {"channel": "beta"}, "ignored": ["tier"]})
    );
    let marked = answer(server.iof(&[
        "plugin",
        "act",
        "lookup",
        "changed",
        "--devices",
        "d1",
        "--devices",
        "d2",
    ]));
    assert_eq!(marked, json!({"all": false, "devices": ["d1", "d2"]}));
    let all = answer(server.iof(&["plugin", "act", "lookup", "changed", "--all"]));
    assert_eq!(all, json!({"all": true, "devices": []}));
    let help = server.iof(&["plugin", "act", "lookup", "changed", "--help"]);
    let help = String::from_utf8_lossy(&help.stdout);
    for said in [
        "--devices <TEXT>",
        "--all",
        "Every device of the project changed",
    ] {
        assert!(help.contains(said), "{said}: {help}");
    }
    // Nor a device IoF does not know.
    let unknown = server.iof(&["plugin", "act", "lookup", "changed", "--devices", "d3"]);
    assert_eq!(unknown.status.code(), Some(1));
    assert!(
        stderr(&unknown).contains("no device has the ID \"d3\""),
        "{}",
        stderr(&unknown)
    );
    // The plugin refuses what names neither.
    let neither = server.iof(&["plugin", "act", "lookup", "changed"]);
    assert_eq!(neither.status.code(), Some(1));
    assert!(
        stderr(&neither).contains("give the \"devices\" that changed, or \"all\": true"),
        "{}",
        stderr(&neither)
    );

    for (name, role, said) in [
        ("eve", "viewer", "a viewer"),
        ("bea", "editor", "an editor"),
    ] {
        let key = server.ok(&["key", "create", name, role])["key"]
            .as_str()
            .unwrap()
            .to_owned();
        for args in [
            &["plugin", "act", "lookup", "try", "--device", "d1"][..],
            &["plugin", "act", "lookup", "changed", "--all"][..],
        ] {
            let refused = server.as_key(&key, None, args);
            assert_eq!(refused.status.code(), Some(1), "{role} {args:?}");
            assert!(
                stderr(&refused).contains(&format!(
                    "this needs the permission groups.manage, and the key \"{name}\" is {said}"
                )),
                "{}",
                stderr(&refused)
            );
        }
    }
}

// Rollout schedules, the plugin shipped with the server (IOF-210, IOF-213, IOF-236).

#[test]
fn schedule_commands_create_pause_resume_and_stop_a_schedule_and_need_the_plugin_on() {
    let server = Server::start();
    let admin = server.system_admin();
    let root = |args: &[&str]| server.as_key(&admin, None, args);
    server.ok(&["flag", "create", "new_ui"]);

    // Nothing of schedules is there until the plugin is installed and on.
    let missing = server.iof(&["schedule", "list"]);
    assert_eq!(missing.status.code(), Some(1));
    assert!(
        stderr(&missing).contains("no plugin"),
        "{}",
        stderr(&missing)
    );

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("schedules.wasm");
    std::fs::write(&file, component("rollout_schedules")).unwrap();
    let file = file.to_str().unwrap();
    // With no name, it is installed under the name the plugin declares.
    let made = answer(root(&["plugin", "install", file]));
    assert_eq!(made["name"], "rollout-schedules");
    let again = root(&["plugin", "install", file]);
    assert!(!again.status.success());
    assert!(
        stderr(&again).contains("is already installed") && stderr(&again).contains("--as <name>"),
        "{}",
        stderr(&again)
    );
    answer(root(&[
        "plugin",
        "grant",
        "rollout-schedules",
        "--in-project",
        "default",
        "--role",
        "project-admin",
        "--storage-bytes",
        "1048576",
        "--clock",
    ]));
    answer(root(&["plugin", "enable", "rollout-schedules"]));
    let shown = answer(root(&["plugin", "show", "rollout-schedules"]));
    let actions: Vec<&str> = shown["actions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|action| action["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        actions,
        [
            "create",
            "edit",
            "pause",
            "resume",
            "stop",
            "list",
            "schedule-template-create",
            "schedule-template-edit",
            "schedule-template-delete",
            "schedule-template-list",
            "schedule-template-for"
        ]
    );

    let created = answer(server.iof(&[
        "schedule",
        "create",
        "new_ui",
        "--step",
        "5:60",
        "--step",
        "25%:3600",
        "--step",
        "100:0",
        "--confirmed",
        "90",
        "--revert-limit",
        "2",
    ]));
    assert_eq!(
        (
            &created["state"],
            &created["step"],
            &created["percent"],
            &created["revert_limit"]
        ),
        (&json!("running"), &json!(1), &json!(5), &json!(2))
    );
    assert_eq!(
        created["steps"][1],
        json!({"percent": 25, "wait_seconds": 3600})
    );
    let flags = answer(server.iof(&["flag", "list"]));
    assert_eq!(flags["flags"][0]["settings"]["all_devices"], "5%");

    let listed = answer(server.iof(&["schedule", "list"]));
    assert_eq!(listed["schedules"][0]["flag"], "new_ui");
    let paused = answer(server.iof(&["schedule", "pause", "new_ui"]));
    assert_eq!(paused["state"], "paused");
    let resumed = answer(server.iof(&["schedule", "resume", "new_ui"]));
    assert_eq!(resumed["state"], "running");
    // An edit names the step it was made at. What it does not give stays as it is, and the
    // steps taken and the current step's percent stay whatever it gives (IOF-410).
    let edited = answer(server.iof(&[
        "schedule",
        "edit",
        "new_ui",
        "1",
        "--wait",
        "120",
        "--step",
        "50:600",
        "--step",
        "100:0",
        "--confirmed",
        "80",
    ]));
    assert_eq!(
        edited["steps"],
        json!([{"percent": 5, "wait_seconds": 120}, {"percent": 50, "wait_seconds": 600},
               {"percent": 100, "wait_seconds": 0}])
    );
    assert_eq!(
        (
            &edited["state"],
            &edited["confirmed_percent"],
            &edited["revert_limit"]
        ),
        (&json!("running"), &json!(80), &json!(2))
    );
    let ended = answer(server.iof(&[
        "schedule",
        "edit",
        "new_ui",
        "1",
        "--no-later-steps",
        "--no-revert-limit",
    ]));
    assert_eq!(
        (
            &ended["steps"],
            &ended["confirmed_percent"],
            &ended["revert_limit"]
        ),
        (
            &json!([{"percent": 5, "wait_seconds": 120}]),
            &json!(80),
            &Value::Null
        )
    );
    let stale = server.iof(&["schedule", "edit", "new_ui", "2", "--wait", "1"]);
    assert_eq!(stale.status.code(), Some(1));
    assert!(
        stderr(&stale).contains("the edit was made at step 2, and the schedule is at step 1"),
        "{}",
        stderr(&stale)
    );
    let both = server.iof(&[
        "schedule",
        "edit",
        "new_ui",
        "1",
        "--schedule-template",
        "standard",
        "--wait",
        "1",
    ]);
    assert_eq!(both.status.code(), Some(2), "{}", stderr(&both));
    let stopped = answer(server.iof(&["schedule", "stop", "new_ui"]));
    assert_eq!(stopped["reason"], "stopped by alice");
    let over = server.iof(&["schedule", "pause", "new_ui"]);
    assert_eq!(over.status.code(), Some(1));
    assert!(
        stderr(&over).contains("the schedule is over"),
        "{}",
        stderr(&over)
    );

    // A schedule template, and a schedule created from it.
    let made = answer(server.iof(&[
        "schedule",
        "template",
        "create",
        "standard",
        "--step",
        "10:86400",
        "--step",
        "100:0",
        "--confirmed",
        "90",
        "--revert-limit",
        "20",
    ]));
    assert_eq!(made["revert_limit"], 20);
    let edited = answer(server.iof(&[
        "schedule",
        "template",
        "edit",
        "standard",
        "--step",
        "10:86400",
        "--step",
        "50:86400",
        "--step",
        "100:0",
        "--confirmed",
        "90",
    ]));
    assert_eq!(edited["revert_limit"], Value::Null);
    let listed = answer(server.iof(&["schedule", "template", "list"]));
    assert_eq!(listed["schedule_templates"][0]["name"], "standard");
    // The action's schedule template is one of those schedule-template-list lists, which its help names, and
    // another is refused with them before anything is sent (IOF-393).
    let help = server.iof(&["plugin", "act", "rollout-schedules", "create", "--help"]);
    assert_eq!(help.status.code(), Some(0), "{}", stderr(&help));
    assert!(
        String::from_utf8_lossy(&help.stdout).contains("[possible values: standard]"),
        "{}",
        String::from_utf8_lossy(&help.stdout)
    );
    let other = server.iof(&[
        "plugin",
        "act",
        "rollout-schedules",
        "create",
        "--flag",
        "new_ui",
        "--schedule-template",
        "fast",
    ]);
    assert_eq!(other.status.code(), Some(2), "{}", stderr(&other));
    assert!(
        stderr(&other).contains("fast") && stderr(&other).contains("[possible values: standard]"),
        "{}",
        stderr(&other)
    );
    // With no rollout attached to the flag, a bare create takes no schedule template, and
    // says why.
    let picked = answer(server.iof(&["schedule", "template", "for", "new_ui"]));
    assert_eq!(picked["schedule_template"], Value::Null);
    assert!(
        picked["reason"]
            .as_str()
            .unwrap()
            .contains("the flag's rollout names no schedule template"),
        "{picked}"
    );

    // The rollout is an attachment, set from options its schema makes (IOF-403).
    let declared = answer(server.iof(&["flag", "attachments"]));
    assert_eq!(declared["attachments"][0]["name"], "rollout");
    let help = server.iof(&[
        "flag",
        "attach",
        "new_ui",
        "rollout-schedules",
        "rollout",
        "--help",
    ]);
    assert_eq!(help.status.code(), Some(0), "{}", stderr(&help));
    let help = String::from_utf8_lossy(&help.stdout);
    for said in [
        "iof flag attach new_ui rollout-schedules rollout",
        "--schedule-template <TEXT>",
        "[possible values: standard]",
    ] {
        assert!(help.contains(said), "{said}: {help}");
    }
    let misspelt = server.iof(&[
        "flag",
        "attach",
        "new_ui",
        "rollout-schedules",
        "rollout",
        r#"{"schedule_template": "fast"}"#,
    ]);
    assert_eq!(misspelt.status.code(), Some(1), "{}", stderr(&misspelt));
    assert!(
        stderr(&misspelt).contains("no schedule template is named \"fast\""),
        "{}",
        stderr(&misspelt)
    );
    let attached = server.iof(&[
        "flag",
        "attach",
        "new_ui",
        "rollout-schedules",
        "rollout",
        "--schedule-template",
        "standard",
    ]);
    assert_eq!(attached.status.code(), Some(0), "{}", stderr(&attached));
    let shown = answer(server.iof(&["flag", "show", "new_ui"]));
    assert_eq!(
        shown["attachments"][0]["value"],
        json!({"schedule_template": "standard"})
    );
    let picked = answer(server.iof(&["schedule", "template", "for", "new_ui"]));
    assert_eq!(picked["schedule_template"]["name"], "standard");
    let detached = server.iof(&["flag", "detach", "new_ui", "rollout-schedules", "rollout"]);
    assert_eq!(detached.status.code(), Some(0), "{}", stderr(&detached));
    assert_eq!(
        answer(server.iof(&["flag", "show", "new_ui"]))["attachments"],
        Value::Null
    );

    // A flag template takes one the same way, and keeps it through a set of its other parts.
    answer(server.iof(&["template", "create", "staged"]));
    let staged = answer(server.iof(&[
        "template",
        "attach",
        "staged",
        "rollout-schedules",
        "rollout",
        "--schedule-template",
        "standard",
    ]));
    assert_eq!(staged["attachments"][0]["title"], "Rollout");
    let set = answer(server.iof(&["template", "edit", "staged", "--description", "Staged"]));
    assert_eq!(
        set["attachments"][0]["value"],
        json!({"schedule_template": "standard"})
    );
    let refused = server.iof(&[
        "template",
        "attach",
        "staged",
        "rollout-schedules",
        "rollout",
        r#"{"schedule_template": "fast"}"#,
    ]);
    assert_eq!(refused.status.code(), Some(1), "{}", stderr(&refused));
    assert!(
        stderr(&refused).contains("no schedule template is named \"fast\""),
        "{}",
        stderr(&refused)
    );
    let detached = answer(server.iof(&[
        "template",
        "detach",
        "staged",
        "rollout-schedules",
        "rollout",
    ]));
    assert_eq!(detached["attachments"], json!([]));
    let created = answer(server.iof(&[
        "schedule",
        "create",
        "new_ui",
        "--schedule-template",
        "standard",
    ]));
    assert_eq!(
        (
            &created["schedule_template"],
            &created["percent"],
            &created["confirmed_percent"]
        ),
        (&json!("standard"), &json!(10), &json!(90))
    );
    assert_eq!(created["steps"].as_array().unwrap().len(), 3);
    // A schedule template that is listed goes through to the plugin.
    answer(server.iof(&["schedule", "stop", "new_ui"]));
    let acted = answer(server.iof(&[
        "plugin",
        "act",
        "rollout-schedules",
        "create",
        "--flag",
        "new_ui",
        "--schedule-template",
        "standard",
    ]));
    assert_eq!(acted["schedule_template"], "standard");
    let removed = answer(server.iof(&["schedule", "template", "delete", "standard"]));
    assert_eq!(removed["name"], "standard");
    // With neither steps nor a schedule template, and no field named in the plugin's settings.
    answer(server.iof(&["schedule", "stop", "new_ui"]));
    let bare = server.iof(&["schedule", "create", "new_ui"]);
    assert_eq!(bare.status.code(), Some(1));
    assert!(
        stderr(&bare).contains("give steps or a schedule template"),
        "{}",
        stderr(&bare)
    );
}

#[test]
fn a_schedule_command_says_what_it_is_missing() {
    let server = Server::start();
    // A schedule is created, and a schedule template is under `template`: the old words
    // are no commands.
    for old in [
        &["schedule", "start", "new_ui"][..],
        &["schedule", "preset", "list"][..],
    ] {
        let gone = server.iof(old);
        assert_eq!(gone.status.code(), Some(2), "{old:?}");
        assert!(
            stderr(&gone).contains("unrecognized subcommand"),
            "{}",
            stderr(&gone)
        );
    }
    let share = server.iof(&["schedule", "create", "new_ui", "--step", "5:60"]);
    assert_eq!(share.status.code(), Some(2));
    assert!(stderr(&share).contains("--confirmed"), "{}", stderr(&share));
    // A schedule template gives the steps, the share and the revert limit.
    for given in [
        ["--step", "5:60"],
        ["--confirmed", "5"],
        ["--revert-limit", "1"],
    ] {
        let both = server.iof(&[
            "schedule",
            "create",
            "new_ui",
            "--schedule-template",
            "standard",
            given[0],
            given[1],
        ]);
        assert_eq!(both.status.code(), Some(2), "{given:?}");
        assert!(
            stderr(&both).contains("cannot be used with"),
            "{}",
            stderr(&both)
        );
    }
    let no_share = server.iof(&[
        "schedule", "template", "create", "standard", "--step", "5:60",
    ]);
    assert_eq!(no_share.status.code(), Some(2));
    assert!(
        stderr(&no_share).contains("--confirmed"),
        "{}",
        stderr(&no_share)
    );
    for step in ["5", "x:60", "101:60", "5:-1"] {
        let wrong = server.iof(&[
            "schedule",
            "create",
            "new_ui",
            "--step",
            step,
            "--confirmed",
            "1",
        ]);
        assert_eq!(wrong.status.code(), Some(2), "{step}");
        assert!(
            stderr(&wrong).contains("PERCENT") || stderr(&wrong).contains("0 to 100"),
            "{step}: {}",
            stderr(&wrong)
        );
    }
    let not_json = server.iof(&["plugin", "act", "p", "a", "{1"]);
    assert_eq!(not_json.status.code(), Some(2));
    assert!(
        stderr(&not_json).contains("JSON object"),
        "{}",
        stderr(&not_json)
    );
}

#[test]
fn the_name_the_tool_looks_for_is_the_one_the_server_documents() {
    assert_eq!(
        iof_client::ROLLOUT_SCHEDULES,
        iof_server::plugins::ROLLOUT_SCHEDULES
    );
}

/// The server downloads from a local HTTPS source, whose certificate it is given as a root.
#[test]
fn plugin_commands_install_from_a_url_and_trust_publishers_by_fingerprint() {
    let published = source::Source::start();
    let acme = source::Publisher::new();
    let mut server = Server::start();
    server.reach(&published);
    let admin = server.system_admin();
    let run = |args: &[&str]| server.as_key(&admin, None, args);
    let probe = component("probe");
    let url = published.publish("/probe.wasm", &probe, &acme.sign(&probe, "probe", "1.0.0"));

    let refused = run(&["plugin", "install", &url]);
    assert_eq!(refused.status.code(), Some(1));
    assert!(
        stderr(&refused).contains("untrusted key"),
        "{}",
        stderr(&refused)
    );

    // Without the fingerprint it is printed, and nothing is changed.
    let unseen = run(&["publisher", "add", "acme", &acme.key]);
    assert_eq!(unseen.status.code(), Some(2));
    assert!(
        stderr(&unseen).contains(&format!("--fingerprint {}", acme.fingerprint)),
        "{}",
        stderr(&unseen)
    );
    assert_eq!(
        answer(run(&["publisher", "list"])),
        json!({"publishers": []})
    );
    let nonsense = run(&["publisher", "add", "acme", "nonsense"]);
    assert!(stderr(&nonsense).contains("not a minisign public key"));

    answer(run(&[
        "publisher",
        "add",
        "acme",
        &acme.key,
        "--fingerprint",
        &acme.fingerprint,
    ]));
    let sum = source::sha256(&probe);
    let made = answer(run(&["plugin", "install", &url, "--sha256", &sum]));
    assert_eq!(
        (&made["name"], &made["source"], &made["version"]),
        (&json!("probe"), &json!(url), &json!("1.0.0"))
    );
    assert_eq!(made["signed_by"]["publisher"], "acme");

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("probe.wasm");
    let signature = dir.path().join("probe.wasm.minisig");
    std::fs::write(&file, &probe).unwrap();
    std::fs::write(&signature, acme.sign(&probe, "probe", "1.0.0")).unwrap();
    let (file, signature) = (file.to_str().unwrap(), signature.to_str().unwrap());
    let made = answer(run(&[
        "plugin",
        "install",
        file,
        "--signature",
        signature,
        "--as",
        "signed",
    ]));
    assert_eq!(made["signed_by"]["fingerprint"], acme.fingerprint);

    // A release goes to the server as a source. Neither of these contacts a forge.
    for (args, sentence) in [
        (
            vec!["plugin", "install", "github:acme"],
            "github:acme: unreachable: write a release as",
        ),
        (
            vec!["plugin", "upgrade", "signed"],
            "only a plugin installed from a repository's release is updated",
        ),
        (
            vec!["plugin", "upgrade", "signed", "--publisher", "abcd"],
            "no trusted publisher has the fingerprint abcd",
        ),
    ] {
        let output = run(&args);
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        assert!(stderr(&output).contains(sentence), "{}", stderr(&output));
    }

    for (args, sentence) in [
        (
            vec!["plugin", "install", &url, "--signature", signature],
            "--signature goes with a file",
        ),
        (
            vec!["plugin", "install", file, "--sha256", &sum],
            "--sha256 goes with a URL",
        ),
        (
            vec!["plugin", "install", file, "--signature", "/no.minisig"],
            "cannot read /no.minisig",
        ),
        (
            vec!["publisher", "remove", "acme"],
            "run it again with --yes",
        ),
    ] {
        let output = run(&args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(stderr(&output).contains(sentence), "{}", stderr(&output));
    }
    assert_eq!(
        answer(run(&["publisher", "remove", "acme", "--yes"])),
        json!({"plugins": ["probe", "signed"]})
    );
}

#[test]
fn a_reported_fields_source_and_time_are_shown() {
    let server = Server::start();
    server.device("d1");
    server.runtime.block_on(async {
        for statement in [
            "INSERT INTO field_definitions (project, target, name, reported, created_at)
             VALUES ('default', 'device', 'channel', 1, 0), ('default', 'device', 'site', 0, 0)",
            "INSERT INTO device_fields (project, device_id, name, value, set_at)
             VALUES ('default', 'd1', 'channel', 'beta', 7), ('default', 'd1', 'site', 'oslo', 9)",
        ] {
            sqlx::query(statement)
                .execute(&mut *test_database::connection(&server.pool).await)
                .await
                .unwrap();
        }
    });

    assert_eq!(
        server.ok(&["device", "show", "d1"])["field_sources"],
        json!({
            "channel": {"source": "device", "at": 7},
            "site": {"source": "operator", "at": 9},
        })
    );
}

#[test]
fn a_field_devices_report_is_defined_and_listed() {
    let server = Server::start();

    assert_eq!(
        server.ok(&["field", "create", "device", "channel", "--reported"]),
        json!({"on": "device", "name": "channel", "reported": true})
    );
    assert_eq!(
        server.ok(&["field", "list"]),
        json!({"device": ["channel"], "flag": [], "reported": ["channel"]})
    );

    let output = server.iof(&["field", "create", "flag", "release", "--reported"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        stderr(&output),
        "iof: only a device field is reported by devices\n"
    );
}

#[test]
fn a_field_that_must_be_known_is_defined_listed_and_named_where_missing() {
    let server = Server::start();
    server.device("d1");

    assert_eq!(
        server.ok(&["field", "create", "device", "tier", "--must-be-known"]),
        json!({"on": "device", "name": "tier", "must_be_known": true})
    );
    assert_eq!(
        server.ok(&["field", "list"]),
        json!({"device": ["tier"], "flag": [], "must_be_known": ["tier"]})
    );
    assert_eq!(
        server.ok(&["device", "show", "d1"])["missing_fields"],
        json!(["tier"])
    );

    let output = server.iof(&["field", "create", "flag", "owner", "--must-be-known"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(stderr(&output), "iof: only a device field must be known\n");
}

#[test]
fn a_field_the_connector_sets_is_defined_saying_whether_it_must_be_known() {
    let server = Server::start();

    assert_eq!(
        server.ok(&[
            "field",
            "create",
            "device",
            "region",
            "--connector",
            "--may-be-unknown"
        ]),
        json!({"on": "device", "name": "region", "connector": true, "must_be_known": false})
    );
    assert_eq!(
        server.ok(&[
            "field",
            "create",
            "device",
            "tier",
            "--connector",
            "--must-be-known"
        ]),
        json!({"on": "device", "name": "tier", "connector": true, "must_be_known": true})
    );
    assert_eq!(
        server.ok(&["field", "list"]),
        json!({"device": ["region", "tier"], "flag": [], "connector": ["region", "tier"],
               "must_be_known": ["tier"]})
    );

    let output = server.iof(&["field", "create", "device", "site", "--connector"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        stderr(&output),
        "iof: a field the connector sets must say whether it must be known: give \
         --must-be-known or --may-be-unknown\n"
    );
    let output = server.iof(&[
        "field",
        "create",
        "flag",
        "owner",
        "--connector",
        "--must-be-known",
    ]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        stderr(&output),
        "iof: only a device field is set by the connector\n"
    );
}

#[test]
fn a_field_a_plugin_sets_is_defined_saying_whether_it_must_be_known() {
    let server = Server::start();

    assert_eq!(
        server.ok(&[
            "field",
            "create",
            "device",
            "tier",
            "--plugin",
            "--must-be-known",
            "--makes-groups",
        ]),
        json!({"on": "device", "name": "tier", "plugin": true, "must_be_known": true,
               "makes_groups": true})
    );
    assert_eq!(server.ok(&["field", "list"])["plugin"], json!(["tier"]));

    let output = server.iof(&["field", "create", "device", "site", "--plugin"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        stderr(&output),
        "iof: a field a plugin sets must say whether it must be known: give \
         --must-be-known or --may-be-unknown\n"
    );
    let output = server.iof(&[
        "field",
        "create",
        "device",
        "site",
        "--plugin",
        "--connector",
        "--may-be-unknown",
    ]);
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn a_field_is_marked_as_one_that_makes_groups_and_a_group_is_deleted() {
    let server = Server::start();

    assert_eq!(
        server.ok(&[
            "field",
            "create",
            "device",
            "site",
            "--connector",
            "--may-be-unknown",
            "--makes-groups",
            "--max-groups",
            "20",
        ]),
        json!({"on": "device", "name": "site", "connector": true, "must_be_known": false,
               "makes_groups": true, "max_groups": 20})
    );
    server.ok(&[
        "field",
        "create",
        "device",
        "tier",
        "--connector",
        "--may-be-unknown",
    ]);
    assert_eq!(
        server.ok(&["field", "edit", "device", "tier", "--makes-groups"]),
        Value::Null
    );
    assert_eq!(
        server.ok(&["field", "list"])["makes_groups"],
        json!({"site": {"max_groups": 20}, "tier": {}})
    );
    assert_eq!(
        server.ok(&["field", "edit", "device", "tier", "--makes-no-groups"]),
        Value::Null
    );
    assert_eq!(
        server.ok(&["field", "list"])["makes_groups"],
        json!({"site": {"max_groups": 20}})
    );
    let output = server.iof(&["field", "create", "device", "zone", "--makes-groups"]);
    assert_eq!(output.status.code(), Some(2));

    server.ok(&["group", "create", "beta"]);
    let output = server.iof(&["group", "delete", "beta"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        stderr(&output),
        "iof: this deletes the group \"beta\" with its devices or conditions; run it again \
         with --yes to do it\n"
    );
    assert_eq!(
        server.ok(&["group", "delete", "beta", "--yes"]),
        Value::Null
    );
    assert_eq!(server.ok(&["group", "list"]), json!({"groups": []}));
}

/// The `key` of each item of `list` in what `iof` printed.
fn printed_column(answer: &Value, list: &str, key: &str) -> Vec<Value> {
    let items = answer[list]
        .as_array()
        .unwrap_or_else(|| panic!("no {list}: {answer}"));
    items.iter().map(|item| item[key].clone()).collect()
}

/// The column of each page of a list, following `next_cursor` to the last.
fn printed_pages(server: &Server, args: &[&str], list: &str, key: &str) -> Vec<Vec<Value>> {
    let mut answer = server.ok(args);
    let mut pages = vec![printed_column(&answer, list, key)];
    while let Some(cursor) = answer["next_cursor"].as_str().map(str::to_owned) {
        answer = server.ok(&[args, &["--cursor", &cursor]].concat());
        pages.push(printed_column(&answer, list, key));
    }
    pages
}

#[test]
fn flag_list_searches_filters_sorts_and_pages() {
    let server = Server::start();
    for name in ["ui-a", "ui-b", "ui-c", "other"] {
        server.ok(&["flag", "create", name]);
    }
    server.ok(&["flag", "disable", "ui-b"]);
    let args = [
        "flag",
        "list",
        "--search",
        "UI",
        "--sort",
        "-name",
        "--state",
        "active",
        "--disabled",
        "false",
        "--owner",
        "key:1",
        "--limit",
        "1",
    ];

    let first = server.ok(&args);
    assert_eq!(printed_column(&first, "flags", "name"), [json!("ui-c")]);
    assert_eq!(first["total"], 2);
    let cursor = first["next_cursor"].as_str().unwrap();
    let second = server.ok(&[&args[..], &["--cursor", cursor]].concat());

    assert_eq!(printed_column(&second, "flags", "name"), [json!("ui-a")]);
    assert_eq!(second.get("next_cursor"), None);
}

#[test]
fn device_list_searches_filters_sorts_and_pages() {
    let server = Server::start();
    server.ok(&["group", "create", "lab"]);
    server.ok(&["group", "set", "lab", "sensor-1", "sensor-2"]);
    server.ok(&["field", "create", "device", "site"]);
    for id in ["sensor-1", "sensor-2", "pump-1"] {
        server.device(id);
    }
    server.ok(&["device", "fields", "sensor-2", "site=north"]);

    let cases: &[(&[&str], &[&str])] = &[
        (&["--search", "PUMP"], &["pump-1"]),
        (
            &["--group", "lab", "--sort", "-id"],
            &["sensor-2", "sensor-1"],
        ),
        (&["--where", "site=north"], &["sensor-2"]),
        (&["--where", "site=north", "--where", "site!=north"], &[]),
        (&["--search", "NORTH"], &["sensor-2"]),
        (&["--health", "ok", "--limit", "2"], &["pump-1", "sensor-1"]),
    ];
    for (options, expected) in cases {
        let answer = server.ok(&[&["device", "list"], *options].concat());
        let expected: Vec<Value> = expected.iter().map(|id| json!(id)).collect();
        assert_eq!(
            printed_column(&answer, "devices", "id"),
            expected,
            "{options:?}"
        );
    }
    let args = ["device", "list", "--sort", "-id", "--limit", "2"];
    assert_eq!(
        printed_pages(&server, &args, "devices", "id"),
        [
            vec![json!("sensor-2"), json!("sensor-1")],
            vec![json!("pump-1")]
        ]
    );
}

#[test]
fn each_flag_filter_narrows_the_list() {
    let server = Server::start();
    for name in ["new", "shipped", "gone"] {
        server.ok(&["flag", "create", name]);
    }
    server.warned(&["flag", "close", "shipped", "--kept"]);
    server.warned(&["flag", "close", "gone", "--dropped"]);
    server.ok(&["flag", "disable", "shipped"]);
    server.ok(&["flag", "freeze", "new"]);
    server.ok(&["team", "create", "radio"]);
    let ann = server.signed_in("Ann", &[]).to_string();
    server.ok(&["flag", "own", "gone", "team", "1"]);
    server.ok(&["flag", "own", "shipped", "person", &ann]);
    server.ok(&["flag", "disown", "new", "key", "1"]);
    let person = format!("person:{ann}");

    let cases: &[(&str, &str, &[&str])] = &[
        ("--state", "active", &["new"]),
        ("--state", "kept", &["shipped"]),
        ("--state", "dropped", &["gone"]),
        ("--disabled", "true", &["shipped"]),
        ("--disabled", "false", &["gone", "new"]),
        ("--frozen", "true", &["new"]),
        ("--frozen", "false", &["gone", "shipped"]),
        ("--owner", "key:1", &["gone", "shipped"]),
        ("--owner", "team:1", &["gone"]),
        ("--owner", &person, &["shipped"]),
        ("--owner", "plugin:1", &[]),
    ];
    for (option, value, expected) in cases {
        let answer = server.ok(&["flag", "list", option, value]);
        let expected: Vec<Value> = expected.iter().map(|name| json!(name)).collect();
        assert_eq!(
            printed_column(&answer, "flags", "name"),
            expected,
            "{option} {value}"
        );
    }

    // Alone, or before another option, each means true.
    let bare: &[(&[&str], &[&str])] = &[
        (&["--disabled"], &["shipped"]),
        (&["--disabled", "--sort", "-name"], &["shipped"]),
        (&["--frozen"], &["new"]),
        (&["--frozen", "--sort", "-name"], &["new"]),
        (&["--frozen", "--disabled"], &[]),
        (
            &["--frozen", "false", "--sort", "-name"],
            &["shipped", "gone"],
        ),
    ];
    for (options, expected) in bare {
        let answer = server.ok(&[&["flag", "list"], *options].concat());
        let expected: Vec<Value> = expected.iter().map(|name| json!(name)).collect();
        assert_eq!(
            printed_column(&answer, "flags", "name"),
            expected,
            "{options:?}"
        );
    }

    for owner in ["alice", "robot:1", "key:alice"] {
        let output = server.iof(&["flag", "list", "--owner", owner]);
        assert_eq!(output.status.code(), Some(2), "{owner}");
        let sentence =
            format!("\"{owner}\" is not KIND:ID, with a kind of key, person, team or plugin");
        assert!(stderr(&output).contains(&sentence), "{}", stderr(&output));
    }
}

#[test]
fn each_device_filter_narrows_the_list() {
    let server = Server::start();
    for id in ["d-ok", "d-refused", "d-reverted"] {
        server.device(id);
    }
    server.runtime.block_on(async {
        for statement in [
            "UPDATE devices SET firmware_version = '2.0.0' WHERE id = 'd-ok'",
            "UPDATE devices SET hardware_revision = 'B' WHERE id = 'd-reverted'",
            "INSERT INTO device_flags
                 (device_id, flag, state, waiting_for_restart, revert_reason, revert_number)
             VALUES ('d-reverted', 'dark-mode', 'reverted', 0, 'reset', 1)",
        ] {
            sqlx::query(statement)
                .execute(&mut *test_database::connection(&server.pool).await)
                .await
                .unwrap();
        }
        sqlx::query(
            "INSERT INTO device_sets
                 (device_id, number, content_hash, bytes, key_id, refusal_reason)
             VALUES ('d-refused', 1, $1, $1, 1, 'signature')",
        )
        .bind(vec![0_u8; 32])
        .execute(&mut *test_database::connection(&server.pool).await)
        .await
        .unwrap();
    });
    server.ok(&["group", "create", "lab"]);
    server.ok(&["group", "set", "lab", "d-reverted"]);
    server.ok(&["field", "create", "device", "site"]);
    server.ok(&["device", "fields", "d-refused", "site=north"]);
    server.ok(&["flag", "create", "radio"]);
    server.ok(&["flag", "freeze", "radio"]);
    let keeps = "INSERT INTO frozen_devices SELECT project, flag, number, 'd-ok' FROM frozen_flags";
    server
        .runtime
        .block_on(async {
            let mut connection = test_database::connection(&server.pool).await;
            sqlx::query(keeps).execute(&mut *connection).await
        })
        .unwrap();

    for (option, value, expected) in [
        ("--health", "ok", "d-ok"),
        ("--health", "refused", "d-refused"),
        ("--health", "reverted", "d-reverted"),
        ("--firmware", "2.0.0", "d-ok"),
        ("--hardware", "B", "d-reverted"),
        ("--group", "lab", "d-reverted"),
        ("--where", "site=north", "d-refused"),
        ("--where", "firmware.version>=2", "d-ok"),
        ("--keeps", "radio", "d-ok"),
    ] {
        let answer = server.ok(&["device", "list", option, value]);
        assert_eq!(
            printed_column(&answer, "devices", "id"),
            [json!(expected)],
            "{option} {value}"
        );
    }
    let several = ["--firmware", "9.9.9", "--firmware", "2.0.0"];
    let answer = server.ok(&[&["device", "list"], &several[..]].concat());
    assert_eq!(printed_column(&answer, "devices", "id"), [json!("d-ok")]);
    let answer = server.ok(&[
        "device",
        "list",
        "--flag",
        "dark-mode",
        "--state",
        "reverted",
    ]);
    assert_eq!(
        printed_column(&answer, "devices", "id"),
        [json!("d-reverted")]
    );
    let answer = server.ok(&[
        "device",
        "list",
        "--flag",
        "dark-mode",
        "--state",
        "on-trial",
    ]);
    assert_eq!(answer["devices"], json!([]));
    server.ok(&["flag", "create", "dark-mode"]);
    assert_eq!(
        server.ok(&["flag", "reverts", "dark-mode"]),
        json!({
            "devices": 1,
            "reasons": {"reset": 1, "failure": 0, "lost_contact": 0, "not_given": 0},
            "firmware": [{"value": null, "devices": 1}],
            "hardware": [{"value": "B", "devices": 1}],
        })
    );
}

/// IOF-418.
#[test]
fn device_list_finds_the_silent_and_the_seen() {
    let server = Server::start();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let now = i64::try_from(now.as_millis()).unwrap();
    // Each is half a unit past the durations asked for.
    for (id, ago) in [
        ("minutes", 90_000),
        ("hours", 5_400_000),
        ("days", 129_600_000),
    ] {
        server.device(id);
        server.runtime.block_on(async {
            sqlx::query("UPDATE devices SET last_check_in = $1 WHERE id = $2")
                .bind(now - ago)
                .bind(id)
                .execute(&mut *test_database::connection(&server.pool).await)
                .await
                .unwrap();
        });
    }

    let cases: &[(&[&str], &[&str])] = &[
        (&["--silent-for", "1m"], &["days", "hours", "minutes"]),
        (&["--silent-for", "1h"], &["days", "hours"]),
        (&["--silent-for", "1d"], &["days"]),
        (&["--silent-for", "2d"], &[]),
        (&["--seen-within", "1m"], &[]),
        (&["--seen-within", "1h"], &["minutes"]),
        (&["--seen-within", "1d"], &["hours", "minutes"]),
        (&["--seen-within", "1d", "--silent-for", "1h"], &["hours"]),
        (
            &["--seen-within", "99999999d"],
            &["days", "hours", "minutes"],
        ),
    ];
    for (options, expected) in cases {
        let answer = server.ok(&[&["device", "list"], *options].concat());
        let found = printed_column(&answer, "devices", "id");
        assert_eq!(found, *expected, "{options:?}");
    }

    for duration in [
        "7",
        "0d",
        "+7d",
        "1.5h",
        "7w",
        "d",
        "99999999999999999d",
        "7 d",
        "7é",
    ] {
        let output = server.iof(&["device", "list", "--silent-for", duration]);
        assert_eq!(output.status.code(), Some(2), "{duration}");
        let sentence = "a duration is a whole number above 0 and m, h or d";
        assert!(stderr(&output).contains(sentence), "{}", stderr(&output));
    }
}

#[test]
fn group_key_and_person_lists_search_sort_and_page() {
    let server = Server::start();
    for name in ["lab-a", "lab-b", "other"] {
        server.ok(&["group", "create", name]);
    }
    for name in ["ci-a", "ci-b"] {
        server.ok(&["key", "create", name, "viewer"]);
    }
    for name in ["Ann", "Bo", "Joanna"] {
        server.signed_in(name, &[]);
    }

    let cases = [
        ("group", "groups", "lab", ["lab-b", "lab-a"]),
        ("key", "keys", "ci", ["ci-b", "ci-a"]),
        ("person", "people", "ann", ["Joanna", "Ann"]),
    ];
    for (noun, list, search, [first, second]) in cases {
        let args = [
            noun, "list", "--search", search, "--sort", "-name", "--limit", "1",
        ];
        assert_eq!(
            printed_pages(&server, &args, list, "name"),
            [[json!(first)], [json!(second)]],
            "{noun}"
        );
        assert_eq!(server.ok(&args)["total"], 2, "{noun}");
    }
    // One key or one person, by its ID.
    for (noun, list, id, name) in [
        ("key", "keys", "2", "ci-a"),
        ("person", "people", "2", "Bo"),
    ] {
        let found = printed_column(&server.ok(&[noun, "list", "--id", id]), list, "name");
        assert_eq!(found, [json!(name)], "{noun}");
    }
    server.ok(&["key", "revoke", "2", "--yes"]);
    let cases: &[(&[&str], &str)] = &[
        (&["--revoked"], "ci-a"),
        (&["--revoked", "true"], "ci-a"),
        (&["--revoked", "false"], "ci-b"),
        (&["--revoked", "--sort", "-name"], "ci-a"),
    ];
    for (options, name) in cases {
        let args = [&["key", "list", "--search", "ci"], *options].concat();
        let found = printed_column(&server.ok(&args), "keys", "name");
        assert_eq!(found, [json!(name)], "{options:?}");
    }
}

#[test]
fn change_log_show_searches_filters_sorts_and_pages() {
    let server = Server::start();
    server.ok(&["flag", "create", "dark-mode"]);
    server.ok(&["group", "create", "lab"]);
    server.ok(&["flag", "disable", "dark-mode"]);

    let cases: &[(&[&str], &[&str])] = &[
        (
            &["--flag", "dark-mode", "--sort", "-id"],
            &["disable_flag", "create_flag"],
        ),
        (&["--action", "create_group"], &["create_group"]),
        (&["--by", "nobody"], &[]),
        (&["--by-kind", "key", "--by-id", "999999"], &[]),
        (&["--search", "lab"], &["create_group"]),
        (&["--limit", "1"], &["create_flag"]),
    ];
    for (options, expected) in cases {
        let answer = server.ok(&[&["change-log", "show"], *options].concat());
        let expected: Vec<Value> = expected.iter().map(|action| json!(action)).collect();
        assert_eq!(
            printed_column(&answer, "entries", "action"),
            expected,
            "{options:?}"
        );
    }
    let args = ["change-log", "show", "--sort", "-id", "--limit", "2"];
    assert_eq!(
        printed_pages(&server, &args, "entries", "action"),
        [
            vec![json!("disable_flag"), json!("create_group")],
            vec![json!("create_flag")]
        ]
    );
}

#[test]
fn a_holder_of_the_change_log_is_given_by_kind_and_id_together() {
    let server = Server::start();

    for options in [&["--by-kind", "key"][..], &["--by-id", "1"]] {
        let output = server.iof(&[&["change-log", "show"], options].concat());

        assert_eq!(output.status.code(), Some(2), "{options:?}");
        assert!(stderr(&output).contains("required"), "{}", stderr(&output));
    }
}

#[test]
fn a_list_parameter_the_server_refuses_exits_1() {
    let server = Server::start();

    let output = server.iof(&["device", "list", "--sort", "name"]);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stdout, b"");
    assert!(
        stderr(&output).contains("this list sorts by id, first_check_in or last_check_in"),
        "{}",
        stderr(&output)
    );
}

// Guides: IOF-397, IOF-399.

/// What `iof docs` prints with `environment` and nothing else: its exit code, stdout and
/// stderr.
fn docs(environment: &[(&str, &str)], args: &[&str]) -> (Option<i32>, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_iof"))
        .arg("docs")
        .args(args)
        .env_clear()
        .envs(environment.iter().copied())
        .output()
        .unwrap();
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn iof_docs_reads_iofs_guides_with_no_server_and_says_it_could_not_reach_one() {
    let (code, listed, said) = docs(&[], &[]);
    assert_eq!(code, Some(0), "{said}");
    for guide in iof_guides::all() {
        assert!(
            listed
                .lines()
                .any(|line| line.trim_start().starts_with(&format!("{} ", guide.name))),
            "{} is not listed: {listed}",
            guide.name
        );
    }
    assert!(!listed.contains("plugins' guides:"), "{listed}");
    assert!(said.contains("no server is set"), "{said}");

    let down = [("IOF_SERVER", "http://127.0.0.1:9"), ("IOF_KEY", "a-key")];
    let (code, again, said) = docs(&down, &[]);
    assert_eq!(code, Some(0), "{said}");
    assert_eq!(again, listed);
    assert!(
        said.contains("could not reach the server at http://127.0.0.1:9"),
        "{said}"
    );

    // Every guide prints as this version has it, each link to another as its command.
    for guide in iof_guides::all() {
        let (code, printed, said) = docs(&[], &[guide.name]);
        assert_eq!(code, Some(0), "{}: {said}", guide.name);
        assert!(printed.starts_with(guide.source.lines().next().unwrap()));
    }
    let (_, printed, _) = docs(&[], &["esp-idf"]);
    assert!(printed.contains("](<iof docs firmware>)"), "{printed}");

    let (code, found, _) = docs(&[], &["search", "NVS_FLASH", "sdkconfig"]);
    assert_eq!(code, Some(0));
    assert!(
        found.starts_with("esp-idf: Add IoF to an ESP-IDF firmware\n"),
        "{found}"
    );
    assert_eq!(found.matches(" firmware\n").count(), 1, "{found}");
    assert!(found.contains("nvs_flash_init"), "{found}");

    let (code, _, said) = docs(&[], &["no-such-guide"]);
    assert_eq!(code, Some(2));
    assert!(said.contains("no guide named \"no-such-guide\""), "{said}");
}

#[test]
fn iof_docs_lists_iofs_guides_under_their_groups_in_order() {
    let (code, listed, said) = docs(&[], &[]);
    assert_eq!(code, Some(0), "{said}");
    // Each heading, at the start of a line, with the guides under it up to the next.
    let mut under: Vec<(String, Vec<String>)> = Vec::new();
    for line in listed.lines().skip(1) {
        if line.is_empty() {
            continue;
        }
        match line.strip_prefix("  ") {
            Some(guide) => under
                .last_mut()
                .expect("a guide is under a heading")
                .1
                .push(guide.split_whitespace().next().unwrap().to_owned()),
            None => under.push((line.to_owned(), Vec::new())),
        }
    }
    let headings: Vec<&str> = under
        .iter()
        .map(|(heading, _)| heading.split(':').next().unwrap())
        .collect();
    assert_eq!(
        headings,
        [
            "Learn IoF",
            "Operate a fleet",
            "Run the server",
            "Add to firmware",
            "Connect devices",
            "Extend IoF",
            "Migrate",
        ],
        "{listed}"
    );
    for (group, (heading, guides)) in iof_guides::Group::ALL.iter().zip(&under) {
        assert_eq!(*heading, format!("{}: {}", group.name(), group.about()));
        let ours: Vec<&str> = iof_guides::all()
            .iter()
            .filter(|guide| guide.group() == *group)
            .map(|guide| guide.name)
            .collect();
        assert_eq!(guides, &ours, "{listed}");
    }
    for (group, (_, guides)) in iof_guides::Group::ALL.iter().zip(&under) {
        if let Some(start) = group.start() {
            assert_eq!(guides.first(), Some(&start.name.to_owned()), "{listed}");
        }
    }
    assert_eq!(under[0].1[0], "tour", "{listed}");

    let (code, found, _) = docs(&[], &["search", "golioth"]);
    assert_eq!(code, Some(0));
    assert!(
        found.starts_with("migrate-from-golioth: Migrate from Golioth\n"),
        "{found}"
    );
    let (code, _, said) = docs(&[], &["hardware-tests"]);
    assert_eq!(code, Some(2), "{said}");
    assert!(said.contains("no guide named \"hardware-tests\""), "{said}");
}

#[test]
fn iof_docs_lists_reads_and_searches_the_projects_plugins_guides_with_a_server() {
    let server = Server::start();
    let admin = server.system_admin();
    let root = |args: &[&str]| answer(server.as_key(&admin, None, args));
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("probe.wasm");
    std::fs::write(&file, component("probe")).unwrap();
    root(&["plugin", "install", file.to_str().unwrap()]);
    root(&["plugin", "grant", "probe", "--in-project", "default"]);
    let reach = [
        ("IOF_SERVER", server.url.as_str()),
        ("IOF_KEY", server.key.as_str()),
    ];

    let (code, listed, said) = docs(&reach, &[]);
    assert_eq!((code, said.as_str()), (Some(0), ""));
    let (_, theirs) = listed
        .split_once("The project's plugins' guides:\n")
        .unwrap();
    assert!(theirs.trim_start().starts_with("probe "), "{listed}");
    assert!(theirs.contains("The probe plugin"), "{listed}");

    let (code, read, _) = docs(&reach, &["probe"]);
    assert_eq!(code, Some(0));
    assert!(read.starts_with("# The probe plugin\n"), "{read}");
    assert!(read.contains("](<iof docs plugins>)"), "{read}");
    assert!(read.contains("Before]52;c;cHJvYmU=\tafter\n"), "{read}");

    let (_, found, _) = docs(&reach, &["search", "quasarbloom"]);
    assert!(
        found.starts_with("probe (a plugin's): The probe plugin\n"),
        "{found}"
    );

    root(&["plugin", "delete", "probe", "--yes"]);
    let (_, listed, _) = docs(&reach, &[]);
    assert!(!listed.contains("plugins' guides"), "{listed}");
    let (code, _, said) = docs(&reach, &["probe"]);
    assert_eq!(code, Some(1), "{said}");
}

// Standing exclusions: IOF-400.

#[test]
fn standing_exclusion_add_and_remove_say_what_they_do_to_devices_and_need_yes() {
    let server = Server::start();
    for flag in ["dark-mode", "night-mode"] {
        server.ok(&["flag", "create", flag]);
        server.ok(&["flag", "set", flag, "on"]);
    }
    server.declares("d1", "1.0.0", &["dark-mode", "night-mode"]);
    server.warned(&["flag", "close", "night-mode", "--kept"]);
    server.ok(&["group", "create", "lab"]);
    server.ok(&["group", "set", "lab", "d1"]);
    let why = "the lab runs no new behaviour";
    let add = ["standing-exclusion", "add", "lab", "--why", why];
    let before = server.last();

    let preview = server.ok(&[&add[..], &["--dry-run"]].concat());
    assert_eq!(
        (&preview["group"], &preview["devices"]),
        (&json!("lab"), &json!(1))
    );
    assert_eq!(preview["flags"][1]["closed_as_kept"], true, "{preview}");
    assert_eq!(server.last(), before);

    let says = "iof: this makes group \"lab\" a standing exclusion, which holds every flag off \
                on its 1 device\n  \
                flag \"dark-mode\": turns it off for 1 device; then kept off by: standing \
                exclusion \"lab\" (1); on and not yet reported: 1 device; declared by 1 device, \
                on firmware 1.0.0 (1)\n  \
                flag \"night-mode\", closed as kept: turns it off for 1 device; then kept off \
                by: standing exclusion \"lab\" (1); on and not yet reported: 1 device; declared \
                by 1 device, on firmware 1.0.0 (1)\n  \
                closed as kept: night-mode; a flag closed as kept stays off on these devices \
                only while their firmware still has the flag's check: firmware that drops it \
                runs the behaviour whatever IoF says";
    let refused = server.iof(&add);
    assert_eq!(refused.status.code(), Some(2));
    assert_eq!(
        stderr(&refused),
        format!("{says}\nrun it again with --yes to do it\n")
    );
    assert_eq!(server.last(), before);

    let added = server.iof(&[&add[..], &["--yes"]].concat());
    assert_eq!(added.status.code(), Some(0), "{added:?}");
    assert_eq!(stderr(&added), format!("{says}\n"));
    let printed: Value = serde_json::from_slice(&added.stdout).unwrap();
    assert_eq!(
        printed,
        json!({"group": "lab", "why": why, "added_by": "alice", "added_at": NOW})
    );
    assert_eq!(
        server.last(),
        (
            "add_standing_exclusion".to_owned(),
            json!({"group": "lab", "why": why})
        )
    );
    // night-mode is closed as kept already, so only dark-mode is kept open.
    let mut listed = printed.clone();
    listed["devices"] = json!(1);
    listed["keeps_open"] = json!(1);
    assert_eq!(
        server.ok(&["standing-exclusion", "list"]),
        json!({"standing_exclusions": [listed], "devices": 1})
    );
    assert_eq!(
        server.ok(&["flag", "status", "dark-mode"])["standing"],
        json!([{"by": "standing", "group": "lab", "devices": 1}])
    );

    let remove = ["standing-exclusion", "remove", "lab"];
    let preview = server.ok(&[&remove[..], &["--dry-run"]].concat());
    assert_eq!(preview["flags"][0]["effect"]["turns_on"], 1, "{preview}");
    let says = "iof: this removes standing exclusion \"lab\", so each flag's settings decide \
                again for its 1 device\n  \
                flag \"dark-mode\": turns it on for 1 device; now kept off by: standing \
                exclusion \"lab\" (1); declared by 1 device, on firmware 1.0.0 (1)\n  \
                flag \"night-mode\", closed as kept: turns it on for 1 device; now kept off by: \
                standing exclusion \"lab\" (1); declared by 1 device, on firmware 1.0.0 (1)\n  \
                each flag it turns on is put to the decision hooks";
    let refused = server.iof(&remove);
    assert_eq!(refused.status.code(), Some(2));
    assert_eq!(
        stderr(&refused),
        format!("{says}\nrun it again with --yes to do it\n")
    );
    assert_eq!(server.warned(&remove), format!("{says}\n"));
    assert_eq!(
        server.last(),
        (
            "remove_standing_exclusion".to_owned(),
            json!({"group": "lab", "why": why})
        )
    );
    assert_eq!(
        server.ok(&["standing-exclusion", "list"]),
        json!({"standing_exclusions": [], "devices": 0})
    );
    let gone = server.iof(&[&remove[..], &["--yes"]].concat());
    assert_eq!(gone.status.code(), Some(1));
    assert!(
        stderr(&gone).contains("(404): the group \"lab\" is not a standing exclusion"),
        "{}",
        stderr(&gone)
    );
}

#[test]
fn standing_exclusion_add_needs_a_note_of_why() {
    let server = Server::start();
    server.ok(&["group", "create", "lab"]);
    let output = server.iof(&["standing-exclusion", "add", "lab", "--yes"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("--why"), "{}", stderr(&output));
    assert_eq!(
        server.ok(&["standing-exclusion", "list"]),
        json!({"standing_exclusions": [], "devices": 0})
    );
}

#[test]
fn standing_exclusion_add_by_an_editor_is_refused_with_exit_1() {
    let server = Server::start();
    server.ok(&["group", "create", "lab"]);
    let editor = server.ok(&["key", "create", "olga", "editor"]);
    let key = editor["key"].as_str().unwrap();

    for args in [
        &[
            "standing-exclusion",
            "add",
            "lab",
            "--why",
            "no new behaviour",
            "--yes",
        ][..],
        &[
            "standing-exclusion",
            "add",
            "lab",
            "--why",
            "no new behaviour",
            "--dry-run",
        ],
    ] {
        let output = server.as_key(key, None, args);
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        let said = stderr(&output);
        assert!(
            said.starts_with("iof: the server refused the request (403): ")
                && said.contains("standing-exclusions.manage"),
            "{said}"
        );
    }
    assert_eq!(
        answer(server.as_key(key, None, &["standing-exclusion", "list"])),
        json!({"standing_exclusions": [], "devices": 0})
    );
}

/// IOF-407: `iof field edit` changes any part of a field, and tells what it turns on or off
/// before it does it.
#[test]
fn a_field_is_edited_and_what_that_does_to_flags_is_confirmed() {
    let server = Server::start();
    server.ok(&["flag", "create", "dark-mode"]);
    server.declares("d1", "1.0.0", &["dark-mode"]);
    server.ok(&["field", "create", "device", "tier"]);
    server.ok(&["group", "create", "vips"]);
    server.ok(&["group", "match", "vips", "tier=vip"]);
    server.ok(&["flag", "set", "dark-mode", "on"]);
    server.ok(&["flag", "set", "dark-mode", "off", "--group", "vips"]);

    let marking = [
        "field",
        "edit",
        "device",
        "tier",
        "--connector",
        "--must-be-known",
    ];
    let dry: Vec<&str> = marking.into_iter().chain(["--dry-run"]).collect();
    let counted = server.ok(&dry);
    assert_eq!(counted["devices"], 1);
    assert_eq!(counted["flags"][0]["effect"]["turns_off"], 1);
    let output = server.iof(&marking);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        stderr(&output),
        "iof: this edits the field \"tier\", which changes 1 device\n  flag \"dark-mode\": turns \
         it off for 1 device; then kept off by: no value for a field that must be known (1); on \
         and not yet reported: 1 device; declared by 1 device, on firmware 1.0.0 (1)\nrun it again with --yes to do it\n"
    );
    let told = server.warned(&marking);
    assert!(told.contains("turns it off for 1 device"), "{told}");
    server.ok(&[
        "field",
        "edit",
        "device",
        "tier",
        "--name",
        "plan",
        "--as-version",
        "--makes-groups",
        "--max-groups",
        "4",
    ]);
    assert_eq!(
        server.ok(&["field", "list"]),
        json!({"device": ["plan"], "flag": [], "versions": ["plan"], "connector": ["plan"],
               "must_be_known": ["plan"], "makes_groups": {"plan": {"max_groups": 4}}})
    );
    server.ok(&["field", "edit", "device", "plan", "--no-max-groups"]);
    let told = server.warned(&[
        "field",
        "edit",
        "device",
        "plan",
        "--operators",
        "--as-text",
        "--may-be-unknown",
        "--makes-no-groups",
    ]);
    assert!(told.contains("turns it on for 1 device"), "{told}");
    assert_eq!(
        server.ok(&["field", "list"]),
        json!({"device": ["plan"], "flag": []})
    );
}

/// IOF-401: `--choice` gives a field its choices, `iof field edit` changes them or takes
/// them off, `iof field list` shows them, and a refused value or list says the server's why.
#[test]
fn field_choices_are_given_listed_changed_and_taken_off_and_a_refusal_says_why() {
    let server = Server::start();
    server.device("pump-3");

    assert_eq!(
        server.ok(&[
            "field", "create", "device", "tier", "--choice", "standard", "--choice", "vip",
        ]),
        json!({"on": "device", "name": "tier", "choices": ["standard", "vip"]})
    );
    server.ok(&["field", "create", "flag", "state"]);
    assert_eq!(
        server.ok(&[
            "field", "edit", "flag", "state", "--choice", "open", "--choice", "done",
        ]),
        Value::Null
    );
    assert_eq!(
        server.last(),
        (
            "edit_field".to_owned(),
            json!({"on": "flag", "name": "state",
                   "before": {"on": "flag", "name": "state"},
                   "after": {"on": "flag", "name": "state", "choices": ["open", "done"]}})
        )
    );
    assert_eq!(
        server.ok(&["field", "list"]),
        json!({"device": ["tier"], "flag": ["state"],
               "choices": {"device": {"tier": ["standard", "vip"]},
                           "flag": {"state": ["open", "done"]}}})
    );
    server.ok(&["device", "fields", "pump-3", "tier=vip"]);

    for (args, why, code) in [
        (
            &["device", "fields", "pump-3", "tier=gold"][..],
            "iof: the server refused the request (400): \"gold\" is not one of the choices of \
             the field \"tier\": \"standard\", \"vip\"\n",
            1,
        ),
        (
            &["field", "edit", "device", "tier", "--choice", "standard"][..],
            "iof: the server refused the request (409): the device field \"tier\" has values \
             outside these choices: \"vip\"; change them first\n",
            1,
        ),
        (
            &["field", "edit", "device", "tier"][..],
            "iof: say what to change of the field: see iof field edit --help\n",
            2,
        ),
    ] {
        let output = server.iof(args);
        assert_eq!(output.status.code(), Some(code), "{args:?}");
        assert_eq!(stderr(&output), why);
    }
    let output = server.iof(&[
        "field",
        "create",
        "device",
        "channel",
        "--reported",
        "--choice",
        "beta",
    ]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("cannot be used with"),
        "{}",
        stderr(&output)
    );

    server.ok(&["field", "edit", "device", "tier", "--any-value"]);
    server.ok(&["device", "fields", "pump-3", "tier=gold"]);
    assert_eq!(
        server.ok(&["field", "list"])["choices"],
        json!({"flag": {"state": ["open", "done"]}})
    );
}
