//! A check-in, as the connector call makes it: the report is applied, the device is
//! resolved, a set is built and signed only when its content changed or a full report was
//! requested, and the stored set is returned until the device holds or refuses it.

use iof_server_test_support::database as test_database;

use std::cell::RefCell;
use std::os::unix::fs::PermissionsExt;

use iof_server::database::Pool;
use p256::ecdsa::signature::Verifier;
use p256::ecdsa::{Signature, VerifyingKey};

use iof_protocol::flag_set::{
    Flag, FlagSet, Limit, Protocol, Version, encode, listed_on, protected, to_be_signed,
};
use iof_protocol::report::{
    Declared, FlagState, Full, Refusal, RefusalReason, Report, RevertReason, State,
};
use iof_protocol::vectors::{self, open_sign1};
use iof_server::config::SignerConfig;
use iof_server::database;
use iof_server::sets::{CheckInError, check_in};
use iof_server::signer::Signer;

/// The time of the first check-in, in Unix milliseconds.
const T: i64 = 1_764_547_200_000;

thread_local! {
    /// The time each set the test's device was given was built, and its number.
    static NUMBERS: RefCell<Vec<(i64, i64)>> = const { RefCell::new(Vec::new()) };
}

/// The number of the set built at `at`. On SQLite it is the time, which the tests keep after
/// the last number given; on PostgreSQL the next of its sequence (IOF-408), which starts
/// at the clock, as the latest check-in at `at` recorded it.
fn n(at: i64) -> i64 {
    if std::env::var_os("IOF_TEST_POSTGRES").is_none() {
        return at;
    }
    NUMBERS.with_borrow(|numbers| {
        let found = numbers.iter().rev().find(|(built, _)| *built == at);
        found
            .unwrap_or_else(|| panic!("no set was built at {at}"))
            .1
    })
}

struct Setup {
    _dir: tempfile::TempDir,
    database: Pool,
    signer: Signer,
}

/// A migrated database and a file signer holding the shared test key 1.
async fn setup() -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let path = test_database::database(dir.path());
    database::migrate(&path).await.unwrap();
    let pool = database::pool(&path).await.unwrap();
    let signer = file_signer(&dir, 1);
    Setup {
        _dir: dir,
        database: pool,
        signer,
    }
}

/// A file signer in `dir` holding only shared test key `key_id`.
fn file_signer(dir: &tempfile::TempDir, key_id: u64) -> Signer {
    let key = dir.path().join(format!("signing-{key_id}.pem"));
    std::fs::copy(
        vectors::path(&format!("keys/key-{key_id}-private.pem")),
        &key,
    )
    .unwrap();
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
    Signer::open(&SignerConfig::File { path: key, key_id }).unwrap()
}

impl Setup {
    async fn check_in(&mut self, report: Option<&Report>, now: i64) -> Option<Vec<u8>> {
        let served = check_in(
            &self.database,
            Some(&self.signer),
            "default",
            "d",
            report,
            now,
        )
        .await
        .unwrap();
        let stored: Option<i64> =
            sqlx::query_scalar("SELECT number FROM device_sets WHERE device_id = 'd'")
                .fetch_optional(self.database.raw())
                .await
                .unwrap();
        if let Some(number) = stored {
            NUMBERS.with_borrow_mut(|numbers| {
                if !numbers.iter().any(|(_, given)| *given == number) {
                    numbers.push((now, number));
                }
            });
        }
        served
    }

    /// The key IDs on record for the device.
    async fn key_ids(&mut self) -> Option<Vec<u64>> {
        let mut connection = self.database.raw().acquire().await.unwrap();
        iof_server::reports::device(&mut connection, "default", "d")
            .await
            .unwrap()
            .unwrap()
            .key_ids
    }

    /// The reason the device's set is marked refused, if it is.
    async fn refused(&mut self) -> Option<String> {
        sqlx::query_scalar("SELECT refusal_reason FROM device_sets WHERE device_id = 'd'")
            .fetch_one(self.database.raw())
            .await
            .unwrap()
    }

    async fn run(&mut self, sql: &'static str) {
        test_database::write(&self.database, sql).await;
    }
}

/// The payload of a set, after checking that it is a COSE_Sign1 message whose signature
/// by test key 1 verifies.
fn payload(message: &[u8]) -> Vec<u8> {
    let (header, payload, signature) = open_sign1(message);
    let signature = Signature::from_slice(&signature).unwrap();
    assert_eq!(header, protected(1));
    let point = vectors::read("keys/key-1-public.hex");
    VerifyingKey::from_sec1_bytes(&point)
        .unwrap()
        .verify(&to_be_signed(&header, &payload), &signature)
        .unwrap();
    payload
}

/// A set for device `d` built at `at` and nothing listed.
fn set(at: i64) -> FlagSet {
    FlagSet {
        protocol: Protocol::V1,
        device_id: "d".to_owned(),
        number: n(at) as u64,
        flags: Vec::new(),
        disabled: Vec::new(),
        full_report: false,
    }
}

fn on(name: &str) -> Flag {
    Flag {
        name: name.to_owned(),
        limits: Vec::new(),
        retry: None,
    }
}

/// A refusal on signature, under a number lower than the last one `settled` records, from
/// a device that holds no set and the keys `key_ids`.
fn signature_refusal(key_ids: Vec<u64>) -> Report {
    Report {
        sequence: 0,
        full: None,
        key_ids: Some(key_ids),
        refusal: Some(Refusal {
            set: 0,
            reason: RefusalReason::Signature,
        }),
        ..full(0, None)
    }
}

