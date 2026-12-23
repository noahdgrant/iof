//! The last check-in times a copy holds and writes together: see "Last check-in times" in
//! `design/server.md`. On SQLite, and on PostgreSQL where `IOF_TEST_POSTGRES` is set.

use iof_server_test_support::database as test_database;

use std::time::Duration;

use iof_protocol::report::{Full, Report};
use iof_server::database::{self, Pool};
use iof_server::last_check_ins::write_held;
use iof_server::reports::{self, Outcome};

/// How long a test waits for what should happen, however loaded the machine.
const PATIENCE: Duration = Duration::from_secs(60);

struct Setup {
    _dir: tempfile::TempDir,
    location: database::Location,
    pool: Pool,
}

async fn setup() -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let location = test_database::database(dir.path());
    database::migrate(&location).await.unwrap();
    let pool = database::pool(&location).await.unwrap();
    Setup {
        _dir: dir,
        location,
        pool,
    }
}

/// A check-in of `device` at `now` on the copy whose pool is `pool`.
async fn check_in(pool: &Pool, device: &str, report: Option<&Report>, now: i64) -> Outcome {
    reports::apply(pool, "default", device, report, now)
        .await
        .unwrap()
}

/// The device's first and last check-in, as the database holds them.
async fn times(pool: &Pool, device: &str) -> Option<(i64, i64)> {
    let mut connection = test_database::connection(pool).await;
    sqlx::query_as("SELECT first_check_in, last_check_in FROM devices WHERE id = $1")
        .bind(device)
        .fetch_optional(&mut *connection)
        .await
        .unwrap()
}

fn full(device: &str) -> Report {
    Report {
        version: (1, 0),
        device_id: device.to_owned(),
        sequence: 1,
        take: None,
        held_set: None,
        full: Some(Full {
            firmware_version: "1.0.0".to_owned(),
            hardware_revision: "A".to_owned(),
            declared: Vec::new(),
        }),
        states: Vec::new(),
        refusal: None,
        key_ids: Some(vec![1]),
        fields: None,
    }
}

/// A first check-in and what a report changes are written at once; a known device's time
/// waits to be written with the others'.
#[tokio::test]
async fn a_known_devices_time_is_held_and_everything_else_is_written_at_once() {
    let setup = setup().await;
    let pool = &setup.pool;

    check_in(pool, "d", None, 100).await;
    assert_eq!(times(pool, "d").await, Some((100, 100)));
    check_in(pool, "e", None, 100).await;
    let outcome = check_in(pool, "d", Some(&full("d")), 200).await;
    check_in(pool, "e", None, 300).await;

    assert_eq!(outcome, Outcome::Recorded);
    let mut connection = test_database::connection(pool).await;
    let device = reports::device(&mut connection, "default", "d")
        .await
        .unwrap()
        .unwrap();
    drop(connection);
    assert_eq!(device.firmware_version.as_deref(), Some("1.0.0"));
    assert_eq!(device.last_check_in, 100);

    write_held(pool).await.unwrap();

    assert_eq!(times(pool, "d").await, Some((100, 200)));
    assert_eq!(times(pool, "e").await, Some((100, 300)));
}

/// A check-in that is refused keeps nothing, its time included.
#[tokio::test]
async fn a_refused_check_in_leaves_no_time() {
    let setup = setup().await;
    let pool = &setup.pool;
    check_in(pool, "d", None, 100).await;

    let refused = reports::apply(pool, "default", "d", Some(&full("other")), 200).await;
    write_held(pool).await.unwrap();

    assert!(refused.is_err());
    assert_eq!(times(pool, "d").await, Some((100, 100)));
}

/// More times than one transaction writes, in two projects, are all written.
#[tokio::test]
async fn every_time_held_is_written_however_many() {
    let setup = setup().await;
    let pool = &setup.pool;
    test_database::write(
        pool,
        "INSERT INTO projects (name, created_at) VALUES ('lab', 1)",
    )
    .await;
    let rows: Vec<String> = (0..2_500)
        .map(|n| format!("('d{n}', 1, 1, '{}')", ["default", "lab"][n % 2]))
        .collect();
    let insert = "INSERT INTO devices (id, first_check_in, last_check_in, project) VALUES ";
    test_database::write(pool, &format!("{insert}{}", rows.join(", "))).await;
    for n in 0..2_500 {
        pool.hold_last_check_in(["default", "lab"][n % 2], &format!("d{n}"), 200);
    }

    write_held(pool).await.unwrap();

    let mut connection = test_database::connection(pool).await;
    let written: i64 = sqlx::query_scalar("SELECT count(*) FROM devices WHERE last_check_in = 200")
        .fetch_one(&mut *connection)
        .await
        .unwrap();
    assert_eq!(written, 2_500);
}

/// A device that checks in through two copies has the later time, whichever copy writes
/// last and whichever check-in a copy held last.
#[tokio::test]
async fn a_time_never_moves_backwards_through_two_copies() {
    let setup = setup().await;
    let (one, two) = (&setup.pool, database::pool(&setup.location).await.unwrap());
    check_in(one, "d", None, 100).await;
    check_in(one, "d", None, 250).await;
    check_in(one, "d", None, 200).await;
    check_in(&two, "d", None, 300).await;

    write_held(&two).await.unwrap();
    write_held(one).await.unwrap();

    assert_eq!(times(one, "d").await, Some((100, 300)));
    check_in(one, "d", None, 275).await;
    write_held(one).await.unwrap();
    assert_eq!(times(one, "d").await, Some((100, 300)));
}

