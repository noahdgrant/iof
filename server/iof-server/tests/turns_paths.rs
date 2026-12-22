//! The paths beside check-ins that turns by project keep right on PostgreSQL (IOF-408): a
//! freeze, a decision hook's "changed since", the versions of counts, sign-in, a forgotten
//! plugin's events and the names of system admin keys. See "Risky paths" in
//! `design/server/decisions/2026-12-21-turns-by-project-and-refusing-overload.md`.
//!
//! Each test holds a lock from a connection of its own at a named point, sees the server
//! wait there, and lets it through, so the interleaving is the test's and not the timing's.
//! A second copy is a second host on the same database, with a pool of its own. Each runs
//! when `IOF_TEST_POSTGRES` is set.

use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use axum::http::{Method, StatusCode};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Value, json};
use sqlx::AnyConnection;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};

use iof_protocol::flag_set::listed_on;
use iof_protocol::report::{Declared, Full, Report};
use iof_server::config::{Mapping, SignerConfig};
use iof_server::database::locks::{INSTALL, LOCKS, PROJECTS};
use iof_server::database::{self, Pool};
use iof_server::keys::{self, Kind};
use iof_server::oidc::Identity;
use iof_server::people;
use iof_server::roles::Role;
use iof_server::sets::check_in;
use iof_server::signer::{Credential, ServiceSigner, Signer};
use iof_server_test_support::database as test_database;

use iof_server_test_support::database::{run, waiting, waiting_in};

// The support is shared with the tests of plugins, which use all of it.
#[allow(dead_code)]
#[path = "support/plugins.rs"]
mod support;
use support::Install;

/// How long a test waits for what should happen, however loaded the machine.
const PATIENCE: Duration = Duration::from_secs(60);

/// A full report of `device` declaring `flags`.
fn declaring(device: &str, flags: &[&str]) -> Report {
    Report {
        version: (1, 0),
        device_id: device.to_owned(),
        sequence: 1,
        take: None,
        held_set: None,
        full: Some(Full {
            firmware_version: "1.0.0".to_owned(),
            hardware_revision: "A".to_owned(),
            declared: flags
                .iter()
                .map(|name| Declared {
                    name: (*name).to_owned(),
                    restart: false,
                })
                .collect(),
        }),
        states: Vec::new(),
        refusal: None,
        key_ids: Some(vec![1]),
        fields: None,
    }
}

fn signer(install: &Install) -> Signer {
    let key = install.dir.path().join("signing.pem");
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
    Signer::open(&SignerConfig::File {
        path: key,
        key_id: 1,
    })
    .unwrap()
}

/// `device` of `project` checks in on `pool` with `report`, signed by the install's key.
async fn checks_in(
    install: &Install,
    pool: &iof_server::database::Pool,
    project: &str,
    report: Report,
) {
    let now = install.now.load(Ordering::SeqCst);
    let device = report.device_id.clone();
    check_in(
        pool,
        Some(&signer(install)),
        project,
        &device,
        Some(&report),
        now,
    )
    .await
    .unwrap();
}

/// The install, a second copy of it and a connection of the test's own that holds locks,
/// or `None` on SQLite.
async fn copies() -> Option<(Install, Install, AnyConnection)> {
    let install = Install::new().await;
    let holder = test_database::holder(&install.pool).await?;
    let other = install.restarted().await;
    Some((install, other, holder))
}

async fn finished<T>(task: tokio::task::JoinHandle<T>) -> T {
    tokio::time::timeout(PATIENCE, task).await.unwrap().unwrap()
}

/// A service faked at the network that holds each call until the test answers it: every
/// call sends the test a sender, and the service answers `held` when the test sends on it.
/// A signing service's `GET /keys` is answered at once, with key 1.
async fn held_service(held: String) -> (String, mpsc::UnboundedReceiver<oneshot::Sender<()>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (calls, waiting) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            tokio::spawn(answer(stream, calls.clone(), held.clone()));
        }
    });
    (url, waiting)
}

/// A signing service whose sign calls the test holds, as [`held_service`] does.
async fn held_signer(
    dir: &std::path::Path,
) -> (Signer, mpsc::UnboundedReceiver<oneshot::Sender<()>>) {
    let signature = format!(r#"{{"signature": "{}"}}"#, BASE64.encode([0xab; 64]));
    let (url, held) = held_service(signature).await;
    let credential = dir.join("signer.credential");
    std::fs::write(&credential, "secret").unwrap();
    std::fs::set_permissions(&credential, std::fs::Permissions::from_mode(0o600)).unwrap();
    let signer = ServiceSigner::new(
        &url,
        Credential::read(&credential).unwrap(),
        Duration::from_secs(3600),
        Duration::ZERO,
    )
    .unwrap();
    (Signer::Service(signer), held)
}

/// Answers one call to a held service, then closes the connection.
async fn answer(
    stream: TcpStream,
    calls: mpsc::UnboundedSender<oneshot::Sender<()>>,
    held: String,
) {
    let mut stream = BufReader::new(stream);
    let mut request_line = String::new();
    stream.read_line(&mut request_line).await.unwrap();
    let mut length = 0;
    loop {
        let mut line = String::new();
        stream.read_line(&mut line).await.unwrap();
        if line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; length];
    stream.read_exact(&mut body).await.unwrap();
    let body = if request_line.starts_with("GET /keys") {
        r#"{"keys": [{"id": 1}]}"#.to_owned()
    } else {
        let (answer, answered) = oneshot::channel();
        calls.send(answer).unwrap();
        if answered.await.is_err() {
            return;
        }
        held
    };
    let response = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\
         connection: close\r\n\r\n{body}",
        body.len()
    );
    stream
        .get_mut()
        .write_all(response.as_bytes())
        .await
        .unwrap();
}