/// A full report from `d`: firmware 1.0.0 on revision r1, declaring `a` and `b`,
/// holding `held` and key 1.
fn full(sequence: u64, held: Option<u64>) -> Report {
    Report {
        version: (1, 0),
        device_id: "d".to_owned(),
        sequence,
        held_set: held,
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
                    restart: false,
                },
            ],
        }),
        states: Vec::new(),
        refusal: None,
        key_ids: Some(vec![1]),
        fields: None,
        take: None,
    }
}

/// A changes-only report from `d` that says it holds `held`.
fn holds(sequence: u64, held: u64) -> Report {
    Report {
        full: None,
        key_ids: None,
        held_set: Some(held),
        ..full(sequence, None)
    }
}

/// Flags `a`, `b` and `c` exist, `a` is on for all devices, and `d` has reported in full
/// and holds the set it was sent at `T`. Returns that set's number.
async fn settled(setup: &mut Setup) -> i64 {
    setup
        .run(
            "INSERT INTO flags (name, created_at) VALUES ('a', 1), ('b', 1), ('c', 1);
             INSERT INTO settings (flag, scope, scope_id, value) VALUES ('a', 'all', '', 'on');",
        )
        .await;
    let sent = setup.check_in(Some(&full(1, None)), T).await.unwrap();
    assert_eq!(
        payload(&sent),
        encode(&FlagSet {
            flags: vec![on("a")],
            ..set(T)
        })
    );
    assert_eq!(
        setup.check_in(Some(&holds(2, n(T) as u64)), T + 1).await,
        None
    );
    n(T)
}

#[tokio::test]
async fn a_new_device_gets_an_empty_set_that_asks_for_a_full_report() {
    let mut setup = setup().await;

    let sent = setup.check_in(None, T).await.unwrap();

    let expected = FlagSet {
        full_report: true,
        ..set(T)
    };
    assert_eq!(payload(&sent), encode(&expected));
}

/// IOF-113, IOF-19: the same set, not a new one, until the device holds it.
#[tokio::test]
async fn the_stored_set_is_offered_again_until_the_device_holds_it() {
    let mut setup = setup().await;
    let first = setup.check_in(None, T).await.unwrap();

    let second = setup.check_in(None, T + 1000).await.unwrap();
    let third = setup.check_in(Some(&full(1, None)), T + 2000).await;

    assert_eq!(second, first);
    // The full report ends the request, and the device declares no flag that exists, so
    // the content is unchanged and the set still unheld.
    assert_eq!(third, Some(first.clone()));
    assert_eq!(
        setup.check_in(Some(&holds(2, n(T) as u64)), T + 3000).await,
        None
    );
}

/// IOF-19: once the device holds the set and nothing changed, a check-in returns nothing.
#[tokio::test]
async fn nothing_is_returned_while_nothing_changed() {
    let mut setup = setup().await;
    settled(&mut setup).await;

    let idle = [
        setup.check_in(None, T + 1000).await,
        setup.check_in(Some(&holds(3, n(T) as u64)), T + 2000).await,
    ];

    assert_eq!(idle, [None, None]);
}

/// IOF-15: changes made while the device was away arrive as one set with the last state.
#[tokio::test]
async fn a_device_that_missed_changes_gets_the_current_set() {
    let mut setup = setup().await;
    settled(&mut setup).await;
    setup
        .run("INSERT INTO settings (flag, scope, scope_id, value) VALUES ('b', 'all', '', 'on')")
        .await;
    setup
        .run("UPDATE settings SET value = 'off' WHERE flag = 'b'")
        .await;
    setup
        .run("INSERT INTO settings (flag, scope, scope_id, value) VALUES ('b', 'device', 'd', 'on'), ('c', 'device', 'd', 'on')")
        .await;

    let sent = setup.check_in(None, T + 5000).await.unwrap();

    let expected = FlagSet {
        flags: vec![on("a"), on("b")],
        ..set(T + 5000)
    };
    // `c` is set on but `d` does not declare it, so it is left out.
    assert_eq!(payload(&sent), encode(&expected));
}

/// A set is built only when its content changed: a change undone before the device
/// checks in signs nothing.
#[tokio::test]
async fn a_change_undone_before_the_check_in_builds_no_set() {
    let mut setup = setup().await;
    settled(&mut setup).await;
    setup
        .run(
            "INSERT INTO settings (flag, scope, scope_id, value) VALUES ('b', 'device', 'd', 'on')",
        )
        .await;
    setup.run("DELETE FROM settings WHERE flag = 'b'").await;

    assert_eq!(setup.check_in(None, T + 5000).await, None);
}

/// IOF-35: a disabled flag is named as such in the device's next set, and no longer listed on.
#[tokio::test]
async fn a_disabled_flag_is_off_in_the_next_set() {
    let mut setup = setup().await;
    settled(&mut setup).await;
    setup
        .run("INSERT INTO disabled_flags (flag, disabled_by, disabled_at) VALUES ('a', 'alice', 2)")
        .await;

    let sent = setup.check_in(None, T + 5000).await.unwrap();

    let expected = FlagSet {
        disabled: vec!["a".to_owned()],
        ..set(T + 5000)
    };
    assert_eq!(payload(&sent), encode(&expected));
}

/// IOF-126: an operator's request for a full report builds a new set with the same
/// content, once.
#[tokio::test]
async fn a_full_report_request_builds_one_new_set_that_carries_it() {
    let mut setup = setup().await;
    settled(&mut setup).await;
    setup
        .run("UPDATE devices SET full_report_requested = 1")
        .await;

    let sent = setup.check_in(None, T + 5000).await.unwrap();
    let again = setup.check_in(None, T + 6000).await.unwrap();

    let expected = FlagSet {
        flags: vec![on("a")],
        full_report: true,
        ..set(T + 5000)
    };
    assert_eq!(payload(&sent), encode(&expected));
    assert_eq!(again, sent);
}