/// A late batch does not make a removed device again, and lets go of its time: a device of
/// that ID that checks in afterwards has only its own.
#[tokio::test]
async fn a_late_batch_does_not_make_a_removed_device_again() {
    let setup = setup().await;
    let pool = &setup.pool;
    check_in(pool, "d", None, 100).await;
    check_in(pool, "d", None, 200).await;
    test_database::write(pool, "DELETE FROM devices WHERE id = 'd'").await;

    write_held(pool).await.unwrap();
    assert_eq!(times(pool, "d").await, None);

    check_in(pool, "d", None, 150).await;
    write_held(pool).await.unwrap();
    assert_eq!(times(pool, "d").await, Some((150, 150)));
}

/// While no connection can be had the write gives up within its wait, and a later one
/// writes what was held. It does not take the connection kept for operators' changes,
/// which on PostgreSQL is free here.
#[tokio::test]
async fn times_are_kept_while_the_database_is_out_of_reach_and_written_after() {
    let setup = setup().await;
    let pool = setup.pool.clone().timed_waits(Duration::from_millis(200));
    check_in(&pool, "d", None, 100).await;
    check_in(&pool, "d", None, 200).await;
    let mut held = Vec::new();
    for _ in 0..pool.raw().options().get_max_connections() {
        held.push(pool.raw().acquire().await.unwrap());
    }

    let failed = tokio::time::timeout(PATIENCE, write_held(&pool))
        .await
        .unwrap();
    assert!(failed.is_err());
    drop(held);
    write_held(&pool).await.unwrap();

    assert_eq!(times(&pool, "d").await, Some((100, 200)));
}

/// A copy that holds as many times as it may has the next check-in write its own, and a
/// device whose time it holds already still has the newer one held.
#[tokio::test]
async fn a_check_in_past_the_bound_writes_its_own_time() {
    let setup = setup().await;
    let pool = &setup.pool;
    check_in(pool, "d", None, 100).await;
    check_in(pool, "e", None, 100).await;
    check_in(pool, "e", None, 200).await;
    for device in 1..100_000 {
        pool.hold_last_check_in("default", &format!("other-{device}"), 200);
    }

    check_in(pool, "d", None, 300).await;
    check_in(pool, "e", None, 300).await;

    assert_eq!(times(pool, "d").await, Some((100, 300)));
    assert_eq!(times(pool, "e").await, Some((100, 100)));
}

/// On PostgreSQL a known device's check-in with nothing new writes nothing: not even a
/// lock on the device's row, which PostgreSQL keeps in the row.
#[tokio::test]
async fn postgresql_a_check_in_with_nothing_new_does_not_touch_the_row() {
    let setup = setup().await;
    let Some(mut test) = test_database::holder(&setup.pool).await else {
        return;
    };
    check_in(&setup.pool, "d", Some(&full("d")), 100).await;
    let row = "SELECT concat_ws(' ', ctid, xmin, xmax) FROM devices WHERE id = 'd'";
    let before: String = sqlx::query_scalar(row).fetch_one(&mut test).await.unwrap();

    let repeated = check_in(&setup.pool, "d", Some(&full("d")), 200).await;
    let empty = check_in(&setup.pool, "d", None, 300).await;

    let after: String = sqlx::query_scalar(row).fetch_one(&mut test).await.unwrap();
    assert_eq!((repeated, empty), (Outcome::Ignored, Outcome::NoReport));
    assert_eq!(after, before);
}

/// Batches of two copies with the same devices pass over a row that is held, so neither
/// waits while it holds others and no deadlock can form. The one left behind is written by
/// the next batch.
#[tokio::test]
async fn postgresql_batches_wait_for_no_row_and_write_the_one_left_behind_later() {
    let setup = setup().await;
    let Some(mut holder) = test_database::holder(&setup.pool).await else {
        return;
    };
    let two = database::pool(&setup.location).await.unwrap();
    for device in ["a", "m", "z"] {
        check_in(&setup.pool, device, None, 100).await;
        check_in(&setup.pool, device, None, 200).await;
        check_in(&two, device, None, 300).await;
    }
    let row = "BEGIN; SELECT id FROM devices WHERE id = 'm' FOR NO KEY UPDATE";
    test_database::run(&mut holder, row).await;

    let both = async { tokio::join!(write_held(&setup.pool), write_held(&two)) };
    let (one_wrote, two_wrote) = tokio::time::timeout(PATIENCE, both).await.unwrap();
    one_wrote.unwrap();
    two_wrote.unwrap();
    assert_eq!(times(&two, "m").await, Some((100, 100)));
    test_database::run(&mut holder, "ROLLBACK").await;
    // Either batch may have passed over a row the other held.
    write_held(&setup.pool).await.unwrap();
    write_held(&two).await.unwrap();

    for device in ["a", "m", "z"] {
        assert_eq!(times(&two, device).await, Some((100, 300)), "{device}");
    }
}
