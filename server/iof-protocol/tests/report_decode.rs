//! What the report decoder reads and refuses beyond the shared vectors: encodings the
//! schema allows, and values this protocol version does not define.

use iof_protocol::report::{FlagState, Full, Report, RevertReason, State, decode};

fn bytes(hex: &str) -> Vec<u8> {
    let digits: String = hex.split_whitespace().collect();
    (0..digits.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&digits[at..at + 2], 16).unwrap())
        .collect()
}

fn minimal() -> Report {
    Report {
        version: (1, 0),
        device_id: "d".to_owned(),
        sequence: 1,
        held_set: None,
        full: None,
        states: Vec::new(),
        refusal: None,
        key_ids: None,
        fields: None,
        take: None,
    }
}

#[test]
fn maps_arrays_and_text_of_indefinite_length_are_read() {
    // {_ 0: [1, 0], 1: (_ "d"), 2: 1, 5: [_ {0: "a", 1: 3, 2: true, 3: 2, 4: 5}],
    //    8: {_ "s": (_ "o")} }
    let report = decode(&bytes(
        "bf 00 82 01 00 01 7f 61 64 ff 02 01 05 9f a5 00 61 61 01 03 02 f5 03 02 04 05 ff \
         08 bf 61 73 7f 61 6f ff ff ff",
    ))
    .unwrap();
    let expected = Report {
        states: vec![State {
            name: "a".to_owned(),
            state: FlagState::Reverted,
            waiting_for_restart: true,
            revert_reason: Some(RevertReason::Failure),
            revert_number: Some(5),
            confirmed_by_condition: false,
        }],
        fields: Some([("s".to_owned(), "o".to_owned())].into()),
        take: None,
        ..minimal()
    };
    assert_eq!(report, expected);
}

#[test]
fn unknown_keys_in_full_and_state_are_skipped() {
    // {0: [1, 0], 1: "d", 2: 1, 4: {0: "1.0", 1: "r1", 2: [], 9: 0}, 5: [{0: "a", 1: 1, 9: 0}]}
    let report = decode(&bytes(
        "a5 00 82 01 00 01 61 64 02 01 \
         04 a4 00 63 31 2e 30 01 62 72 31 02 80 09 00 \
         05 81 a3 00 61 61 01 01 09 00",
    ))
    .unwrap();
    let expected = Report {
        full: Some(Full {
            firmware_version: "1.0".to_owned(),
            hardware_revision: "r1".to_owned(),
            declared: Vec::new(),
        }),
        states: vec![State {
            name: "a".to_owned(),
            state: FlagState::OnTrial,
            waiting_for_restart: false,
            revert_reason: None,
            revert_number: None,
            confirmed_by_condition: false,
        }],
        ..minimal()
    };
    assert_eq!(report, expected);
}

#[test]
fn a_minor_version_above_zero_is_read() {
    // {0: [1, 7], 1: "d", 2: 1}
    let report = decode(&bytes("a3 00 82 01 07 01 61 64 02 01")).unwrap();
    assert_eq!(report.version, (1, 7));
}

#[test]
fn what_this_version_cannot_read_is_refused() {
    let cases = [
        ("another major version", "a3 00 82 03 00 01 61 64 02 01"),
        ("major version 0", "a3 00 82 00 00 01 61 64 02 01"),
        (
            "flag state 4",
            "a4 00 82 01 00 01 61 64 02 01 05 81 a2 00 61 61 01 04",
        ),
        (
            "revert reason 4",
            "a4 00 82 01 00 01 61 64 02 01 05 81 a3 00 61 61 01 03 03 04",
        ),
        (
            "refusal reason 7",
            "a4 00 82 01 00 01 61 64 02 01 06 82 08 07",
        ),
        (
            "refusal reason 0",
            "a4 00 82 01 00 01 61 64 02 01 06 82 08 00",
        ),
        ("a key twice", "a4 00 82 01 00 01 61 64 02 01 02 02"),
        ("a text key", "a4 00 82 01 00 01 61 64 02 01 61 78 01"),
        ("a negative sequence", "a3 00 82 01 00 01 61 64 02 20"),
        (
            "a byte after the report",
            "a3 00 82 01 00 01 61 64 02 01 00",
        ),
        ("a report cut short", "a3 00 82 01 00 01 61 64 02"),
        ("no version", "a2 01 61 64 02 01"),
        ("no device ID", "a2 00 82 01 00 02 01"),
        (
            "a state without a name",
            "a4 00 82 01 00 01 61 64 02 01 05 81 a1 01 00",
        ),
        (
            "a state without a state",
            "a4 00 82 01 00 01 61 64 02 01 05 81 a1 00 61 61",
        ),
        (
            "a version of three items",
            "a3 00 83 01 00 00 01 61 64 02 01",
        ),
        ("not a map", "80"),
        ("nothing", ""),
    ];
    for (case, hex) in cases {
        let result = decode(&bytes(hex));
        assert!(result.is_err(), "{case}: decoded as {result:?}");
    }
}

#[test]
fn a_length_larger_than_the_message_is_refused_without_allocating_it() {
    // {0: [1, 0], 1: "d", 2: 1, 5: an array claiming 2^63 states, with none present}
    let result = decode(&bytes(
        "a4 00 82 01 00 01 61 64 02 01 05 9b 80 00 00 00 00 00 00 00",
    ));
    assert!(result.is_err(), "{result:?}");
}