/// A full report that ends the request does not build a set just to drop the request.
#[tokio::test]
async fn the_full_report_that_answers_a_request_builds_no_set() {
    let mut setup = setup().await;
    settled(&mut setup).await;
    setup
        .run("UPDATE devices SET full_report_requested = 1")
        .await;
    setup.check_in(None, T + 5000).await.unwrap();

    let answered = setup
        .check_in(Some(&full(3, Some(n(T + 5000) as u64))), T + 6000)
        .await;

    assert_eq!(answered, None);
}

/// IOF-126: a request for a full report reaches a device that already holds a set asking
/// for one, as a new set, since the device answered the one it holds.
#[tokio::test]
async fn a_full_report_request_reaches_a_device_holding_a_set_that_asked_for_one() {
    let mut setup = setup().await;
    setup.check_in(None, T).await.unwrap();
    assert_eq!(
        setup
            .check_in(Some(&full(1, Some(n(T) as u64))), T + 1000)
            .await,
        None
    );
    setup
        .run("UPDATE devices SET full_report_requested = 1")
        .await;

    let sent = setup.check_in(None, T + 2000).await;

    let expected = FlagSet {
        full_report: true,
        ..set(T + 2000)
    };
    assert_eq!(sent.map(|sent| payload(&sent)), Some(encode(&expected)));
}

/// IOF-19: a refused set that carries a request for a full report is not built again with
/// the same content, which the device would refuse again. The request waits for the next
/// set the content needs, and goes with it.
#[tokio::test]
async fn a_refused_set_carrying_a_request_is_not_rebuilt_until_the_content_changes() {
    let mut setup = setup().await;
    settled(&mut setup).await;
    setup
        .run("UPDATE devices SET full_report_requested = 1")
        .await;
    setup.check_in(None, T + 1000).await.unwrap();
    let mut refusal = holds(3, n(T) as u64);
    refusal.refusal = Some(Refusal {
        set: n(T + 1000) as u64,
        reason: RefusalReason::TooLarge,
    });

    let refused = setup.check_in(Some(&refusal), T + 2000).await;
    let later = setup.check_in(None, T + 3000).await;
    setup
        .run("INSERT INTO settings (flag, scope, scope_id, value) VALUES ('b', 'all', '', 'on')")
        .await;
    let changed = setup.check_in(None, T + 4000).await;

    let expected = FlagSet {
        flags: vec![on("a"), on("b")],
        full_report: true,
        ..set(T + 4000)
    };
    assert_eq!(
        (refused, later, changed.map(|sent| payload(&sent))),
        (None, None, Some(encode(&expected)))
    );
}

#[tokio::test]
async fn a_refused_set_is_not_offered_again() {
    let mut setup = setup().await;
    settled(&mut setup).await;
    setup
        .run("INSERT INTO settings (flag, scope, scope_id, value) VALUES ('b', 'all', '', 'on')")
        .await;
    setup.check_in(None, T + 5000).await.unwrap();
    let mut refusal = holds(3, n(T) as u64);
    refusal.refusal = Some(Refusal {
        set: n(T + 5000) as u64,
        reason: RefusalReason::TooLarge,
    });

    let refused = setup.check_in(Some(&refusal), T + 6000).await;
    let later = setup.check_in(None, T + 7000).await;

    assert_eq!((refused, later), (None, None));
}

/// A refusal on signature names set 0, which is not the number of the stored set, so the
/// set is still offered: a message anyone could write on the device link cannot stop it.
#[tokio::test]
async fn a_signature_refusal_naming_set_0_leaves_the_set_offered() {
    let mut setup = setup().await;
    settled(&mut setup).await;
    setup
        .run("INSERT INTO settings (flag, scope, scope_id, value) VALUES ('b', 'all', '', 'on')")
        .await;
    let sent = setup.check_in(None, T + 5000).await.unwrap();
    let mut refusal = holds(3, n(T) as u64);
    refusal.refusal = Some(Refusal {
        set: 0,
        reason: RefusalReason::Signature,
    });

    let offered = setup.check_in(Some(&refusal), T + 6000).await;

    assert_eq!(offered, Some(sent));
}

/// Set numbers only increase, even when the clock is behind the last one issued.
#[tokio::test]
async fn a_set_number_follows_the_last_when_the_clock_is_behind() {
    let mut setup = setup().await;
    settled(&mut setup).await;
    setup
        .run("INSERT INTO settings (flag, scope, scope_id, value) VALUES ('b', 'all', '', 'on')")
        .await;

    let sent = setup.check_in(None, T - 60_000).await.unwrap();

    // The clock floors each number on SQLite, and on PostgreSQL does not (IOF-408).
    let number = if std::env::var_os("IOF_TEST_POSTGRES").is_some() {
        assert!(n(T - 60_000) > n(T));
        n(T - 60_000)
    } else {
        T + 1
    };
    let expected = FlagSet {
        flags: vec![on("a"), on("b")],
        number: number as u64,
        ..set(T)
    };
    assert_eq!(payload(&sent), encode(&expected));
}

