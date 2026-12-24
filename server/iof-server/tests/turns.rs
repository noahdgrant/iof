//! Check-ins that share their project's turn on PostgreSQL, on two pools as two copies, and
//! the row locks that keep what they do to each other right (IOF-408). See
//! `design/server/decisions/2026-12-21-turns-by-project-and-refusing-overload.md`.
//!
//! Each test holds a lock from a connection of its own at a named point, sees the server's
//! transactions wait there, and lets them through, so the interleaving is the test's and not
//! the timing's. Each runs when `IOF_TEST_POSTGRES` is set, as `scripts/check.sh postgres`
//! sets it.

use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use sqlx::{AnyConnection, Connection};

use iof_protocol::flag_set::listed_on;
use iof_protocol::report::{Declared, Full, Report};
use iof_protocol::vectors;
use iof_server::config::SignerConfig;
use iof_server::database::locks::{DEVICES, PROJECTS, device_key};
use iof_server::database::{self, Location, Pool};
use iof_server::made_groups::Through;
use iof_server::sets::{check_in, check_in_with_fields};
use iof_server::signer::Signer;

use iof_server_test_support::database as test_database;

/// How long a test waits for what should happen, however loaded the machine.
const PATIENCE: Duration = Duration::from_secs(60);
const NOW: i64 = 1_764_633_600_000;

/// Two copies' pools on one database, a connection of the test's own that holds locks,
/// and a file signer.
struct Copies {
    _dir: tempfile::TempDir,
    one: Pool,
    two: Pool,
    test: AnyConnection,
    signer: Arc<Signer>,
}

async fn copies() -> Option<Copies> {
    std::env::var_os("IOF_TEST_POSTGRES")?;
    let dir = tempfile::tempdir().unwrap();
    let location = test_database::database(dir.path());
    database::migrate(&location).await.unwrap();
    let one = database::pool(&location).await.unwrap();
    let test = test_database::holder(&one).await.unwrap();
    let key = dir.path().join("signing.pem");
    std::fs::copy(vectors::path("keys/key-1-private.pem"), &key).unwrap();
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
    let signer = Arc::new(
        Signer::open(&SignerConfig::File {
            path: key,
            key_id: 1,
        })
        .unwrap(),
    );
    Some(Copies {
        one,
        two: database::pool(&location).await.unwrap(),
        test,
        signer,
        _dir: dir,
    })
}

impl Copies {
    /// Runs `sql` on the test's own connection.
    async fn run(&mut self, sql: &str) {
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
            .execute(&mut self.test)
            .await
            .unwrap();
    }

    async fn number(&mut self, sql: &str) -> i64 {
        sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
            .fetch_one(&mut self.test)
            .await
            .unwrap()
    }

    /// A check-in of `device` of `project` on `pool`, with `report`, under way.
    fn check_in(
        &self,
        pool: &Pool,
        project: &str,
        device: &str,
        report: Option<Report>,
    ) -> tokio::task::JoinHandle<Option<Vec<u8>>> {
        let (pool, signer) = (pool.clone(), self.signer.clone());
        let (project, device) = (project.to_owned(), device.to_owned());
        tokio::spawn(async move {
            check_in(
                &pool,
                Some(&*signer),
                &project,
                &device,
                report.as_ref(),
                NOW,
            )
            .await
            .unwrap()
        })
    }
}

