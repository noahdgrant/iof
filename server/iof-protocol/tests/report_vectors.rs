//! The report decoder against the shared vectors in `protocol/vectors/report`: every
//! `ok-*` vector decodes and every `bad-*` vector is refused. The decoded values of each
//! `ok-*` vector are checked against the comment that describes it.

use std::path::PathBuf;

use iof_protocol::report::{
    Declared, FlagState, Full, Refusal, RefusalReason, Report, RevertReason, State, decode,
};

fn vectors() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../protocol/vectors/report")
}

/// The bytes of a vector file: hex digits, with `#` starting a comment.
fn read(name: &str) -> Vec<u8> {
    let text = std::fs::read_to_string(vectors().join(name)).unwrap();
    let digits: String = text
        .lines()
        .map(|line| line.split('#').next().unwrap())
        .flat_map(|line| line.chars().filter(|c| !c.is_whitespace()))
        .collect();
    (0..digits.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&digits[at..at + 2], 16).unwrap())
        .collect()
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
    }
}

#[test]
fn every_vector_is_decoded_or_refused_as_its_name_says() {
    let mut names: Vec<String> = std::fs::read_dir(vectors())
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
            8,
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
            ..minimal()
        };
        assert_eq!(decode(&read(name)).unwrap(), expected, "{name}");
    }
}