/// The set carries a flag's firmware limits and its retry, and leaves out a flag outside
/// its hardware limits and one the device reverted without a retry.
#[tokio::test]
async fn limits_retries_and_reverts_reach_the_set() {
    let mut setup = setup().await;
    setup
        .run(
            "INSERT INTO flags (name, created_at) VALUES ('a', 1), ('b', 1), ('c', 1), ('e', 1);
             INSERT INTO settings (flag, scope, scope_id, value) VALUES ('a', 'all', '', 'on'), ('b', 'all', '', 'on'),
                 ('c', 'all', '', 'on'), ('e', 'all', '', 'on');
             INSERT INTO flag_limits (flag, kind, value) VALUES ('a', 'firmware_exact', '0.9.0-rc1');
             INSERT INTO flag_limits (flag, kind, range_min, range_max)
                 VALUES ('a', 'firmware_range', '1.0.0', NULL),
                        ('a', 'firmware_range', NULL, '0.5.0');
             INSERT INTO flag_limits (flag, kind, value) VALUES ('c', 'hardware', 'r2');",
        )
        .await;
    let mut report = full(1, None);
    report.full.as_mut().unwrap().declared = ["a", "b", "c", "e"]
        .map(|name| Declared {
            name: name.to_owned(),
            restart: false,
        })
        .to_vec();
    let revert = |name: &str, number| State {
        name: name.to_owned(),
        state: FlagState::Reverted,
        waiting_for_restart: false,
        revert_reason: Some(RevertReason::Failure),
        revert_number: Some(number),
        confirmed_by_condition: false,
    };
    report.states = vec![revert("b", 4), revert("e", 5)];
    setup.check_in(Some(&report), T).await;
    iof_server::reports::retry(
        &mut *test_database::connection(&setup.database).await,
        "default",
        "b",
        Some("d"),
        "alice",
        T,
    )
    .await
    .unwrap();

    let sent = setup.check_in(None, T + 1000).await.unwrap();

    let version = |text: &str| Version::parse(text).unwrap();
    let expected = FlagSet {
        flags: vec![
            Flag {
                limits: vec![
                    Limit::Exact("0.9.0-rc1".to_owned()),
                    Limit::Range {
                        min: Some(version("1.0.0")),
                        max: None,
                    },
                    Limit::Range {
                        min: None,
                        max: Some(version("0.5.0")),
                    },
                ],
                ..on("a")
            },
            Flag {
                retry: Some(4),
                ..on("b")
            },
        ],
        ..set(T + 1000)
    };
    assert_eq!(payload(&sent), encode(&expected));
}

/// A group's setting reaches the devices in it, and any group that sets a flag off wins.
#[tokio::test]
async fn group_settings_reach_their_devices() {
    let mut setup = setup().await;
    settled(&mut setup).await;
    setup
        .run(
            "INSERT INTO groups (name, created_at) VALUES ('g1', 1), ('g2', 1), ('g3', 1);
             INSERT INTO group_devices (group_name, device_id) VALUES ('g1', 'd'), ('g2', 'd'), ('g3', 'other');
             INSERT INTO settings (flag, scope, scope_id, value) VALUES ('b', 'group', 'g1', 'on'),
                 ('a', 'group', 'g1', 'on'), ('a', 'group', 'g2', 'off'),
                 ('b', 'group', 'g3', 'off');",
        )
        .await;

    let sent = setup.check_in(None, T + 5000).await.unwrap();

    let expected = FlagSet {
        flags: vec![on("b")],
        ..set(T + 5000)
    };
    assert_eq!(payload(&sent), encode(&expected));
}

/// IOF-57: a group's percentage that does not take a device in leaves it to its other
/// groups, so the inner ring's on reaches it; a percentage that takes it in for none of its
/// groups keeps it off, whatever all devices say.
#[tokio::test]
async fn a_groups_percentage_leaves_a_device_it_does_not_take_in_to_its_other_groups() {
    let mut setup = setup().await;
    settled(&mut setup).await;
    // d is bucket 4 of b and bucket 82 of a, so neither 4% nor 50% takes it in. All devices
    // have a on already.
    setup
        .run(
            "INSERT INTO groups (name, created_at) VALUES ('employees', 1), ('beta', 1);
             INSERT INTO group_devices (group_name, device_id) VALUES ('employees', 'd'), ('beta', 'd');
             INSERT INTO settings (flag, scope, scope_id, value) VALUES
                 ('b', 'group', 'employees', 'on'), ('b', 'group', 'beta', '4%'),
                 ('a', 'group', 'beta', '50%');",
        )
        .await;

    let sent = setup.check_in(None, T + 5000).await.unwrap();

    let expected = FlagSet {
        flags: vec![on("b")],
        ..set(T + 5000)
    };
    assert_eq!(payload(&sent), encode(&expected));
}

/// IOF-135: a device that refuses a set on signature lists the keys it holds, and IoF
/// signs the set again with one of them. While the signer offers none of them, IoF offers
/// nothing the device would refuse.
#[tokio::test]
async fn a_signature_refusal_with_key_ids_is_answered_with_a_held_key() {
    let mut setup = setup().await;
    setup.signer = file_signer(&setup._dir, 2);
    let sent = setup.check_in(None, T).await.unwrap();
    assert_eq!(open_sign1(&sent).0, protected(2));
    let mut refusal = full(1, None);
    refusal.refusal = Some(Refusal {
        set: 0,
        reason: RefusalReason::Signature,
    });

    let unsigned = setup.check_in(Some(&refusal), T + 1000).await;
    let later = setup.check_in(None, T + 2000).await;
    setup.signer = file_signer(&setup._dir, 1);
    let resigned = setup.check_in(None, T + 3000).await.unwrap();

    assert_eq!((unsigned, later), (None, None));
    let expected = FlagSet {
        full_report: false,
        ..set(T + 3000)
    };
    assert_eq!(payload(&resigned), encode(&expected));
}

