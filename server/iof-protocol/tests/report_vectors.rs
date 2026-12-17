//! The report decoder against the shared vectors in `protocol/vectors/report`: every
//! `ok-*` vector decodes and every `bad-*` vector is refused. The decoded values of each
//! `ok-*` vector are checked against the comment that describes it.

use iof_protocol::report::{
    Declared, FlagState, Full, Refusal, RefusalReason, Report, RevertReason, State, decode,
};
use iof_protocol::vectors;

/// The bytes of the report vector `name`.
fn read(name: &str) -> Vec<u8> {
    vectors::read(&format!("report/{name}"))
}

/// Version [1, 0], device "d", sequence 1 and nothing else.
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
fn every_vector_is_decoded_or_refused_as_its_name_says() {
    let mut names: Vec<String> = std::fs::read_dir(vectors::path("report"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert!(names.len() >= 17, "found only {names:?}");
    for name in names {
        let result = decode(&read(&name));
        if name.starts_with("ok-") {
            assert!(result.is_ok(), "{name}: {result:?}");
        } else {
            assert!(name.starts_with("bad-"), "{name}: not ok- or bad-");
            assert!(result.is_err(), "{name}: decoded as {result:?}");
        }
    }
}

#[test]
fn the_minimal_report_holds_version_device_and_sequence() {
    assert_eq!(decode(&read("ok-minimal.hex")).unwrap(), minimal());
}

#[test]
fn a_version_2_report_is_read_as_a_version_1_report_is() {
    let expected = Report {
        version: (2, 0),
        ..minimal()
    };
    assert_eq!(decode(&read("ok-version-2.hex")).unwrap(), expected);
}

#[test]
fn a_state_says_when_its_condition_confirmed_it() {
    let report = decode(&read("ok-state-by-condition.hex")).unwrap();
    assert_eq!(report.states[0].state, FlagState::Confirmed);
    assert!(report.states[0].confirmed_by_condition);
}

#[test]
fn an_unknown_key_is_skipped() {
    assert_eq!(decode(&read("ok-unknown-key.hex")).unwrap(), minimal());
}

#[test]
fn the_full_report_holds_firmware_flags_states_and_key_ids() {
    let expected = Report {
        full: Some(Full {
            firmware_version: "1.0".to_owned(),
            hardware_revision: "r1".to_owned(),
            declared: vec![Declared {
                name: "a".to_owned(),
                restart: true,
            }],
        }),
        states: vec![State {
            name: "a".to_owned(),
            state: FlagState::OnTrial,
            waiting_for_restart: false,
            revert_reason: Some(RevertReason::Reset),
            revert_number: Some(2),
            confirmed_by_condition: false,
        }],
        key_ids: Some(vec![1, 2]),
        ..minimal()
    };
    assert_eq!(decode(&read("ok-full.hex")).unwrap(), expected);
}

#[test]
fn each_refusal_carries_its_set_its_reason_and_the_held_set() {
    let cases = [
        ("ok-refusal-device.hex", 8, RefusalReason::Device, None),
        (
            "ok-refusal-malformed.hex",
            8,
            RefusalReason::Malformed,
            None,
        ),
        ("ok-refusal-older.hex", 6, RefusalReason::Older, None),
        (
            "ok-refusal-signature.hex",
            0,
            RefusalReason::Signature,
            Some(vec![1]),
        ),
        ("ok-refusal-too-large.hex", 8, RefusalReason::TooLarge, None),
        ("ok-refusal-version.hex", 8, RefusalReason::Version, None),
    ];
    for (name, set, reason, key_ids) in cases {
        let expected = Report {
            held_set: Some(7),
            refusal: Some(Refusal { set, reason }),
            key_ids,
            version: (2, 1),
            ..minimal()
        };
        assert_eq!(decode(&read(name)).unwrap(), expected, "{name}");
    }
}

#[test]
fn field_values_are_read_by_name_and_an_empty_map_says_there_are_none() {
    let with = |fields: &[(&str, &str)]| Report {
        version: (2, 1),
        fields: Some(
            fields
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
        ),
        ..minimal()
    };
    assert_eq!(
        decode(&read("ok-fields.hex")).unwrap(),
        with(&[("modem", "2.0.0"), ("site", "oslo")])
    );
    assert_eq!(decode(&read("ok-fields-none.hex")).unwrap(), with(&[]));
}

#[test]
fn the_take_number_orders_reports_under_one_sequence_number() {
    let expected = Report {
        version: (2, 0),
        take: Some(0x0002_0001),
        ..minimal()
    };
    assert_eq!(decode(&read("ok-take.hex")).unwrap(), expected);
}

#[test]
fn a_field_named_twice_is_refused() {
    // {0: [2, 0], 1: "d", 2: 1, 8: {"a": "x", "a": "y"}}
    let report = [
        0xa4, 0x00, 0x82, 0x02, 0x00, 0x01, 0x61, 0x64, 0x02, 0x01, 0x08, 0xa2, 0x61, 0x61, 0x61,
        0x78, 0x61, 0x61, 0x61, 0x79,
    ];
    let error = decode(&report).unwrap_err().to_string();
    assert_eq!(error, "malformed report: the field \"a\" appears twice");
}