/// The next call held at a held service.
async fn signing(held: &mut mpsc::UnboundedReceiver<oneshot::Sender<()>>) -> oneshot::Sender<()> {
    tokio::time::timeout(PATIENCE, held.recv())
        .await
        .unwrap()
        .unwrap()
}

async fn number(holder: &mut AnyConnection, sql: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
        .fetch_one(holder)
        .await
        .unwrap()
}

/// IOF-53, IOF-408: a freeze begins and takes effect while check-ins of its project and of
/// another have decided and wait to store. The one of its project decided before it is not
/// stored and decides again, under the freeze; the other project's is stored as decided.
#[tokio::test]
async fn a_set_decided_before_a_freeze_is_not_stored_after_it_and_another_projects_is() {
    let Some((install, _other, mut holder)) = copies().await else {
        return;
    };
    install.flag("radio").await;
    let on = Some(json!({"value": "on"}));
    install
        .ok(Method::PUT, "/v1/flags/radio/settings/all", on)
        .await;
    checks_in(
        &install,
        &install.pool,
        "default",
        declaring("d1", &["radio"]),
    )
    .await;
    let (signer, mut held) = held_signer(install.dir.path()).await;
    let signer = Arc::new(signer);
    let deciding = |project: &'static str, device: &'static str| {
        let (pool, signer) = (install.pool.clone(), signer.clone());
        let now = install.now.load(Ordering::SeqCst);
        tokio::spawn(async move {
            let report = declaring(device, &["radio"]);
            check_in(&pool, Some(&signer), project, device, Some(&report), now)
                .await
                .unwrap()
        })
    };

    // Both have decided and wait for their signatures.
    let ours = deciding("default", "d2");
    let first = signing(&mut held).await;
    let theirs = deciding("lab", "l1");
    let second = signing(&mut held).await;
    let frozen = install
        .ok(Method::PUT, "/v1/flags/radio/freeze", None)
        .await;
    assert_eq!(frozen, json!({"devices": 1}));
    first.send(()).unwrap();
    second.send(()).unwrap();
    // The one decided before the freeze decides again, and is signed again.
    signing(&mut held).await.send(()).unwrap();
    finished(ours).await;
    finished(theirs).await;

    assert!(held.try_recv().is_err(), "a fourth signature was asked for");
    let freeze = number(
        &mut holder,
        "SELECT number FROM frozen_flags WHERE flag = 'radio'",
    )
    .await;
    let (stored, bytes): (i64, Vec<u8>) =
        sqlx::query_as("SELECT number, bytes FROM device_sets WHERE device_id = 'd2'")
            .fetch_one(&mut holder)
            .await
            .unwrap();
    assert!(
        stored > freeze,
        "{stored} is not after the freeze's {freeze}"
    );
    assert_eq!(listed_on(&bytes, "radio").unwrap(), None);
    let theirs = number(
        &mut holder,
        "SELECT count(*) FROM device_sets WHERE project = 'lab' AND device_id = 'l1'",
    )
    .await;
    assert_eq!(theirs, 1);
}