/// A factory-reset device with new keys: its full report from 0 reads as a late copy of
/// its first, but its keys count, so a signer that holds none of the old ones can still
/// ask it for the full report that is heard (IOF-135, IOF-280).
#[tokio::test]
async fn a_reset_device_with_new_keys_gets_a_set_signed_with_one() {
    let mut setup = setup().await;
    settled(&mut setup).await;
    setup.signer = file_signer(&setup._dir, 2);
    let mut reset = full(0, None);
    reset.key_ids = Some(vec![2]);

    let sent = setup.check_in(Some(&reset), T + 1000).await.unwrap();

    assert_eq!(open_sign1(&sent).0, protected(2));
}

/// The same device while the signer still offers a recorded key: the set signed with it
/// is refused, and IoF takes the keys from the refusal although its number is old.
#[tokio::test]
async fn a_reset_device_that_refuses_the_old_key_is_answered_with_one_it_holds() {
    let mut setup = setup().await;
    settled(&mut setup).await;
    let mut reset = full(0, None);
    reset.key_ids = Some(vec![2]);
    let sent = setup.check_in(Some(&reset), T + 1000).await.unwrap();
    assert_eq!(open_sign1(&sent).0, protected(1));
    let refusal = Report {
        sequence: 1,
        full: None,
        refusal: Some(Refusal {
            set: 0,
            reason: RefusalReason::Signature,
        }),
        ..reset
    };
    setup.signer = file_signer(&setup._dir, 2);

    let resigned = setup.check_in(Some(&refusal), T + 2000).await.unwrap();

    let (header, payload, _) = open_sign1(&resigned);
    assert_eq!(header, protected(2));
    let expected = FlagSet {
        flags: vec![on("a")],
        full_report: true,
        ..set(T + 2000)
    };
    assert_eq!(payload, encode(&expected));
}

/// A reset device that refuses its set for its content is not offered it again.
#[tokio::test]
async fn a_reset_device_s_refusal_of_the_current_set_is_recorded() {
    let mut setup = setup().await;
    settled(&mut setup).await;
    setup
        .check_in(Some(&full(0, None)), T + 1000)
        .await
        .unwrap();
    let refusal = Report {
        sequence: 1,
        full: None,
        refusal: Some(Refusal {
            set: n(T + 1000) as u64,
            reason: RefusalReason::TooLarge,
        }),
        ..full(1, None)
    };

    let mut of_another = refusal.clone();
    of_another.refusal = Some(Refusal {
        set: n(T) as u64,
        reason: RefusalReason::TooLarge,
    });

    let offered = setup.check_in(Some(&of_another), T + 2000).await;
    let served = setup.check_in(Some(&refusal), T + 3000).await;

    assert!(offered.is_some());
    assert_eq!(served, None);
}

/// A reset device with no key the signer offers is offered no set, and its refusal shows.
#[tokio::test]
async fn a_reset_device_s_signature_refusal_with_no_key_offered_is_recorded() {
    let mut setup = setup().await;
    settled(&mut setup).await;
    let mut reset = full(0, None);
    reset.key_ids = Some(vec![2]);
    setup.check_in(Some(&reset), T + 1000).await.unwrap();

    setup
        .check_in(Some(&signature_refusal(vec![2])), T + 2000)
        .await;

    assert_eq!(setup.refused().await, Some("signature".to_owned()));
}

/// A refusal on signature names no set. One from a device that holds the key the current
/// set is signed with may be a late copy about an earlier set, and marks nothing.
#[tokio::test]
async fn a_late_signature_refusal_naming_the_signing_key_marks_no_set() {
    let mut setup = setup().await;
    settled(&mut setup).await;
    setup
        .check_in(Some(&full(0, None)), T + 1000)
        .await
        .unwrap();

    setup
        .check_in(Some(&signature_refusal(vec![1])), T + 2000)
        .await;

    assert_eq!(setup.refused().await, None);
}

/// An old signature refusal that arrives when no full report is asked for changes nothing.
#[tokio::test]
async fn a_late_signature_refusal_changes_no_keys() {
    let mut setup = setup().await;
    settled(&mut setup).await;
    let late = Report {
        sequence: 0,
        full: None,
        held_set: None,
        key_ids: Some(vec![2]),
        refusal: Some(Refusal {
            set: 0,
            reason: RefusalReason::Signature,
        }),
        ..full(0, None)
    };
    setup.signer = file_signer(&setup._dir, 2);

    let served = setup.check_in(Some(&late), T + 1000).await;

    assert_eq!(served, None);
}

/// With no full report asked for, an old signature refusal changes neither the keys on
/// record nor the set the device has yet to take.
#[tokio::test]
async fn a_late_signature_refusal_with_no_request_changes_nothing() {
    let mut setup = setup().await;
    settled(&mut setup).await;
    setup
        .run("INSERT INTO settings (flag, scope, scope_id, value) VALUES ('b', 'all', '', 'on')")
        .await;
    assert!(setup.check_in(None, T + 1000).await.is_some());

    setup
        .check_in(Some(&signature_refusal(vec![2])), T + 2000)
        .await;

    assert_eq!(setup.key_ids().await, Some(vec![1]));
    assert_eq!(setup.refused().await, None);
}

/// A reset device holds no set until it accepts one, so an old refusal on signature from
/// a device holding a set is a late copy, and changes nothing.
#[tokio::test]
async fn an_older_signature_refusal_from_a_device_holding_a_set_changes_nothing() {
    let mut setup = setup().await;
    settled(&mut setup).await;
    setup
        .check_in(Some(&full(0, None)), T + 1000)
        .await
        .unwrap();
    let mut late = signature_refusal(vec![2]);
    late.held_set = Some(n(T) as u64);

    setup.check_in(Some(&late), T + 2000).await;

    assert_eq!(setup.key_ids().await, Some(vec![1]));
    assert_eq!(setup.refused().await, None);
}

