//! Applying a check-in's report to the device's record: the sequence rules, full reports,
//! refusals, reverts and retries of "Applying a report" in the server design.

#[path = "../../test-support/database.rs"]
mod test_database;

use sqlx::AnyConnection;

use iof_protocol::report::{
    self, Declared, FlagState, Full, Refusal, RefusalReason, Report, RevertReason, State,
};
use iof_protocol::vectors;
use iof_server::database;
use iof_server::reports::{ApplyError, Device, DeviceFlag, Outcome, apply, device, retry};

async fn migrated() -> (tempfile::TempDir, AnyConnection) {
    let dir = tempfile::tempdir().unwrap();
    let path = test_database::database(dir.path());
    database::migrate(&path).await.unwrap();
    let connection = database::open(&path).await.unwrap();
    (dir, connection)
}

/// A changes-only report from device `d` with sequence `sequence` and nothing else.
fn changes(sequence: u64) -> Report {
    Report {
        version: (1, 0),
        device_id: "d".to_owned(),
        sequence,
        held_set: None,
        full: None,
        states: Vec::new(),
        refusal: None,
        key_ids: None,
        fields: None,
        take: None,
    }
}

/// A full report from device `d` with sequence `sequence`, firmware 1.0.0 on revision r1,
/// declaring flags `a` (live) and `b` (restart), holding set 7 and keys 1 and 2.
fn full(sequence: u64, states: Vec<State>) -> Report {
    Report {
        held_set: Some(7),
        full: Some(Full {
            firmware_version: "1.0.0".to_owned(),
            hardware_revision: "r1".to_owned(),
            declared: vec![
                Declared {
                    name: "a".to_owned(),
                    restart: false,
                },
                Declared {
                    name: "b".to_owned(),
                    restart: true,
                },
            ],
        }),
        states,
        key_ids: Some(vec![1, 2]),
        ..changes(sequence)
    }
}

fn state(name: &str, state: FlagState) -> State {
    State {
        name: name.to_owned(),
        state,
        waiting_for_restart: false,
        revert_reason: None,
        revert_number: None,
        confirmed_by_condition: false,
    }
}

fn reverted(name: &str, reason: RevertReason, number: u64) -> State {
    State {
        revert_reason: Some(reason),
        revert_number: Some(number),
        ..state(name, FlagState::Reverted)
    }
}

/// What the record holds for a flag the device reported in `state`, with no revert.
fn flag(name: &str, state: FlagState) -> DeviceFlag {
    DeviceFlag {
        name: name.to_owned(),
        state,
        waiting_for_restart: false,
        confirmed_by_condition: false,
        revert_reason: None,
        revert_number: None,
        retry: None,
        reverted_without_retry: false,
    }
}

async fn record(connection: &mut AnyConnection) -> Device {
    device(connection, "default", "d")
        .await
        .unwrap()
        .expect("device d exists")
}

async fn run(connection: &mut AnyConnection, sql: &'static str) {
    sqlx::raw_sql(sql).execute(connection).await.unwrap();
}