/// IOF-53, IOF-408: two check-ins of one device on two copies decide one after the other
/// and wait for their signatures, and the later decision's comes back first. It is
/// stored; the earlier one, numbered lower, is not, and its check-in offers the later set.
#[tokio::test]
async fn the_later_decision_of_a_device_is_stored_whichever_signature_comes_first() {
    let Some((install, other, mut holder)) = copies().await else {
        return;
    };
    for flag in ["radio", "dial"] {
        install.flag(flag).await;
        install.set_all(flag, "on").await;
    }
    checks_in(
        &install,
        &install.pool,
        "default",
        declaring("d", &["radio"]),
    )
    .await;
    let (signer, mut held) = held_signer(install.dir.path()).await;
    let signer = Arc::new(signer);
    let deciding = |pool: &Pool, flags: &'static [&'static str], sequence: u64| {
        let (pool, signer) = (pool.clone(), signer.clone());
        let now = install.now.load(Ordering::SeqCst);
        tokio::spawn(async move {
            let mut report = declaring("d", flags);
            report.sequence = sequence;
            check_in(&pool, Some(&signer), "default", "d", Some(&report), now)
                .await
                .unwrap()
                .unwrap()
        })
    };

    let earlier = deciding(&install.pool, &["dial"], 2);
    let first = signing(&mut held).await;
    let later = deciding(&other.pool, &["dial", "radio"], 3);
    let second = signing(&mut held).await;
    second.send(()).unwrap();
    let later = finished(later).await;
    first.send(()).unwrap();
    let earlier = finished(earlier).await;

    assert!(held.try_recv().is_err(), "a third signature was asked for");
    let (stored, bytes): (i64, Vec<u8>) =
        sqlx::query_as("SELECT number, bytes FROM device_sets WHERE device_id = 'd'")
            .fetch_one(&mut holder)
            .await
            .unwrap();
    let last = number(&mut holder, "SELECT last_value FROM set_numbers").await;
    assert_eq!(stored, last);
    assert_eq!(bytes, later);
    assert_eq!(earlier, later);
    assert_eq!(listed_on(&bytes, "radio").unwrap(), Some(Vec::new()));
}

/// IOF-53: a new install on PostgreSQL numbers its first set from the clock, as SQLite
/// does, so a device that holds a number from an install before it takes the new sets.
#[tokio::test]
async fn a_new_installs_first_set_is_numbered_from_the_clock() {
    let before = iof_server::api::system_time();
    let Some((install, _other, mut holder)) = copies().await else {
        return;
    };
    checks_in(&install, &install.pool, "default", declaring("d", &[])).await;

    let first = number(
        &mut holder,
        "SELECT number FROM device_sets WHERE device_id = 'd'",
    )
    .await;
    assert!(first > before, "{first} is before the clock's {before}");
}

/// IOF-53: a freeze that takes effect before the install has built any set outdates no
/// set built after it: the first device to check in gets its set.
#[tokio::test]
async fn a_freeze_before_any_set_leaves_the_first_set_stored() {
    let Some((install, _other, mut holder)) = copies().await else {
        return;
    };
    install.flag("radio").await;
    install.set_all("radio", "on").await;
    let frozen = install
        .ok(Method::PUT, "/v1/flags/radio/freeze", None)
        .await;
    assert_eq!(frozen, json!({"devices": 0}));

    let report = declaring("d", &["radio"]);
    let now = install.now.load(Ordering::SeqCst);
    let set = check_in(
        &install.pool,
        Some(&signer(&install)),
        "default",
        "d",
        Some(&report),
        now,
    )
    .await
    .unwrap();

    let outdated = number(
        &mut holder,
        "SELECT outdated_through FROM projects WHERE name = 'default'",
    )
    .await;
    let (stored, bytes): (i64, Vec<u8>) =
        sqlx::query_as("SELECT number, bytes FROM device_sets WHERE device_id = 'd'")
            .fetch_one(&mut holder)
            .await
            .unwrap();
    assert!(stored > outdated, "{stored} is not after {outdated}");
    assert_eq!(set, Some(bytes));
}