/// A set refused for its content is not signed again when the device's keys change: it
/// would be refused again.
#[tokio::test]
async fn a_set_refused_for_its_content_is_not_signed_again_for_a_new_key() {
    let mut setup = setup().await;
    setup.check_in(None, T).await.unwrap();
    let mut refusal = full(1, None);
    refusal.refusal = Some(Refusal {
        set: n(T) as u64,
        reason: RefusalReason::TooLarge,
    });
    refusal.key_ids = Some(vec![2]);
    setup.signer = file_signer(&setup._dir, 2);

    let served = setup.check_in(Some(&refusal), T + 1000).await;

    assert_eq!(served, None);
}

/// A set refused for its content and signed with a key the device no longer holds does
/// not hold back a change of content: a disabled flag reaches the device signed with a key it holds.
#[tokio::test]
async fn disabling_reaches_a_device_whose_refused_set_is_signed_with_a_key_not_held() {
    let mut setup = setup().await;
    setup
        .run("INSERT INTO flags (name, created_at) VALUES ('a', 1)")
        .await;
    setup.check_in(Some(&full(1, None)), T).await.unwrap();
    let mut refusal = full(2, None);
    refusal.refusal = Some(Refusal {
        set: n(T) as u64,
        reason: RefusalReason::TooLarge,
    });
    refusal.key_ids = Some(vec![2]);
    setup.check_in(Some(&refusal), T + 1000).await;
    setup.signer = file_signer(&setup._dir, 2);
    setup
        .run("INSERT INTO disabled_flags (flag, disabled_by, disabled_at) VALUES ('a', 'alice', 2)")
        .await;

    let sent = setup.check_in(None, T + 2000).await.unwrap();

    let (header, payload, _) = open_sign1(&sent);
    assert_eq!(header, protected(2));
    let expected = FlagSet {
        disabled: vec!["a".to_owned()],
        ..set(T + 2000)
    };
    assert_eq!(payload, encode(&expected));
}

/// A set signed with a key the device holds is served as it is, signature refusal or not.
#[tokio::test]
async fn a_signature_refusal_naming_a_held_key_signs_nothing_again() {
    let mut setup = setup().await;
    let sent = setup.check_in(None, T).await.unwrap();
    let mut refusal = full(1, None);
    refusal.refusal = Some(Refusal {
        set: 0,
        reason: RefusalReason::Signature,
    });

    let served = setup.check_in(Some(&refusal), T + 1000).await;

    assert_eq!(served, Some(sent));
}