/// Applies `report` from device `d` at time 100 and returns what happened.
async fn send(connection: &mut AnyConnection, report: &Report) -> Outcome {
    apply(connection, "default", "d", Some(report), 100)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_check_in_from_an_unknown_device_creates_it_and_asks_for_a_full_report() {
    let (_dir, mut connection) = migrated().await;

    let outcome = apply(&mut connection, "default", "d", None, 100)
        .await
        .unwrap();

    assert_eq!(outcome, Outcome::NoReport);
    let device = record(&mut connection).await;
    assert_eq!(device.first_check_in, 100);
    assert_eq!(device.last_check_in, 100);
    assert_eq!(device.report_sequence, None);
    assert!(device.full_report_requested);
}

#[tokio::test]
async fn a_check_in_without_a_report_from_a_device_with_a_record_asks_for_nothing() {
    let (_dir, mut connection) = migrated().await;
    send(&mut connection, &full(1, Vec::new())).await;

    apply(&mut connection, "default", "d", None, 200)
        .await
        .unwrap();

    let device = record(&mut connection).await;
    assert_eq!(device.first_check_in, 100);
    assert_eq!(device.last_check_in, 200);
    assert!(!device.full_report_requested);
}

#[tokio::test]
async fn a_full_report_replaces_the_record_and_ends_the_request() {
    let (_dir, mut connection) = migrated().await;
    apply(&mut connection, "default", "d", None, 50)
        .await
        .unwrap();

    let outcome = send(
        &mut connection,
        &full(
            4,
            vec![state("a", FlagState::OnTrial), state("b", FlagState::Off)],
        ),
    )
    .await;

    assert_eq!(outcome, Outcome::Recorded);
    let device = record(&mut connection).await;
    assert_eq!(device.firmware_version.as_deref(), Some("1.0.0"));
    assert_eq!(device.hardware_revision.as_deref(), Some("r1"));
    assert_eq!(device.protocol_version, Some((1, 0)));
    assert_eq!(device.key_ids, Some(vec![1, 2]));
    assert_eq!(device.report_sequence, Some(4));
    assert_eq!(device.held_set, Some(7));
    assert_eq!(
        device.declared,
        Some(vec![
            Declared {
                name: "a".to_owned(),
                restart: false
            },
            Declared {
                name: "b".to_owned(),
                restart: true
            },
        ])
    );
    assert!(!device.full_report_requested);
    assert_eq!(
        device.flags,
        vec![flag("a", FlagState::OnTrial), flag("b", FlagState::Off)]
    );
}

#[tokio::test]
async fn a_full_report_drops_flags_it_does_not_list_and_fields_it_lacks() {
    let (_dir, mut connection) = migrated().await;
    send(
        &mut connection,
        &full(
            1,
            vec![state("a", FlagState::OnTrial), state("old", FlagState::Off)],
        ),
    )
    .await;

    let mut second = full(2, vec![state("a", FlagState::Confirmed)]);
    second.held_set = None;
    second.key_ids = None;
    send(&mut connection, &second).await;

    let device = record(&mut connection).await;
    assert_eq!(device.flags, vec![flag("a", FlagState::Confirmed)]);
    assert_eq!(device.held_set, None);
    assert_eq!(device.key_ids, None);
}

/// A full report of `a` in `reported`, from a device that holds set `held`.
fn full_holding(sequence: u64, reported: FlagState, held: Option<u64>) -> Report {
    Report {
        held_set: held,
        ..full(sequence, vec![state("a", reported)])
    }
}

#[tokio::test]
async fn an_older_full_report_is_a_late_copy_and_is_ignored() {
    let (_dir, mut connection) = migrated().await;
    send(
        &mut connection,
        &full_holding(9, FlagState::OnTrial, Some(8)),
    )
    .await;

    for held in [Some(8), Some(7), None] {
        let outcome = send(&mut connection, &full_holding(4, FlagState::Off, held)).await;
        assert_eq!(outcome, Outcome::Ignored);
    }

    let device = record(&mut connection).await;
    assert_eq!(device.report_sequence, Some(9));
    assert_eq!(device.held_set, Some(8));
    assert_eq!(device.flags, vec![flag("a", FlagState::OnTrial)]);
    assert!(!device.full_report_requested);
}

/// A factory-reset device starts its sequence again at 0, as a late copy of its first
/// report would read.
#[tokio::test]
async fn an_older_first_report_is_ignored_and_a_full_report_is_asked_for() {
    let (_dir, mut connection) = migrated().await;
    send(
        &mut connection,
        &full_holding(9, FlagState::OnTrial, Some(8)),
    )
    .await;

    let outcome = send(&mut connection, &full_holding(0, FlagState::Off, None)).await;

    assert_eq!(outcome, Outcome::Ignored);
    let device = record(&mut connection).await;
    assert_eq!(device.flags, vec![flag("a", FlagState::OnTrial)]);
    assert!(device.full_report_requested);
}

#[tokio::test]
async fn an_older_full_report_holding_a_newer_set_is_accepted() {
    // The recorded device holds a set, or none that IoF heard of.
    for recorded in [Some(8), None] {
        let (_dir, mut connection) = migrated().await;
        send(
            &mut connection,
            &full_holding(9, FlagState::OnTrial, recorded),
        )
        .await;

        let outcome = send(&mut connection, &full_holding(1, FlagState::Off, Some(9))).await;

        assert_eq!(outcome, Outcome::Recorded);
        let device = record(&mut connection).await;
        assert_eq!(device.report_sequence, Some(1));
        assert_eq!(device.flags, vec![flag("a", FlagState::Off)]);
    }
}

#[tokio::test]
async fn a_changes_only_report_takes_no_flag_out_of_reverted() {
    let (_dir, mut connection) = migrated().await;
    send(
        &mut connection,
        &full(1, vec![reverted("a", RevertReason::Reset, 3)]),
    )
    .await;
    let mut before_the_revert = changes(1);
    before_the_revert.states = vec![state("a", FlagState::OnTrial)];

    send(&mut connection, &before_the_revert).await;

    let flags = record(&mut connection).await.flags;
    assert_eq!(flags[0].state, FlagState::Reverted);
}

#[tokio::test]
async fn the_next_changes_only_report_updates_the_flags_it_names() {
    let (_dir, mut connection) = migrated().await;
    send(
        &mut connection,
        &full(
            1,
            vec![state("a", FlagState::OnTrial), state("b", FlagState::Off)],
        ),
    )
    .await;

    let mut next = changes(2);
    next.held_set = Some(8);
    next.states = vec![State {
        waiting_for_restart: true,
        ..state("b", FlagState::OnTrial)
    }];
    let outcome = send(&mut connection, &next).await;

    assert_eq!(outcome, Outcome::Recorded);
    let device = record(&mut connection).await;
    assert_eq!(device.report_sequence, Some(2));
    assert_eq!(device.held_set, Some(8));
    assert_eq!(device.firmware_version.as_deref(), Some("1.0.0"));
    assert_eq!(device.key_ids, Some(vec![1, 2]));
    assert!(!device.full_report_requested);
    assert_eq!(
        device.flags,
        vec![
            flag("a", FlagState::OnTrial),
            DeviceFlag {
                waiting_for_restart: true,
                confirmed_by_condition: false,
                ..flag("b", FlagState::OnTrial)
            },
        ]
    );
}

#[tokio::test]
async fn an_older_changes_only_report_is_ignored_but_the_check_in_is_recorded() {
    let (_dir, mut connection) = migrated().await;
    let first = full(4, vec![state("a", FlagState::OnTrial)]);
    apply(&mut connection, "default", "d", Some(&first), 50)
        .await
        .unwrap();

    let mut stale = changes(3);
    stale.held_set = Some(1);
    stale.states = vec![state("a", FlagState::Off)];
    let outcome = send(&mut connection, &stale).await;

    assert_eq!(outcome, Outcome::Ignored);
    let device = record(&mut connection).await;
    assert_eq!(device.last_check_in, 100);
    assert_eq!(device.report_sequence, Some(4));
    assert_eq!(device.held_set, Some(7));
    assert!(!device.full_report_requested);
    assert_eq!(device.flags, vec![flag("a", FlagState::OnTrial)]);
}

#[tokio::test]
async fn a_repeated_changes_only_report_is_applied_without_asking_for_a_full_report() {
    let (_dir, mut connection) = migrated().await;
    send(
        &mut connection,
        &full(4, vec![state("a", FlagState::OnTrial)]),
    )
    .await;

    let mut repeated = changes(4);
    repeated.held_set = Some(8);
    repeated.states = vec![state("a", FlagState::Confirmed)];
    let outcome = send(&mut connection, &repeated).await;

    assert_eq!(outcome, Outcome::Recorded);
    let device = record(&mut connection).await;
    assert_eq!(device.report_sequence, Some(4));
    assert_eq!(device.held_set, Some(8));
    assert!(!device.full_report_requested);
    assert_eq!(device.flags, vec![flag("a", FlagState::Confirmed)]);
}

#[tokio::test]
async fn a_sequence_gap_records_the_changes_and_asks_for_a_full_report() {
    let (_dir, mut connection) = migrated().await;
    send(
        &mut connection,
        &full(1, vec![state("a", FlagState::OnTrial)]),
    )
    .await;

    let mut after_gap = changes(3);
    after_gap.states = vec![state("a", FlagState::Confirmed)];
    let outcome = send(&mut connection, &after_gap).await;

    assert_eq!(outcome, Outcome::Recorded);
    let device = record(&mut connection).await;
    assert!(device.full_report_requested);
    assert_eq!(device.report_sequence, Some(3));
    assert_eq!(device.flags, vec![flag("a", FlagState::Confirmed)]);

    // The next report in sequence does not end the request; only a full report does.
    send(&mut connection, &changes(4)).await;
    assert!(record(&mut connection).await.full_report_requested);
    send(&mut connection, &full(5, Vec::new())).await;
    assert!(!record(&mut connection).await.full_report_requested);
}

#[tokio::test]
async fn a_changes_only_report_from_a_device_with_no_record_asks_for_a_full_report() {
    let (_dir, mut connection) = migrated().await;

    let mut first = changes(6);
    first.states = vec![state("a", FlagState::Confirmed)];
    let outcome = send(&mut connection, &first).await;

    assert_eq!(outcome, Outcome::Recorded);
    let device = record(&mut connection).await;
    assert!(device.full_report_requested);
    assert_eq!(device.report_sequence, Some(6));
    assert_eq!(device.firmware_version, None);
    assert_eq!(device.flags, vec![flag("a", FlagState::Confirmed)]);
}

#[tokio::test]
async fn a_reverted_state_creates_a_revert_record_with_its_reason() {
    for reason in [
        RevertReason::Reset,
        RevertReason::Failure,
        RevertReason::LostContact,
    ] {
        let (_dir, mut connection) = migrated().await;
        send(
            &mut connection,
            &full(1, vec![state("a", FlagState::OnTrial)]),
        )
        .await;

        let mut report = changes(2);
        report.states = vec![reverted("a", reason, 3)];
        send(&mut connection, &report).await;

        let device = record(&mut connection).await;
        assert_eq!(
            device.flags,
            vec![DeviceFlag {
                revert_reason: Some(reason),
                revert_number: Some(3),
                reverted_without_retry: true,
                ..flag("a", FlagState::Reverted)
            }]
        );
    }
}

#[tokio::test]
async fn a_revert_record_outlives_a_factory_reset() {
    let (_dir, mut connection) = migrated().await;
    send(
        &mut connection,
        &full(1, vec![reverted("a", RevertReason::Reset, 3)]),
    )
    .await;

    // The reset device has lost its own record, and reports the flag off, holding the
    // set that asked it for a full report.
    send(&mut connection, &full_holding(0, FlagState::Off, Some(8))).await;

    let device = record(&mut connection).await;
    assert_eq!(
        device.flags,
        vec![DeviceFlag {
            revert_reason: Some(RevertReason::Reset),
            revert_number: Some(3),
            reverted_without_retry: true,
            ..flag("a", FlagState::Off)
        }]
    );
}

#[tokio::test]
async fn a_revert_record_stays_when_a_full_report_no_longer_lists_the_flag() {
    let (_dir, mut connection) = migrated().await;
    send(
        &mut connection,
        &full(1, vec![reverted("a", RevertReason::Failure, 3)]),
    )
    .await;

    send(&mut connection, &full(2, Vec::new())).await;

    let flags = record(&mut connection).await.flags;
    assert_eq!(flags.len(), 1);
    assert!(flags[0].reverted_without_retry);
}

/// Device `d` with flag `a` reverted as revert 3, and flag `a` known to IoF.
async fn reverted_device(connection: &mut AnyConnection) {
    run(
        connection,
        "INSERT INTO flags (name, created_at) VALUES ('a', 1)",
    )
    .await;
    send(
        connection,
        &full(1, vec![reverted("a", RevertReason::Failure, 3)]),
    )
    .await;
}

#[tokio::test]
async fn a_retry_on_one_device_names_its_revert() {
    let (_dir, mut connection) = migrated().await;
    reverted_device(&mut connection).await;

    let retried = retry(
        &mut connection,
        "default",
        "a",
        Some("d"),
        None,
        "alice",
        300,
    )
    .await
    .unwrap();

    assert_eq!(retried, 1);
    let flags = record(&mut connection).await.flags;
    assert_eq!(flags[0].retry, Some(3));
    assert!(!flags[0].reverted_without_retry);
}

#[tokio::test]
async fn a_retry_stays_while_the_device_still_reports_that_revert() {
    let (_dir, mut connection) = migrated().await;
    reverted_device(&mut connection).await;
    retry(
        &mut connection,
        "default",
        "a",
        Some("d"),
        None,
        "alice",
        300,
    )
    .await
    .unwrap();

    let mut again = changes(2);
    again.states = vec![reverted("a", RevertReason::Failure, 3)];
    send(&mut connection, &again).await;

    let flags = record(&mut connection).await.flags;
    assert_eq!(flags[0].retry, Some(3));
    assert!(!flags[0].reverted_without_retry);
}

#[tokio::test]
async fn a_retry_ends_when_the_device_reports_another_state() {
    for other in [FlagState::Off, FlagState::OnTrial, FlagState::Confirmed] {
        let (_dir, mut connection) = migrated().await;
        reverted_device(&mut connection).await;
        retry(
            &mut connection,
            "default",
            "a",
            Some("d"),
            None,
            "alice",
            300,
        )
        .await
        .unwrap();

        let mut report = changes(2);
        report.states = vec![state("a", other)];
        send(&mut connection, &report).await;

        let flags = record(&mut connection).await.flags;
        assert_eq!(flags, vec![flag("a", other)], "{other:?}");
    }
}

#[tokio::test]
async fn a_retry_ends_when_the_device_reverts_again_and_the_new_revert_is_kept() {
    let (_dir, mut connection) = migrated().await;
    reverted_device(&mut connection).await;
    retry(
        &mut connection,
        "default",
        "a",
        Some("d"),
        None,
        "alice",
        300,
    )
    .await
    .unwrap();

    let mut report = changes(2);
    report.states = vec![reverted("a", RevertReason::Reset, 4)];
    send(&mut connection, &report).await;

    let flags = record(&mut connection).await.flags;
    assert_eq!(
        flags,
        vec![DeviceFlag {
            revert_reason: Some(RevertReason::Reset),
            revert_number: Some(4),
            reverted_without_retry: true,
            ..flag("a", FlagState::Reverted)
        }]
    );
}

#[tokio::test]
async fn a_reverted_state_without_a_number_is_kept_off() {
    let (_dir, mut connection) = migrated().await;
    let unnumbered = State {
        revert_reason: Some(RevertReason::Failure),
        ..state("a", FlagState::Reverted)
    };
    send(&mut connection, &full(1, vec![unnumbered])).await;

    let flags = record(&mut connection).await.flags;
    assert_eq!(
        flags,
        vec![DeviceFlag {
            revert_reason: Some(RevertReason::Failure),
            reverted_without_retry: true,
            ..flag("a", FlagState::Reverted)
        }]
    );
}

#[tokio::test]
async fn a_second_retry_of_the_same_revert_replaces_the_first() {
    let (_dir, mut connection) = migrated().await;
    reverted_device(&mut connection).await;
    retry(
        &mut connection,
        "default",
        "a",
        Some("d"),
        None,
        "alice",
        300,
    )
    .await
    .unwrap();

    let retried = retry(&mut connection, "default", "a", Some("d"), None, "bob", 400)
        .await
        .unwrap();

    assert_eq!(retried, 1);
    let requested_by: String =
        sqlx::query_scalar("SELECT requested_by FROM retries WHERE device_id = 'd'")
            .fetch_one(&mut connection)
            .await
            .unwrap();
    assert_eq!(requested_by, "bob");
    let flags = record(&mut connection).await.flags;
    assert_eq!(flags[0].retry, Some(3));
    assert!(!flags[0].reverted_without_retry);
}

#[tokio::test]
async fn a_retry_on_every_device_reaches_each_that_reverted_the_flag() {
    let (_dir, mut connection) = migrated().await;
    run(
        &mut connection,
        "INSERT INTO flags (name, created_at) VALUES ('a', 1)",
    )
    .await;
    for (id, revert) in [("d1", Some(3)), ("d2", Some(5)), ("d3", None)] {
        let mut report = full(1, vec![state("a", FlagState::OnTrial)]);
        report.device_id = id.to_owned();
        if let Some(number) = revert {
            report.states = vec![reverted("a", RevertReason::Failure, number)];
        }
        apply(&mut connection, "default", id, Some(&report), 100)
            .await
            .unwrap();
    }

    let retried = retry(&mut connection, "default", "a", None, None, "alice", 300)
        .await
        .unwrap();

    assert_eq!(retried, 2);
    for (id, expected) in [("d1", Some(3)), ("d2", Some(5)), ("d3", None)] {
        let device = device(&mut connection, "default", id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(device.flags[0].retry, expected, "{id}");
    }
}

#[tokio::test]
async fn a_retry_on_a_device_that_did_not_revert_the_flag_retries_nothing() {
    let (_dir, mut connection) = migrated().await;
    run(
        &mut connection,
        "INSERT INTO flags (name, created_at) VALUES ('a', 1)",
    )
    .await;
    send(
        &mut connection,
        &full(1, vec![state("a", FlagState::OnTrial)]),
    )
    .await;

    let retried = retry(
        &mut connection,
        "default",
        "a",
        Some("d"),
        None,
        "alice",
        300,
    )
    .await
    .unwrap();

    assert_eq!(retried, 0);
    assert_eq!(record(&mut connection).await.flags[0].retry, None);
}

/// Device `d` with a full report on file and set 8 built for it.
async fn device_with_set(connection: &mut AnyConnection) {
    send(connection, &full(1, Vec::new())).await;
    sqlx::query(
        "INSERT INTO device_sets (device_id, number, content_hash, bytes, key_id)
         VALUES ('d', 8, $1, $1, 1)",
    )
    .bind(vec![0u8])
    .execute(connection)
    .await
    .unwrap();
}

#[tokio::test]
async fn a_refusal_of_the_current_set_is_recorded_with_its_reason() {
    let cases = [
        (RefusalReason::Signature, Some(vec![1])),
        (RefusalReason::Device, None),
        (RefusalReason::Older, None),
        (RefusalReason::TooLarge, None),
        (RefusalReason::Version, None),
        (RefusalReason::Malformed, None),
    ];
    for (reason, key_ids) in cases {
        let (_dir, mut connection) = migrated().await;
        device_with_set(&mut connection).await;

        let mut report = changes(2);
        report.held_set = Some(7);
        report.refusal = Some(Refusal { set: 8, reason });
        report.key_ids = key_ids.clone();
        send(&mut connection, &report).await;

        let device = record(&mut connection).await;
        assert_eq!(
            device.refusal,
            Some(Refusal { set: 8, reason }),
            "{reason:?}"
        );
        assert_eq!(device.held_set, Some(7));
        assert_eq!(
            device.key_ids,
            Some(key_ids.unwrap_or(vec![1, 2])),
            "{reason:?}"
        );
    }
}

/// IOF-112: a refusal on signature names set 0, as the device does not trust the number
/// of a set whose signature failed. It is recorded against the device's current set.
#[tokio::test]
async fn a_signature_refusal_naming_set_0_is_recorded() {
    let (_dir, mut connection) = migrated().await;
    device_with_set(&mut connection).await;
    let report = report::decode(&vectors::read("report/ok-refusal-signature.hex")).unwrap();

    send(&mut connection, &report).await;

    let device = record(&mut connection).await;
    assert_eq!(
        device.refusal,
        Some(Refusal {
            set: 8,
            reason: RefusalReason::Signature
        })
    );
    assert_eq!(device.key_ids, Some(vec![1]));
}

/// A report that holds the current set shows it was not refused, so a signature refusal
/// in the same report is not recorded against it.
#[tokio::test]
async fn a_signature_refusal_in_a_report_holding_the_current_set_is_not_recorded() {
    let (_dir, mut connection) = migrated().await;
    device_with_set(&mut connection).await;

    let mut report = changes(2);
    report.held_set = Some(8);
    report.refusal = Some(Refusal {
        set: 0,
        reason: RefusalReason::Signature,
    });
    report.key_ids = Some(vec![1]);
    send(&mut connection, &report).await;

    assert_eq!(record(&mut connection).await.refusal, None);
}

/// A delivery that failed its signature, then a whole one: the device holds the set, so
/// the refusal is no longer shown.
#[tokio::test]
async fn a_signature_refusal_is_cleared_once_the_set_is_held() {
    let (_dir, mut connection) = migrated().await;
    device_with_set(&mut connection).await;
    let refusal = report::decode(&vectors::read("report/ok-refusal-signature.hex")).unwrap();
    send(&mut connection, &refusal).await;

    let mut holding = changes(refusal.sequence + 1);
    holding.held_set = Some(8);
    send(&mut connection, &holding).await;

    let device = record(&mut connection).await;
    assert_eq!(device.refusal, None);
    assert_eq!(device.held_set, Some(8));
}

/// Set 0 names no set, so only a refusal on signature is taken to mean the current one.
#[tokio::test]
async fn a_refusal_naming_set_0_for_another_reason_is_not_recorded() {
    let (_dir, mut connection) = migrated().await;
    device_with_set(&mut connection).await;

    let mut report = changes(2);
    report.refusal = Some(Refusal {
        set: 0,
        reason: RefusalReason::Malformed,
    });
    send(&mut connection, &report).await;

    assert_eq!(record(&mut connection).await.refusal, None);
}

#[tokio::test]
async fn a_refusal_of_another_set_is_not_recorded() {
    let (_dir, mut connection) = migrated().await;
    device_with_set(&mut connection).await;

    let mut report = changes(2);
    report.held_set = Some(7);
    report.refusal = Some(Refusal {
        set: 6,
        reason: RefusalReason::Older,
    });
    send(&mut connection, &report).await;

    assert_eq!(record(&mut connection).await.refusal, None);
}

/// A repeat of the report last recorded says nothing new, so it answers no request made
/// since it was first heard.
#[tokio::test]
async fn a_repeated_report_is_ignored() {
    let (_dir, mut connection) = migrated().await;
    let report = full(1, vec![state("a", FlagState::OnTrial)]);
    send(&mut connection, &report).await;
    run(
        &mut connection,
        "UPDATE devices SET full_report_requested = 1",
    )
    .await;

    let outcome = send(&mut connection, &report).await;

    assert_eq!(outcome, Outcome::Ignored);
    assert!(record(&mut connection).await.full_report_requested);
}

/// Under one sequence number, a report taken before the one recorded is ignored, and one
/// taken after it is applied.
#[tokio::test]
async fn take_numbers_order_reports_under_one_sequence_number() {
    let (_dir, mut connection) = migrated().await;
    let taken = |take: u64, reported: FlagState| Report {
        states: vec![state("a", reported)],
        take: Some(take),
        ..changes(2)
    };
    send(&mut connection, &full(1, Vec::new())).await;
    send(&mut connection, &taken(0x20001, FlagState::OnTrial)).await;

    let older = send(&mut connection, &taken(0x10002, FlagState::Off)).await;
    assert_eq!(older, Outcome::Ignored);
    assert_eq!(
        record(&mut connection).await.flags,
        vec![flag("a", FlagState::OnTrial)]
    );

    let newer = send(&mut connection, &taken(0x20002, FlagState::Confirmed)).await;
    assert_eq!(newer, Outcome::Recorded);
    assert_eq!(
        record(&mut connection).await.flags,
        vec![flag("a", FlagState::Confirmed)]
    );
}

#[tokio::test]
async fn a_report_naming_another_device_is_refused_and_changes_nothing() {
    let (_dir, mut connection) = migrated().await;

    let result = apply(
        &mut connection,
        "default",
        "other",
        Some(&full(1, Vec::new())),
        100,
    )
    .await;

    assert!(matches!(result, Err(ApplyError::Invalid(_))), "{result:?}");
    assert_eq!(
        device(&mut connection, "default", "other").await.unwrap(),
        None
    );
}

#[tokio::test]
async fn a_number_beyond_what_the_database_holds_is_refused_and_changes_nothing() {
    let (_dir, mut connection) = migrated().await;
    send(
        &mut connection,
        &full(1, vec![state("a", FlagState::OnTrial)]),
    )
    .await;

    let mut report = changes(2);
    report.states = vec![reverted("a", RevertReason::Reset, u64::MAX)];
    let result = apply(&mut connection, "default", "d", Some(&report), 200).await;

    assert!(matches!(result, Err(ApplyError::Invalid(_))), "{result:?}");
    let device = record(&mut connection).await;
    assert_eq!(device.report_sequence, Some(1));
    assert_eq!(device.last_check_in, 100);
    assert_eq!(device.flags, vec![flag("a", FlagState::OnTrial)]);
}

#[tokio::test]
async fn an_older_first_report_with_no_key_ids_leaves_those_on_record() {
    let (_dir, mut connection) = migrated().await;
    send(&mut connection, &full(1, Vec::new())).await;
    let first = Report {
        key_ids: None,
        ..full(0, Vec::new())
    };

    send(&mut connection, &first).await;

    assert_eq!(record(&mut connection).await.key_ids, Some(vec![1, 2]));
}

#[tokio::test]
async fn a_take_number_beyond_what_the_database_holds_is_refused_and_changes_nothing() {
    let (_dir, mut connection) = migrated().await;
    send(&mut connection, &full(1, Vec::new())).await;
    let report = Report {
        take: Some(u64::MAX),
        states: vec![state("a", FlagState::OnTrial)],
        ..changes(2)
    };

    let result = apply(&mut connection, "default", "d", Some(&report), 200).await;

    assert!(matches!(result, Err(ApplyError::Invalid(_))), "{result:?}");
    let device = record(&mut connection).await;
    assert_eq!(device.report_sequence, Some(1));
    assert_eq!(device.flags, Vec::new());
}

#[tokio::test]
async fn a_device_that_never_checked_in_has_no_record() {
    let (_dir, mut connection) = migrated().await;
    assert_eq!(device(&mut connection, "default", "d").await.unwrap(), None);
}