/// A decision hook of the default project that allows each change once the test lets it.
async fn hook(install: &Install) -> mpsc::UnboundedReceiver<oneshot::Sender<()>> {
    let (url, held) = held_service(r#"{"allow": true}"#.to_owned()).await;
    let body = json!({"url": url, "timeout_ms": 60_000, "on_no_answer": "deny"});
    install
        .ok(Method::POST, "/v1/decision-hooks", Some(body))
        .await;
    held
}

/// IOF-408: a change waits for its decision hook with no turn. Another project's change log
/// entries committing meanwhile, in an order that is not their IDs', leave it alone; a
/// change of its own project meanwhile has it refused.
#[tokio::test]
async fn a_hooks_change_since_counts_its_own_projects_changes_alone() {
    let Some((install, other, mut entry)) = copies().await else {
        return;
    };
    for flag in ["f", "g"] {
        install.flag(flag).await;
    }
    let mut asked = hook(&install).await;
    // An entry of the lab project given its ID now, and committed after a later one.
    run(
        &mut entry,
        "BEGIN; INSERT INTO change_log (at, key_name, action, detail, project)
         VALUES (1, 'test', 'set_setting', '{\"flag\": \"f\"}', 'lab')",
    )
    .await;

    let on = Some(json!({"value": "on"}));
    let deciding = install.send(Method::PUT, "/v1/flags/f/settings/all", on.clone());
    let meanwhile = async {
        let decision = signing(&mut asked).await;
        let body = Some(json!({"name": "f"}));
        let made = other
            .call(&other.root, "lab", Method::POST, "/v1/flags", body)
            .await;
        assert_eq!(made.0, StatusCode::CREATED, "{}", made.1);
        let path = "/v1/flags/f/settings/all";
        let set = other
            .call(&other.root, "lab", Method::PUT, path, on.clone())
            .await;
        assert!(set.0.is_success(), "{}", set.1);
        run(&mut entry, "COMMIT").await;
        decision.send(()).unwrap();
    };
    let ((status, answer), ()) = tokio::join!(deciding, meanwhile);
    assert!(status.is_success(), "{status} {answer}");

    let deciding = install.send(Method::PUT, "/v1/flags/g/settings/all", on.clone());
    let meanwhile = async {
        let decision = signing(&mut asked).await;
        let (status, answer) = other.send(Method::PUT, "/v1/flags/g/disable", None).await;
        assert!(status.is_success(), "{answer}");
        decision.send(()).unwrap();
    };
    let ((status, answer), ()) = tokio::join!(deciding, meanwhile);
    assert_eq!(status, StatusCode::CONFLICT, "{answer}");
    assert_eq!(
        answer["error"],
        "the flag \"g\" changed while its decision hooks were deciding; try again"
    );
}

/// What the flag list counts of `f`.
async fn counted(install: &Install) -> Value {
    let listed = install.ok(Method::GET, "/v1/flags?counts=true", None).await;
    listed["flags"]
        .as_array()
        .unwrap()
        .iter()
        .find(|flag| flag["name"] == "f")
        .unwrap()["counts"]
        .clone()
}

/// A change of the default project that turns `f` on for every device, given its change
/// log ID on `connection` and not committed.
const TURNS_F_ON: &str = "BEGIN;
    INSERT INTO settings (project, flag, scope, scope_id, value)
        VALUES ('default', 'f', 'all', '', 'on');
    INSERT INTO change_log (at, key_name, action, detail, project)
        VALUES (1, 'test', 'set_setting', '{\"flag\": \"f\"}', 'default')";

/// IOF-408: counts shared by a version are counted again once a change of their project
/// commits, even one whose ID is below another project's change committed before it.
#[tokio::test]
async fn flag_counts_are_counted_again_after_their_projects_change_whatever_its_id() {
    let Some((install, other, mut holder)) = copies().await else {
        return;
    };
    install.flag("f").await;
    checks_in(&install, &install.pool, "default", declaring("d1", &["f"])).await;
    let before = counted(&install).await;

    run(&mut holder, TURNS_F_ON).await;
    let made = other
        .call(
            &other.root,
            "lab",
            Method::POST,
            "/v1/flags",
            Some(json!({"name": "g"})),
        )
        .await;
    assert_eq!(made.0, StatusCode::CREATED);
    assert_eq!(counted(&install).await, before);
    run(&mut holder, "COMMIT").await;

    let after = counted(&install).await;
    assert_ne!(after, before, "the change is not counted: {after}");
}

/// IOF-320, IOF-408: an import's counts started before a change of their project commits,
/// whose ID is below another project's change committed before them, are counted again.
#[tokio::test]
async fn import_counts_are_counted_again_after_their_projects_change_whatever_its_id() {
    let Some((install, other, mut holder)) = copies().await else {
        return;
    };
    let mut groups = test_database::holder(&install.pool).await.unwrap();
    install.flag("f").await;
    checks_in(&install, &install.pool, "default", declaring("d1", &["f"])).await;
    let file = json!({"version": 1, "flags": [{"name": "f", "settings": {"all_devices": "on"}}]});
    let counts = "/v1/import/preview/counts";
    let turns_on = |counts: &Value| -> u64 {
        counts["flags"]
            .as_array()
            .unwrap()
            .iter()
            .map(|flag| flag["effect"]["turns_on"].as_u64().unwrap())
            .sum()
    };
    let before = install.ok(Method::POST, counts, Some(file.clone())).await;
    assert_eq!(turns_on(&before), 1, "{before}");

    run(&mut holder, TURNS_F_ON).await;
    let made = other
        .call(
            &other.root,
            "lab",
            Method::POST,
            "/v1/flags",
            Some(json!({"name": "g"})),
        )
        .await;
    assert_eq!(made.0, StatusCode::CREATED);
    // The counts read their version, then wait for the groups they read next.
    run(
        &mut groups,
        "BEGIN; LOCK TABLE groups IN ACCESS EXCLUSIVE MODE",
    )
    .await;
    let counting = install.ok(Method::POST, counts, Some(file));
    let meanwhile =
        async {
            let started = std::time::Instant::now();
            while number(
            &mut holder,
            "SELECT count(*) FROM pg_locks WHERE relation = to_regclass('groups') AND NOT granted",
        )
        .await
            == 0
        {
            assert!(started.elapsed() < PATIENCE, "the counts do not read the groups");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
            run(&mut holder, "COMMIT").await;
            run(&mut groups, "ROLLBACK").await;
        };
    let (after, ()) = tokio::join!(counting, meanwhile);

    assert_eq!(turns_on(&after), 0, "{after}");
}

fn ann(groups: &[&str]) -> Identity {
    Identity {
        subject: "ann".to_owned(),
        name: "Ann".to_owned(),
        groups: groups.iter().map(|group| (*group).to_owned()).collect(),
    }
}

/// Every member of `staff` is an editor in the default project and in `lab`.
fn staff() -> Vec<Mapping> {
    ["default", "lab"]
        .into_iter()
        .map(|project| Mapping {
            provider_group: "staff".to_owned(),
            role: Role::Editor,
            project: Some(project.to_owned()),
        })
        .collect()
}

/// A third copy's pool, on which a test signs people in.
async fn signing_in(install: &Install) -> Pool {
    let location = test_database::database(install.dir.path());
    database::pool(location).await.unwrap()
}

/// The role and its source of the person `id` in `project`.
async fn access(holder: &mut AnyConnection, id: i64, project: &str) -> (Option<String>, String) {
    sqlx::query_as("SELECT role, access_from FROM person_access WHERE person = $1 AND project = $2")
        .bind(id)
        .bind(project)
        .fetch_one(holder)
        .await
        .unwrap()
}

/// IOF-164, IOF-408: an operator's change of a person's access, under way as the person
/// signs in, is not overwritten: the sign-in waits for it, then leaves the access alone.
#[tokio::test]
async fn a_sign_in_leaves_the_access_an_operator_sets_meanwhile() {
    let Some((install, _other, mut holder)) = copies().await else {
        return;
    };
    let signing = signing_in(&install).await;
    let id = people::sign_in(
        &signing,
        "https://id.example",
        &ann(&["staff"]),
        &staff(),
        1,
        i64::MAX,
    )
    .await
    .unwrap()
    .person;
    let sql = format!(
        "BEGIN; SELECT role FROM person_access WHERE person = {id} AND project = 'default' \
         FOR UPDATE"
    );
    run(&mut holder, &sql).await;

    let path = format!("/v1/people/{id}/access");
    let setting = install.send(Method::PUT, &path, Some(json!({"role": "viewer"})));
    let meanwhile = async {
        waiting(&mut holder, 1).await;
        let (identity, map) = (ann(&["staff"]), staff());
        let signed_in =
            people::sign_in(&signing, "https://id.example", &identity, &map, 2, i64::MAX);
        let released = async {
            waiting(&mut holder, 2).await;
            run(&mut holder, "ROLLBACK").await;
        };
        let (signed_in, ()) = tokio::join!(signed_in, released);
        signed_in.unwrap()
    };
    let ((status, answer), _) = tokio::join!(setting, meanwhile);

    assert!(status.is_success(), "{answer}");
    let set = access(&mut holder, id, "default").await;
    assert_eq!(set, (Some("viewer".to_owned()), "iof".to_owned()));
}

/// IOF-164, IOF-408: a person of two projects signs in while a long change of one holds
/// its turn. The other project is synced at once and its check-ins are not delayed; the
/// busy one is synced once its change ends.
#[tokio::test]
async fn a_sign_in_during_a_long_change_of_one_project_does_not_delay_another() {
    let Some((install, other, mut holder)) = copies().await else {
        return;
    };
    let mut lab = test_database::holder(&install.pool).await.unwrap();
    let signing = signing_in(&install).await;
    let first = people::sign_in(
        &signing,
        "https://id.example",
        &ann(&[]),
        &staff(),
        1,
        i64::MAX,
    )
    .await
    .unwrap()
    .person;
    // An import of lab, under way.
    let sql = format!(
        "BEGIN; SELECT pg_advisory_xact_lock_shared({LOCKS}, {INSTALL}); \
         SELECT pg_advisory_xact_lock({PROJECTS}, hashtext('lab'))"
    );
    run(&mut lab, &sql).await;

    let (identity, map) = (ann(&["staff"]), staff());
    let signed_in = people::sign_in(&signing, "https://id.example", &identity, &map, 2, i64::MAX);
    let meanwhile = async {
        waiting(&mut holder, 1).await;
        let synced = access(&mut holder, first, "default").await;
        assert_eq!(synced, (Some("editor".to_owned()), "provider".to_owned()));
        let checking = checks_in(&install, &other.pool, "default", declaring("d1", &[]));
        tokio::time::timeout(PATIENCE, checking).await.unwrap();
        let busy = access(&mut holder, first, "lab").await;
        assert_eq!(busy.0, None);
        run(&mut lab, "ROLLBACK").await;
    };
    let (signed_in, ()) = tokio::join!(signed_in, meanwhile);

    assert_eq!(signed_in.unwrap().person, first);
    let synced = access(&mut holder, first, "lab").await;
    assert_eq!(synced, (Some("editor".to_owned()), "provider".to_owned()));
}

/// IOF-164, IOF-408: two sign-ins of one person at once. The later one is held as it
/// syncs the default project; the earlier one's first step waits for it at the person's
/// row, then finds a later sign-in has begun and syncs no project, so the later one's
/// access stands in each.
#[tokio::test]
async fn an_earlier_sign_in_of_a_person_leaves_the_access_of_a_later_one() {
    let Some((install, _other, mut holder)) = copies().await else {
        return;
    };
    let signing = signing_in(&install).await;
    let issuer = "https://id.example";
    let id = people::sign_in(&signing, issuer, &ann(&[]), &staff(), 0, i64::MAX)
        .await
        .unwrap()
        .person;
    let sql = format!(
        "BEGIN; SELECT role FROM person_access WHERE person = {id} AND project = 'default' \
         FOR UPDATE"
    );
    run(&mut holder, &sql).await;

    let (staff_member, not_yet, map) = (ann(&["staff"]), ann(&[]), staff());
    let later = people::sign_in(&signing, issuer, &staff_member, &map, 2, i64::MAX);
    let earlier_pool = install.pool.clone();
    let meanwhile = async {
        waiting_in(&mut holder, "person_access", 1).await;
        let earlier = tokio::spawn(async move {
            people::sign_in(&earlier_pool, issuer, &not_yet, &staff(), 1, i64::MAX).await
        });
        waiting_in(&mut holder, "people", 1).await;
        run(&mut holder, "ROLLBACK").await;
        finished(earlier).await
    };
    let (later, earlier) = tokio::join!(later, meanwhile);

    later.unwrap();
    earlier.unwrap();
    let editor = (Some("editor".to_owned()), "provider".to_owned());
    assert_eq!(access(&mut holder, id, "default").await, editor);
    assert_eq!(access(&mut holder, id, "lab").await, editor);
    let last = number(
        &mut holder,
        &format!("SELECT last_sign_in FROM people WHERE id = {id}"),
    )
    .await;
    assert_eq!(last, 2);
}

/// IOF-164, IOF-408: a sign-in whose step for a project PostgreSQL rolls back for a
/// deadlock tries the step again, and syncs that project and the rest.
#[tokio::test]
async fn a_sign_in_tries_a_step_rolled_back_for_a_deadlock_again() {
    let Some((install, _other, mut holder)) = copies().await else {
        return;
    };
    let signing = signing_in(&install).await;
    let issuer = "https://id.example";
    let id = people::sign_in(&signing, issuer, &ann(&[]), &staff(), 0, i64::MAX)
        .await
        .unwrap()
        .person;
    let sql = format!(
        "BEGIN; SELECT role FROM person_access WHERE person = {id} AND project = 'default' \
         FOR UPDATE"
    );
    run(&mut holder, &sql).await;

    let (identity, map) = (ann(&["staff"]), staff());
    let signed_in = people::sign_in(&signing, issuer, &identity, &map, 1, i64::MAX);
    // The step holds the person's row and waits for their access; this waits for the row,
    // and the step, which looks for a deadlock first, is rolled back. Tried again, it
    // waits for the row until this ends.
    let circle = async {
        waiting_in(&mut holder, "person_access", 1).await;
        let sql = format!("SELECT id FROM people WHERE id = {id} FOR UPDATE");
        run(&mut holder, &sql).await;
        waiting_in(&mut holder, "people", 1).await;
        run(&mut holder, "ROLLBACK").await;
    };
    let (signed_in, ()) = tokio::join!(signed_in, circle);

    signed_in.unwrap();
    let editor = (Some("editor".to_owned()), "provider".to_owned());
    assert_eq!(access(&mut holder, id, "default").await, editor);
    assert_eq!(access(&mut holder, id, "lab").await, editor);
}

/// IOF-164, IOF-408: a sign-in whose step for a project runs out of time waiting for a lock
/// still signs the person in. That project and those after it keep the access they had, to
/// be synced at the next sign-in.
#[tokio::test]
async fn a_sign_in_whose_project_step_runs_out_of_time_still_opens_its_session() {
    let Some((install, _other, mut holder)) = copies().await else {
        return;
    };
    let issuer = "https://id.example";
    let id = people::sign_in(&install.pool, issuer, &ann(&[]), &staff(), 0, i64::MAX)
        .await
        .unwrap()
        .person;
    // A copy whose connections give up on a lock after a moment.
    run(
        &mut holder,
        "DO $$ BEGIN EXECUTE format('ALTER DATABASE %I SET lock_timeout = 200', \
         current_database()); END $$",
    )
    .await;
    let signing = signing_in(&install).await;
    let sql = format!(
        "BEGIN; SELECT role FROM person_access WHERE person = {id} AND project = 'default' \
         FOR UPDATE"
    );
    run(&mut holder, &sql).await;

    let (identity, map) = (ann(&["staff"]), staff());
    let signed_in = people::sign_in(&signing, issuer, &identity, &map, 1, i64::MAX).await;
    run(&mut holder, "ROLLBACK").await;

    let signed_in = signed_in.unwrap();
    let mut connection = test_database::connection(&install.pool).await;
    let caller = people::session(&mut connection, &signed_in.token, 1)
        .await
        .unwrap();
    drop(connection);
    assert!(caller.is_some(), "the session is not open");
    let unset = (None, "provider".to_owned());
    assert_eq!(access(&mut holder, id, "default").await, unset);
    assert_eq!(access(&mut holder, id, "lab").await, unset);
}

/// IOF-164, IOF-408: a person signs in while a team linked to their provider group is
/// removed. The sign-in's step for the project waits for the project's turn, which the
/// removal holds alone, and runs once it has committed: it finds no team to put the person
/// in, and succeeds. Run beside the removal, it would put them in the team as it went, and
/// fail on the team's key once it had.
#[tokio::test]
async fn a_sign_in_while_a_linked_team_is_removed_waits_for_the_removal() {
    let Some((install, _other, mut holder)) = copies().await else {
        return;
    };
    let team = install
        .ok(
            Method::POST,
            "/v1/teams",
            Some(json!({"name": "radio", "provider_group": "staff"})),
        )
        .await["id"]
        .as_i64()
        .unwrap();
    let signing = signing_in(&install).await;
    let issuer = "https://id.example";
    let (identity, map) = (ann(&["staff"]), staff());
    people::sign_in(&signing, issuer, &identity, &map, 0, i64::MAX)
        .await
        .unwrap();
    let members = "SELECT count(*) FROM team_members";
    assert_eq!(number(&mut holder, members).await, 1);
    // The one connection of the copy that signs in.
    let step: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(signing.raw())
        .await
        .unwrap();
    // The removal holds the project's turn alone and waits here to delete the team.
    let sql = format!("BEGIN; SELECT id FROM teams WHERE id = {team} FOR UPDATE");
    run(&mut holder, &sql).await;

    let path = format!("/v1/teams/{team}");
    let removing = install.send(Method::DELETE, &path, None);
    let meanwhile = async {
        waiting_in(&mut holder, "teams", 1).await;
        let signed_in = people::sign_in(&signing, issuer, &identity, &map, 1, i64::MAX);
        let released = async {
            // The sign-in's own connection waits for the project's turn.
            let turn = format!(
                "SELECT count(*) FROM pg_locks WHERE pid = {step} AND locktype = 'advisory'
                 AND NOT granted AND classid = {PROJECTS} AND objid = hashtext('default')::oid"
            );
            let started = std::time::Instant::now();
            while number(&mut holder, &turn).await == 0 {
                assert!(started.elapsed() < PATIENCE, "the step does not wait");
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert_eq!(number(&mut holder, members).await, 1);
            run(&mut holder, "ROLLBACK").await;
        };
        let (signed_in, ()) = tokio::join!(signed_in, released);
        signed_in.unwrap()
    };
    let ((status, answer), _) = tokio::join!(removing, meanwhile);

    assert!(status.is_success(), "{answer}");
    assert_eq!(number(&mut holder, members).await, 0);
}

/// IOF-408: a plugin's storage call is not held by a check-in that queued an event for the
/// plugin and has not committed: what the action stores is there while the check-in waits.
/// The action's line in the change log, a change of the project, is written after it.
#[tokio::test]
async fn a_plugins_storage_call_waits_for_no_check_in_that_queued_it_an_event() {
    let Some((install, other, mut holder)) = copies().await else {
        return;
    };
    let grant = json!({
        "projects": ["default"],
        "role": "viewer",
        "events": ["device.first_check_in"],
        "storage_bytes": 65536,
    });
    install
        .probe("watch", grant, json!({"on_act": "set kept yes"}))
        .await;
    install.plugins.run_due().await;
    install.flag("x").await;
    // The check-in queues its event, then waits for the flag it declares.
    run(
        &mut holder,
        "BEGIN; SELECT name FROM flags WHERE name = 'x' FOR UPDATE",
    )
    .await;

    let checking = checks_in(&install, &other.pool, "default", declaring("n", &["x"]));
    let path = "/v1/plugins/watch/actions/change";
    let acting = install.send(Method::POST, path, Some(json!({})));
    let meanwhile = async {
        waiting_in(&mut holder, "flags", 1).await;
        let started = std::time::Instant::now();
        let kept = "SELECT count(*) FROM plugin_storage WHERE key = 'kept'";
        while number(&mut holder, kept).await == 0 {
            assert!(
                started.elapsed() < PATIENCE,
                "the storage call waits for the check-in"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        run(&mut holder, "ROLLBACK").await;
    };
    let ((), (status, answer), ()) = tokio::join!(checking, acting, meanwhile);

    assert!(status.is_success(), "{answer}");
}

/// IOF-408: a check-in that read a plugin as on queues an event for it, and commits after
/// the plugin was marked failed, which forgot its events. Once the plugin is started again
/// the event is dropped, not delivered.
#[tokio::test]
async fn an_event_queued_as_its_plugin_fails_is_dropped_when_it_starts_again() {
    let Some((install, other, mut holder)) = copies().await else {
        return;
    };
    let grant = json!({
        "projects": ["default"],
        "role": "viewer",
        "events": ["device.first_check_in"],
        "storage_bytes": 65536,
    });
    install
        .probe("watch", grant, json!({"on_act": "panic as asked"}))
        .await;
    install.plugins.run_due().await;
    install.flag("x").await;
    // The check-in queues its event, then waits for the flag it declares.
    run(
        &mut holder,
        "BEGIN; SELECT name FROM flags WHERE name = 'x' FOR UPDATE",
    )
    .await;

    let checking = checks_in(&install, &other.pool, "default", declaring("n", &["x"]));
    let meanwhile = async {
        waiting_in(&mut holder, "flags", 1).await;
        let path = "/v1/plugins/watch/actions/look";
        let failing = install.send(Method::POST, path, Some(json!({})));
        let failed = async {
            let started = std::time::Instant::now();
            let sql = "SELECT count(*) FROM plugins WHERE name = 'watch' AND failure IS NOT NULL";
            while number(&mut holder, sql).await == 0 {
                assert!(
                    started.elapsed() < PATIENCE,
                    "the plugin is not marked failed"
                );
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            run(&mut holder, "ROLLBACK").await;
        };
        tokio::join!(failing, failed);
    };
    tokio::join!(checking, meanwhile);
    let queued = number(&mut holder, "SELECT count(*) FROM plugin_events").await;
    assert_eq!(queued, 1, "the event was not queued after the failure");

    install.enable("watch", true).await;
    install.plugins.run_due().await;

    let queued = number(&mut holder, "SELECT count(*) FROM plugin_events").await;
    let delivered = number(
        &mut holder,
        "SELECT count(*) FROM plugin_storage WHERE key = 'events'",
    )
    .await;
    assert_eq!((queued, delivered), (0, 0));
}

/// An install with no live system admin key, and a project admin's key in the default
/// project.
async fn without_system_admins(install: &Install, holder: &mut AnyConnection) -> String {
    run(
        holder,
        "UPDATE api_keys SET revoked_at = 1 WHERE system_admin = 1",
    )
    .await;
    let mut connection = test_database::connection(&install.pool).await;
    let (_, token) = keys::create(
        &mut connection,
        "alice",
        Kind::Operator,
        Some(Role::ProjectAdmin),
        "test",
        1,
    )
    .await
    .unwrap();
    token
}

/// What a test's own connection begins to hold the install's turn alone.
fn install_alone() -> String {
    format!("BEGIN; SELECT pg_advisory_xact_lock({LOCKS}, {INSTALL})")
}

/// IOF-239, IOF-408: two system admin keys of one name made at once, on two copies, make
/// one: each takes the install's turn alone, so the second sees the first.
#[tokio::test]
async fn two_system_admin_keys_of_one_name_at_once_make_one() {
    let Some((install, other, mut holder)) = copies().await else {
        return;
    };
    without_system_admins(&install, &mut holder).await;
    run(&mut holder, &install_alone()).await;

    let making = |pool: iof_server::database::Pool| {
        tokio::spawn(async move { keys::create_first_admin(&pool, "root2", 2).await })
    };
    let one = making(install.pool.clone());
    let two = making(other.pool.clone());
    waiting(&mut holder, 2).await;
    run(&mut holder, "ROLLBACK").await;
    let made = [finished(one).await, finished(two).await];

    assert_eq!(
        made.iter().filter(|made| made.is_ok()).count(),
        1,
        "{made:?}"
    );
    let live = number(
        &mut holder,
        "SELECT count(*) FROM api_keys WHERE system_admin = 1 AND revoked_at IS NULL",
    )
    .await;
    assert_eq!(live, 1);
}

/// IOF-239, IOF-408: a project key given the name of a system admin key made at once is
/// refused, or the system admin key is: never both of one name.
#[tokio::test]
async fn a_project_key_and_a_system_admin_key_of_one_name_at_once_make_one() {
    let Some((install, other, mut holder)) = copies().await else {
        return;
    };
    let alice = without_system_admins(&install, &mut holder).await;
    run(&mut holder, &install_alone()).await;

    let pool = other.pool.clone();
    let system = tokio::spawn(async move { keys::create_first_admin(&pool, "k", 2).await });
    let body = json!({"name": "k", "kind": "operator", "role": "viewer"});
    let project = install.call(&alice, "default", Method::POST, "/v1/keys", Some(body));
    let meanwhile = async {
        waiting(&mut holder, 2).await;
        run(&mut holder, "ROLLBACK").await;
    };
    let ((status, answer), ()) = tokio::join!(project, meanwhile);
    let system = finished(system).await;

    assert!(
        (status == StatusCode::CREATED) != system.is_ok(),
        "{status} {answer} {system:?}"
    );
    let live = number(
        &mut holder,
        "SELECT count(*) FROM api_keys WHERE name = 'k' AND revoked_at IS NULL",
    )
    .await;
    assert_eq!(live, 1);
}