/// When no set can be signed, the report is still recorded and no set is served: the
/// stored one is from before the change, which here turns a flag on, and could as well be
/// from before a disable.
#[tokio::test]
async fn a_signer_failure_serves_no_set() {
    let mut setup = setup().await;
    setup.check_in(None, T).await.unwrap();
    setup
        .run(
            "INSERT INTO flags (name, created_at) VALUES ('a', 1);
              INSERT INTO settings (flag, scope, scope_id, value) VALUES ('a', 'all', '', 'on');",
        )
        .await;
    // The device holds key 1, but the signer now offers only key 2.
    setup.signer = file_signer(&setup._dir, 2);

    let served = setup.check_in(Some(&full(1, None)), T + 1000).await;

    assert_eq!(served, None);
    let device = iof_server::reports::device(
        &mut setup.database.raw().acquire().await.unwrap(),
        "default",
        "d",
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(device.report_sequence, Some(1));
}

#[tokio::test]
async fn a_signer_failure_with_no_stored_set_serves_nothing() {
    let mut setup = setup().await;
    let mut report = full(1, None);
    report.key_ids = Some(vec![2]);

    assert_eq!(setup.check_in(Some(&report), T).await, None);
}

#[tokio::test]
async fn a_report_naming_another_device_is_invalid_and_records_nothing() {
    let setup = setup().await;
    let mut report = full(1, None);
    report.device_id = "other".to_owned();

    let result = check_in(
        &setup.database,
        Some(&setup.signer),
        "default",
        "d",
        Some(&report),
        T,
    )
    .await;

    assert_eq!(
        result,
        Err(CheckInError::Invalid(
            "the report names device \"other\", not \"d\"".to_owned()
        ))
    );
    let device = iof_server::reports::device(
        &mut setup.database.raw().acquire().await.unwrap(),
        "default",
        "d",
    )
    .await
    .unwrap();
    assert_eq!(device, None);
}

// Percentage rollout: IOF-57, IOF-180 to IOF-183. The bucket of `d` is 82 for the flag
// `a` and 4 for the flag `b` (the hash is in design/percentage.md).

/// IOF-183: the set a percentage that takes the device in gives is the set `on` gives, so
/// a device and the protocol see no difference. IOF-182: lowering the percentage past the
/// device leaves the flag out of its next set, which turns it off.
#[tokio::test]
async fn a_device_gets_on_or_off_from_a_percentage_and_nothing_else() {
    let mut setup = setup().await;
    let held = settled(&mut setup).await;

    // 83% still takes d in, so its content is as under `on` and nothing is signed.
    setup
        .run("UPDATE settings SET value = '83%' WHERE flag = 'a'")
        .await;
    assert_eq!(setup.check_in(None, T + 10).await, None);

    setup
        .run("UPDATE settings SET value = '82%' WHERE flag = 'a'")
        .await;
    let lowered = setup.check_in(None, T + 20).await.unwrap();
    assert_eq!(payload(&lowered), encode(&set(T + 20)));
    assert!(held < n(T + 20));

    setup
        .run("UPDATE settings SET value = '100%' WHERE flag = 'a'")
        .await;
    let raised = setup.check_in(None, T + 30).await.unwrap();
    assert_eq!(
        payload(&raised),
        encode(&FlagSet {
            flags: vec![on("a")],
            ..set(T + 30)
        })
    );
}

/// IOF-180: the same devices are in after the server restarts.
#[tokio::test]
async fn a_percentage_takes_the_same_device_in_after_a_restart() {
    let mut setup = setup().await;
    settled(&mut setup).await;
    setup
        .run(
            "UPDATE settings SET value = '82%' WHERE flag = 'a';
             INSERT INTO settings (flag, scope, scope_id, value) VALUES ('b', 'all', '', '5%');",
        )
        .await;
    let before = setup.check_in(None, T + 10).await.unwrap();

    setup.database.close().await;
    setup.database = database::pool(test_database::database(setup._dir.path()))
        .await
        .unwrap();

    // The content is unchanged, so the stored set is offered again and not rebuilt.
    assert_eq!(setup.check_in(None, T + 20).await, Some(before.clone()));
    assert_eq!(
        payload(&before),
        encode(&FlagSet {
            flags: vec![on("b")],
            ..set(T + 10)
        })
    );
}

/// `full`, as an agent that reads identifiers reports it: protocol [2, 0].
fn full_v2(sequence: u64, held: Option<u64>) -> Report {
    Report {
        version: (2, 0),
        ..full(sequence, held)
    }
}

/// `full`, as an agent that reads range ends of any number of numbers reports it: protocol
/// [2, 1].
fn full_v2_1(sequence: u64, held: Option<u64>) -> Report {
    Report {
        version: (2, 1),
        ..full(sequence, held)
    }
}

/// The CBOR of the limits of the one flag `message` lists on, read from its payload.
fn limits_bytes(message: &[u8]) -> Vec<u8> {
    let payload = payload(message);
    let at = payload
        .windows(2)
        .position(|pair| pair == [0x01, 0x81])
        .expect("a flag with one limit");
    payload[at + 2..].to_vec()
}

/// IOF-98: a set to an agent before [2, 1] pads a range end of fewer than three numbers
/// with zeros, and leaves out a flag whose limits hold an end of more, which keeps it off
/// there. An agent at [2, 1] gets both as they are.
#[tokio::test]
async fn an_older_agent_gets_a_short_end_padded_and_no_flag_with_a_long_one() {
    let version = |text: &str| Version::parse(text).unwrap();
    let a = Flag {
        limits: vec![Limit::Range {
            min: Some(version("38.30")),
            max: None,
        }],
        ..on("a")
    };
    let b = Flag {
        limits: vec![Limit::Range {
            min: Some(version("1.2.3.4")),
            max: None,
        }],
        ..on("b")
    };
    for report in [full(1, None), full_v2(1, None), full_v2_1(1, None)] {
        let mut setup = setup().await;
        setup
            .run(
                "INSERT INTO flags (name, created_at) VALUES ('a', 1), ('b', 1);
                 INSERT INTO settings (flag, scope, scope_id, value)
                     VALUES ('a', 'all', '', 'on'), ('b', 'all', '', 'on');
                 INSERT INTO flag_limits (flag, kind, range_min, range_max)
                     VALUES ('a', 'firmware_range', '38.30', NULL),
                            ('b', 'firmware_range', '1.2.3.4', NULL);",
            )
            .await;
        let protocol = Protocol::of_reported(Some(report.version));

        let sent = setup.check_in(Some(&report), T).await.unwrap();

        let (flags, ends): (_, &[u8]) = if protocol == Protocol::V2_1 {
            // [[38, 30], null], as written.
            (
                vec![a.clone(), b.clone()],
                &[0x82, 0x82, 0x18, 38, 0x18, 30, 0xf6],
            )
        } else {
            // [[38, 30, 0], null]
            (
                vec![a.clone()],
                &[0x82, 0x83, 0x18, 38, 0x18, 30, 0x00, 0xf6],
            )
        };
        assert_eq!(
            payload(&sent),
            encode(&FlagSet {
                protocol,
                flags,
                ..set(T)
            }),
            "{protocol:?}"
        );
        assert!(limits_bytes(&sent).starts_with(ends), "{protocol:?}");
    }
}

/// A set an agent before [2, 1] holds stays good once it reads range ends of any length, as
/// long as its content is the same (IOF-19).
#[tokio::test]
async fn a_held_set_is_not_sent_again_to_a_2_1_agent() {
    let mut setup = setup().await;
    setup
        .run(
            "INSERT INTO flags (name, created_at) VALUES ('a', 1);
             INSERT INTO settings (flag, scope, scope_id, value) VALUES ('a', 'all', '', 'on');
             INSERT INTO flag_limits (flag, kind, range_min, range_max)
                 VALUES ('a', 'firmware_range', '1.2', NULL);",
        )
        .await;
    setup.check_in(Some(&full_v2(1, None)), T).await.unwrap();

    let sent = setup
        .check_in(Some(&full_v2_1(2, Some(n(T) as u64))), T + 1)
        .await;

    assert_eq!(sent, None);
}

/// A device whose firmware goes back to an agent before [2, 1] gets a new set: the flag
/// limited by an end of four numbers is left out, and the shorter end is padded.
#[tokio::test]
async fn a_device_going_back_to_2_0_gets_a_set_it_can_read() {
    let mut setup = setup().await;
    setup
        .run(
            "INSERT INTO flags (name, created_at) VALUES ('a', 1), ('b', 1);
             INSERT INTO settings (flag, scope, scope_id, value)
                 VALUES ('a', 'all', '', 'on'), ('b', 'all', '', 'on');
             INSERT INTO flag_limits (flag, kind, range_min, range_max)
                 VALUES ('a', 'firmware_range', '38.30', NULL),
                        ('b', 'firmware_range', '1.2.3.4', NULL);",
        )
        .await;
    let held = setup.check_in(Some(&full_v2_1(1, None)), T).await.unwrap();
    assert!(listed_on(&held, "b").unwrap().is_some());

    let sent = setup
        .check_in(Some(&full_v2(2, Some(n(T) as u64))), T + 1)
        .await
        .unwrap();

    assert_eq!(listed_on(&sent, "b").unwrap(), None);
    assert!(listed_on(&sent, "a").unwrap().is_some());
    assert_eq!(&payload(&sent)[..5], &[0xa5, 0x00, 0x82, 0x02, 0x00]);
    // [[38, 30, 0], null]
    assert!(limits_bytes(&sent).starts_with(&[0x82, 0x83, 0x18, 38, 0x18, 30, 0x00, 0xf6]));
}

/// A device at [2, 1] that holds a set built for [2, 0] gets a new one once a flag limited
/// by an end of four numbers is turned on, which the held set could not carry.
#[tokio::test]
async fn a_2_1_device_holding_a_2_0_set_gets_a_flag_with_a_long_end() {
    let mut setup = setup().await;
    setup
        .run(
            "INSERT INTO flags (name, created_at) VALUES ('a', 1), ('b', 1);
             INSERT INTO settings (flag, scope, scope_id, value) VALUES ('a', 'all', '', 'on');
             INSERT INTO flag_limits (flag, kind, range_min, range_max)
                 VALUES ('b', 'firmware_range', '1.2.3.4', NULL);",
        )
        .await;
    setup.check_in(Some(&full_v2(1, None)), T).await.unwrap();
    assert_eq!(
        setup
            .check_in(Some(&full_v2_1(2, Some(n(T) as u64))), T + 1)
            .await,
        None
    );
    setup
        .run("INSERT INTO settings (flag, scope, scope_id, value) VALUES ('b', 'all', '', 'on');")
        .await;

    let sent = setup
        .check_in(Some(&full_v2_1(3, Some(n(T) as u64))), T + 2)
        .await
        .unwrap();

    assert_eq!(&payload(&sent)[..5], &[0xa5, 0x00, 0x82, 0x02, 0x01]);
    assert!(listed_on(&sent, "a").unwrap().is_some());
    assert!(listed_on(&sent, "b").unwrap().is_some());
}

/// A device that reports version 2 is sent identifiers, one that reports version 1 names
/// (IOF-108, IOF-252).
#[tokio::test]
async fn a_set_is_written_in_the_version_the_device_last_reported() {
    let mut setup = setup().await;
    setup
        .run(
            "INSERT INTO flags (name, created_at) VALUES ('a', 1);
             INSERT INTO settings (flag, scope, scope_id, value) VALUES ('a', 'all', '', 'on');",
        )
        .await;

    let sent = setup.check_in(Some(&full_v2(1, None)), T).await.unwrap();

    assert_eq!(
        payload(&sent),
        encode(&FlagSet {
            protocol: Protocol::V2,
            flags: vec![on("a")],
            ..set(T)
        })
    );

    // The firmware goes back to an agent that reads only names: the set is built again,
    // though its content is the same.
    let sent = setup.check_in(Some(&full(2, None)), T + 1).await.unwrap();

    assert_eq!(
        payload(&sent),
        encode(&FlagSet {
            flags: vec![on("a")],
            ..set(T + 1)
        })
    );
}

/// The set a new device holds from before its first report names nothing, so learning
/// that the device reads identifiers sends no message (IOF-19).
#[tokio::test]
async fn learning_a_device_s_version_alone_builds_no_set() {
    let mut setup = setup().await;
    setup.check_in(None, T).await.unwrap();

    let sent = setup
        .check_in(Some(&full_v2(1, Some(n(T) as u64))), T + 1)
        .await;

    assert_eq!(sent, None);
}

/// A set of names that a device holds stays good after its firmware reads identifiers.
#[tokio::test]
async fn a_held_set_of_names_is_not_sent_again_to_a_version_2_agent() {
    let mut setup = setup().await;
    let held = settled(&mut setup).await;

    let sent = setup
        .check_in(Some(&full_v2(3, Some(held as u64))), T + 2)
        .await;

    assert_eq!(sent, None);
}

/// A set of names the device refused, as too large for it, is built again with
/// identifiers, which are shorter, once its agent reads them.
#[tokio::test]
async fn a_refused_set_of_names_is_built_again_for_a_version_2_agent() {
    let mut setup = setup().await;
    setup
        .run(
            "INSERT INTO flags (name, created_at) VALUES ('a', 1);
             INSERT INTO settings (flag, scope, scope_id, value) VALUES ('a', 'all', '', 'on');",
        )
        .await;
    setup.check_in(Some(&full(1, None)), T).await.unwrap();
    let refused = Report {
        refusal: Some(Refusal {
            set: n(T) as u64,
            reason: RefusalReason::TooLarge,
        }),
        ..full(2, None)
    };
    assert_eq!(setup.check_in(Some(&refused), T + 1).await, None);

    let sent = setup
        .check_in(Some(&full_v2(3, None)), T + 2)
        .await
        .unwrap();

    assert_eq!(
        payload(&sent),
        encode(&FlagSet {
            protocol: Protocol::V2,
            flags: vec![on("a")],
            ..set(T + 2)
        })
    );
}