/// A full report from `device` declaring `flags`.
fn full(device: &str, flags: &[&str]) -> Report {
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

async fn finished<T>(task: tokio::task::JoinHandle<T>) -> T {
    tokio::time::timeout(PATIENCE, task).await.unwrap().unwrap()
}

/// IOF-408: a check-in waits for a change of its own project, and for nothing of another.
#[tokio::test]
async fn a_check_in_waits_only_for_a_change_of_its_project() {
    let Some(mut copies) = copies().await else {
        return;
    };
    copies
        .run("INSERT INTO projects (name, created_at) VALUES ('lab', 1)")
        .await;
    // A change of the default project, under way.
    copies
        .run(&format!(
            "BEGIN; SELECT pg_advisory_xact_lock({PROJECTS}, hashtext('default'))"
        ))
        .await;

    let waits = copies.check_in(&copies.one.clone(), "default", "a", None);
    test_database::waiting(&mut copies.test, 1).await;
    let other = copies.check_in(&copies.two.clone(), "lab", "b", None);
    let served = finished(other).await;
    copies.run("ROLLBACK").await;

    assert!(served.is_some());
    assert!(finished(waits).await.is_some());
}

/// IOF-408: check-ins of one project run at once, on every copy: one that waits for its
/// device's turn stops no other device's.
#[tokio::test]
async fn check_ins_of_one_project_run_at_once_on_two_copies() {
    let Some(mut copies) = copies().await else {
        return;
    };
    finished(copies.check_in(&copies.one.clone(), "default", "a", None)).await;
    copies
        .run(&format!(
            "BEGIN; SELECT pg_advisory_xact_lock({DEVICES}, {})",
            device_key("default", "a")
        ))
        .await;

    let waits = copies.check_in(&copies.one.clone(), "default", "a", None);
    test_database::waiting(&mut copies.test, 1).await;
    let other = finished(copies.check_in(&copies.two.clone(), "default", "c", None)).await;
    copies.run("ROLLBACK").await;

    assert!(other.is_some());
    finished(waits).await;
}

/// Two first check-ins of one device at once, one on each copy: one record, one
/// `device.first_check_in` (IOF-351), and the later decision's set stored.
#[tokio::test]
async fn two_first_check_ins_of_a_device_at_once_make_one_record_and_one_event() {
    let Some(mut copies) = copies().await else {
        return;
    };
    copies
        .run(
            "INSERT INTO webhooks (project, url, events, secret, created_at)
             VALUES ('default', 'https://hooks.example', '[\"device.first_check_in\"]',
                 decode(repeat('00', 32), 'hex'), 1)",
        )
        .await;
    // Inserting the device takes `FOR KEY SHARE` on its project's row, which this stops.
    copies
        .run("BEGIN; SELECT name FROM projects WHERE name = 'default' FOR UPDATE")
        .await;

    let first = copies.check_in(&copies.one.clone(), "default", "d", None);
    let second = copies.check_in(&copies.two.clone(), "default", "d", None);
    test_database::waiting(&mut copies.test, 2).await;
    copies.run("ROLLBACK").await;
    finished(first).await;
    finished(second).await;

    let records = copies
        .number("SELECT count(*) FROM devices WHERE id = 'd'")
        .await;
    let events = copies
        .number("SELECT count(*) FROM webhook_deliveries WHERE type = 'device.first_check_in'")
        .await;
    let stored = copies
        .number("SELECT number FROM device_sets WHERE device_id = 'd'")
        .await;
    let last = copies.number("SELECT last_value FROM set_numbers").await;
    assert_eq!((records, events), (1, 1));
    assert_eq!(stored, last);
}

/// Set numbers rise in the order they are taken on both copies: each device's sets have
/// numbers of their own, and none is given twice.
#[tokio::test]
async fn set_numbers_taken_at_once_on_two_copies_are_never_the_same() {
    let Some(mut copies) = copies().await else {
        return;
    };

    let mut check_ins = Vec::new();
    for device in 0..20 {
        let pool = if device % 2 == 0 {
            copies.one.clone()
        } else {
            copies.two.clone()
        };
        check_ins.push(copies.check_in(&pool, "default", &format!("d{device}"), None));
    }
    for check_in in check_ins {
        finished(check_in).await;
    }

    let distinct = copies
        .number("SELECT count(DISTINCT number) FROM device_sets")
        .await;
    let span = copies
        .number("SELECT max(number) - min(number) + 1 FROM device_sets")
        .await;
    assert_eq!(distinct, 20);
    assert_eq!(span, 20);
}

/// IOF-365: two devices with new values of a field that may make one group, checking in at
/// once on two copies, each having stored its value before the other counts the groups,
/// make that one group, and the other device is in none: without the definition's lock
/// each would count none made and make its own.
#[tokio::test]
async fn check_ins_at_once_make_no_group_past_a_fields_cap() {
    let Some(mut copies) = copies().await else {
        return;
    };
    copies
        .run(
            "INSERT INTO field_definitions
                 (project, target, name, created_at, connector, makes_groups, max_groups)
             VALUES ('default', 'device', 'site', 1, 1, 1, 1)",
        )
        .await;
    // Each stores its value, through the definition, and then waits to count.
    copies
        .run("BEGIN; SELECT name FROM field_definitions WHERE name = 'site' FOR NO KEY UPDATE")
        .await;

    let mut check_ins = Vec::new();
    for (pool, device, site) in [
        (copies.one.clone(), "a", "oslo"),
        (copies.two.clone(), "b", "rome"),
    ] {
        let signer = copies.signer.clone();
        check_ins.push(tokio::spawn(async move {
            let fields = json!({ "site": site });
            check_in_with_fields(
                &pool,
                None,
                Some(&*signer),
                "default",
                device,
                None,
                None,
                Some(&fields),
                Through::UNNAMED,
                NOW,
            )
            .await
            .unwrap()
        }));
    }
    test_database::waiting(&mut copies.test, 2).await;
    copies.run("ROLLBACK").await;
    for check_in in check_ins {
        finished(check_in).await;
    }

    let values = copies
        .number("SELECT count(*) FROM device_fields WHERE name = 'site'")
        .await;
    let groups = copies
        .number("SELECT count(*) FROM groups WHERE made_by = 'site'")
        .await;
    let members = copies
        .number("SELECT count(*) FROM group_members WHERE group_name LIKE 'site=%'")
        .await;
    assert_eq!((values, groups, members), (2, 1, 1));
}

/// Two full reports, each declaring the flags the other's device declared before, mark
/// the flags of both lists in one order and wait for each other in no circle: a check-in
/// that marked its report's flags before those its device declared before would hold
/// `d`, `e` and `f` while the other held `a`, and PostgreSQL would roll one back.
#[tokio::test]
async fn full_reports_declaring_flags_in_opposite_orders_wait_in_no_circle() {
    let Some(mut copies) = copies().await else {
        return;
    };
    for name in ["a", "b", "c", "d", "e", "f"] {
        copies
            .run(&format!(
                "INSERT INTO flags (project, name, created_at) VALUES ('default', '{name}', 1)"
            ))
            .await;
    }
    let (first, second) = (["a", "b", "c"], ["d", "e", "f"]);
    finished(copies.check_in(
        &copies.one.clone(),
        "default",
        "x",
        Some(full("x", &second)),
    ))
    .await;
    finished(copies.check_in(&copies.two.clone(), "default", "y", Some(full("y", &first)))).await;
    copies.run("UPDATE flags SET declared = 0").await;
    // Both wait here, at the first flag of both lists.
    copies
        .run("BEGIN; SELECT name FROM flags WHERE name = 'a' FOR UPDATE")
        .await;

    let mut x = full("x", &first);
    x.sequence = 2;
    let mut y = full("y", &second);
    y.sequence = 2;
    let one = copies.check_in(&copies.one.clone(), "default", "x", Some(x));
    let two = copies.check_in(&copies.two.clone(), "default", "y", Some(y));
    test_database::waiting(&mut copies.test, 2).await;
    copies.run("ROLLBACK").await;
    finished(one).await;
    finished(two).await;

    let declared = copies
        .number("SELECT count(*) FROM flags WHERE declared = 1")
        .await;
    assert_eq!(declared, 6);
    assert_eq!((copies.one.deadlocks(), copies.two.deadlocks()), (0, 0));
}

/// Flags `names` of the default project, each on for every device, so a device's set
/// lists those it declares.
async fn flags_on(copies: &mut Copies, names: &[&str]) {
    for name in names {
        copies
            .run(&format!(
                "INSERT INTO flags (project, name, created_at) VALUES ('default', '{name}', 1);
                 INSERT INTO settings (project, flag, scope, scope_id, value)
                     VALUES ('default', '{name}', 'all', '', 'on')"
            ))
            .await;
    }
}

/// `report` with `sequence`.
fn numbered(mut report: Report, sequence: u64) -> Report {
    report.sequence = sequence;
    report
}

/// The number and bytes of the set stored for `device`, and the sequence's last number.
async fn stored(copies: &mut Copies, device: &str) -> (i64, Vec<u8>, i64) {
    let (number, bytes): (i64, Vec<u8>) =
        sqlx::query_as("SELECT number, bytes FROM device_sets WHERE device_id = $1")
            .bind(device)
            .fetch_one(&mut copies.test)
            .await
            .unwrap();
    let last = copies.number("SELECT last_value FROM set_numbers").await;
    (number, bytes, last)
}

/// IOF-53, IOF-408: a second check-in of a device, on another copy, waits for the device's
/// turn while the first decides, then decides after it: its set is numbered higher, and
/// it is the set stored.
#[tokio::test]
async fn a_check_in_of_a_device_deciding_holds_a_second_at_its_turn() {
    let Some(mut copies) = copies().await else {
        return;
    };
    flags_on(&mut copies, &["f", "g"]).await;
    finished(copies.check_in(&copies.one.clone(), "default", "d", None)).await;
    // The first holds the turn and waits here to mark `f` declared.
    copies
        .run("BEGIN; SELECT name FROM flags WHERE name = 'f' FOR UPDATE")
        .await;

    let first = copies.check_in(
        &copies.one.clone(),
        "default",
        "d",
        Some(numbered(full("d", &["f"]), 2)),
    );
    test_database::waiting_in(&mut copies.test, "flags", 1).await;
    let second = copies.check_in(
        &copies.two.clone(),
        "default",
        "d",
        Some(numbered(full("d", &["g"]), 3)),
    );
    test_database::waiting(&mut copies.test, 2).await;
    copies.run("ROLLBACK").await;
    let first = finished(first).await.unwrap();
    let second = finished(second).await.unwrap();

    assert_eq!(listed_on(&first, "f").unwrap(), Some(Vec::new()));
    assert_eq!(listed_on(&second, "g").unwrap(), Some(Vec::new()));
    let (number, bytes, last) = stored(&mut copies, "d").await;
    assert_eq!((number, &bytes), (last, &second));
    let sequence = copies
        .number("SELECT report_sequence FROM devices WHERE id = 'd'")
        .await;
    assert_eq!(sequence, 3);
}

/// IOF-53: one device checking in many times, on each copy in turn, with a new set each
/// time, gets sets numbered higher each time.
#[tokio::test]
async fn one_devices_sets_rise_over_many_check_ins_on_two_copies() {
    let Some(mut copies) = copies().await else {
        return;
    };
    flags_on(&mut copies, &["f", "g"]).await;
    let mut last = 0;
    for sequence in 1..=20 {
        let pool = if sequence % 2 == 0 {
            copies.one.clone()
        } else {
            copies.two.clone()
        };
        let flag = if sequence % 2 == 0 { "f" } else { "g" };
        let report = numbered(full("m", &[flag]), sequence);
        let set = finished(copies.check_in(&pool, "default", "m", Some(report)))
            .await
            .unwrap();
        assert_eq!(listed_on(&set, flag).unwrap(), Some(Vec::new()));
        let (number, _, _) = stored(&mut copies, "m").await;
        assert!(number > last, "{number} after {last}");
        last = number;
    }
}

/// IOF-53, IOF-243: a check-in that changes nothing waits for no change under way and for no
/// other check-in of its device. One that comes while a disable through another copy has not
/// committed is answered as before it, and one that comes once it has is not. So is one that
/// comes while the device's newer report is being applied: as before it, then as after.
#[tokio::test]
async fn a_check_in_that_changes_nothing_comes_wholly_before_or_after_what_runs_beside_it() {
    let Some(mut copies) = copies().await else {
        return;
    };
    flags_on(&mut copies, &["f", "g"]).await;
    let (one, two) = (copies.one.clone(), copies.two.clone());
    let report = full("d", &["f", "g"]);
    let first = finished(copies.check_in(&two, "default", "d", Some(report.clone())))
        .await
        .unwrap();

    copies
        .run(&format!(
            "BEGIN; SELECT pg_advisory_xact_lock({PROJECTS}, hashtext('default'));
             INSERT INTO disabled_flags (flag, disabled_by, disabled_at) VALUES ('f', 'a', 1)"
        ))
        .await;
    let during = finished(copies.check_in(&two, "default", "d", Some(report.clone()))).await;
    copies.run("COMMIT").await;
    let after = finished(copies.check_in(&two, "default", "d", Some(report.clone())))
        .await
        .unwrap();

    assert_eq!(during.as_ref(), Some(&first));
    assert!(listed_on(&first, "f").unwrap().is_some());
    assert!(listed_on(&after, "f").unwrap().is_none());

    // The newer report holds the device's turn, and waits here to mark `h` declared.
    copies
        .run(
            "INSERT INTO flags (name, created_at) VALUES ('h', 1);
             INSERT INTO settings (flag, scope, scope_id, value) VALUES ('h', 'all', '', 'on')",
        )
        .await;
    finished(copies.check_in(&two, "default", "d", None)).await;
    copies
        .run("BEGIN; SELECT name FROM flags WHERE name = 'h' FOR UPDATE")
        .await;
    let newer = numbered(full("d", &["g", "h"]), 2);
    let applying = copies.check_in(&one, "default", "d", Some(newer.clone()));
    test_database::waiting_in(&mut copies.test, "flags", 1).await;
    let beside = finished(copies.check_in(&two, "default", "d", None)).await;
    copies.run("ROLLBACK").await;
    let applied = finished(applying).await;
    let late = finished(copies.check_in(&two, "default", "d", None)).await;

    assert!(
        listed_on(&beside.unwrap(), "h").unwrap().is_none(),
        "{newer:?}"
    );
    assert!(listed_on(applied.as_ref().unwrap(), "h").unwrap().is_some());
    assert_eq!(late, applied);
}

/// A backup whose last set number is `ahead` of the clock, restored over the copies'
/// database once they are stopped: the restore's outcome, the database and the signer.
async fn restored_ahead(
    copies: Copies,
    ahead: i64,
) -> (Result<(), String>, Location, Arc<Signer>, tempfile::TempDir) {
    let backup = copies._dir.path().join("backup.db");
    let file = Location::Sqlite(backup.clone());
    database::migrate(&file).await.unwrap();
    let mut connection = database::open(&file).await.unwrap();
    sqlx::query("UPDATE meta SET last_set_number = $1")
        .bind(iof_server::api::system_time() + ahead)
        .execute(&mut connection)
        .await
        .unwrap();
    connection.close().await.unwrap();
    let Copies {
        one,
        two,
        signer,
        _dir,
        ..
    } = copies;
    one.close().await;
    two.close().await;
    let location = test_database::database(_dir.path());
    let restored = database::restore(&location, &backup).await;
    (restored, location, signer, _dir)
}

/// IOF-408: a backup whose numbers are past this clock, as a clock that ran ahead gave
/// them, restores to a sequence that goes on from its last number, so a device's next set
/// is numbered above every set it may hold.
#[tokio::test]
async fn set_numbers_rise_after_a_restore_with_the_clock_behind_the_backup() {
    let Some(copies) = copies().await else {
        return;
    };
    let day = 24 * 3600 * 1000;
    let before = iof_server::api::system_time();
    let (restored, location, signer, _dir) = restored_ahead(copies, day).await;
    restored.unwrap();

    let pool = database::pool(&location).await.unwrap();
    check_in(&pool, Some(&*signer), "default", "d", None, NOW)
        .await
        .unwrap()
        .unwrap();

    let number: i64 = sqlx::query_scalar("SELECT number FROM device_sets WHERE device_id = 'd'")
        .fetch_one(pool.raw())
        .await
        .unwrap();
    assert!(number > before + day, "{number}");
    assert!(
        number <= iof_server::api::system_time() + day + 1,
        "{number}"
    );
}

/// IOF-408: a backup whose last number is far past the clock is refused, and the sequence
/// is left as it was, as every later number would follow it for good.
#[tokio::test]
async fn a_backup_far_ahead_of_the_clock_is_refused_and_leaves_the_numbers() {
    let Some(copies) = copies().await else {
        return;
    };
    let year = 365 * 24 * 3600 * 1000;
    let (restored, location, _, _dir) = restored_ahead(copies, year).await;

    let refused = restored.unwrap_err();
    assert!(refused.contains("Check this machine's clock"), "{refused}");
    let pool = database::pool(&location).await.unwrap();
    let last: i64 = sqlx::query_scalar("SELECT last_value FROM set_numbers")
        .fetch_one(pool.raw())
        .await
        .unwrap();
    assert!(last < iof_server::api::system_time() + year, "{last}");
}
