//! Firmware versions of any number of dot-separated numbers (IOF-98, IOF-99), and how a set
//! says them to agents before and after `[2, 1]`.

use iof_protocol::flag_set::{Flag, FlagSet, Limit, Protocol, Version, encode, listed_on};

fn v(text: &str) -> Version {
    Version::parse(text).unwrap()
}

fn range(min: Option<&str>, max: Option<&str>) -> Limit {
    Limit::Range {
        min: min.map(v),
        max: max.map(v),
    }
}

#[test]
fn a_version_is_one_or_more_dot_separated_numbers_of_64_bits() {
    #[rustfmt::skip]
    let cases: [(&str, Option<&[u64]>); 16] = [
        ("38",          Some(&[38])),
        ("38.30",       Some(&[38, 30])),
        ("1.2.3",       Some(&[1, 2, 3])),
        ("1.2.3.4",     Some(&[1, 2, 3, 4])),
        ("2024.06",     Some(&[2024, 6])),
        ("18446744073709551615.0", Some(&[u64::MAX, 0])),
        ("18446744073709551616.0", None),
        ("1.2.3-rc.1",  None),
        ("1.2.3+build", None),
        ("v1.2",        None),
        ("1..3",        None),
        ("1.2.",        None),
        (".1",          None),
        ("1.2 ",        None),
        ("nightly",     None),
        ("",            None),
    ];
    for (text, numbers) in cases {
        assert_eq!(
            Version::parse(text).as_ref().map(Version::numbers),
            numbers,
            "{text:?}"
        );
    }
    assert_eq!(Version::from_numbers(Vec::new()), None);
    assert_eq!(v("01.002.3").to_string(), "1.2.3");
}

#[test]
fn versions_compare_number_by_number_with_a_missing_number_as_zero() {
    assert_eq!(v("2.3"), v("2.3.0"));
    assert_eq!(v("2.3"), v("2.3.0.0"));
    assert_eq!(v("2024.01"), v("2024.1"));
    assert!(v("2.3") < v("2.3.0.1"));
    assert!(v("1.9") < v("1.10"));
    assert!(v("38.30") < v("38.31"));
    assert!(v("2") < v("2.0.0.1"));
    assert!(v("1.2.3.4") < v("1.2.4"));
    assert!(v("1.2.3.4") > v("1.2.3"));
    assert!(v("10") > v("9.99.99.99"));
}

/// At and around each end of a range, with versions and ends of two, three and four
/// numbers, and a pre-release, which matches only exactly (IOF-98, IOF-99).
#[test]
fn a_range_admits_versions_of_any_length_between_its_ends() {
    #[rustfmt::skip]
    let cases = [
        (range(Some("38.30"), Some("38.40")),      "38.29",       false),
        (range(Some("38.30"), Some("38.40")),      "38.29.99",    false),
        (range(Some("38.30"), Some("38.40")),      "38.30",       true),
        (range(Some("38.30"), Some("38.40")),      "38.30.0",     true),
        (range(Some("38.30"), Some("38.40")),      "38.30.0.1",   true),
        (range(Some("38.30"), Some("38.40")),      "38.35",       true),
        (range(Some("38.30"), Some("38.40")),      "38.40",       true),
        (range(Some("38.30"), Some("38.40")),      "38.40.0.0",   true),
        (range(Some("38.30"), Some("38.40")),      "38.40.0.1",   false),
        (range(Some("38.30"), Some("38.40")),      "38.41",       false),
        (range(Some("1.2.3"), Some("1.2.5")),      "1.2.2",       false),
        (range(Some("1.2.3"), Some("1.2.5")),      "1.2.3",       true),
        (range(Some("1.2.3"), Some("1.2.5")),      "1.2.5",       true),
        (range(Some("1.2.3"), Some("1.2.5")),      "1.2.6",       false),
        (range(Some("1.2.3.4"), Some("1.2.3.9")),  "1.2.3.3",     false),
        (range(Some("1.2.3.4"), Some("1.2.3.9")),  "1.2.3",       false),
        (range(Some("1.2.3.4"), Some("1.2.3.9")),  "1.2.3.4",     true),
        (range(Some("1.2.3.4"), Some("1.2.3.9")),  "1.2.3.9",     true),
        (range(Some("1.2.3.4"), Some("1.2.3.9")),  "1.2.3.10",    false),
        (range(Some("1.2.3.4"), Some("1.2.3.9")),  "1.2.4",       false),
        (range(Some("2.3"), None),                 "2.2.99.99",   false),
        (range(Some("2.3"), None),                 "2.3.0",       true),
        (range(None, Some("2.3.0")),               "2.3",         true),
        (range(None, Some("2.3.0")),               "2.3.0.1",     false),
        (range(None, None),                        "7",           true),
        (range(None, None),                        "1.2.3-rc.1",  false),
        (Limit::Exact("1.2.3-rc.1".to_owned()),    "1.2.3-rc.1",  true),
        (Limit::Exact("1.2.3-rc.1".to_owned()),    "1.2.3",       false),
        (Limit::Exact("38.30".to_owned()),         "38.30.0",     false),
    ];
    for (limit, firmware, admitted) in cases {
        assert_eq!(limit.admits(firmware), admitted, "{limit:?} on {firmware}");
    }
}

#[test]
fn the_protocol_follows_the_version_a_device_last_reported() {
    assert_eq!(Protocol::of_reported(None), Protocol::V1);
    assert_eq!(Protocol::of_reported(Some((1, 0))), Protocol::V1);
    assert_eq!(Protocol::of_reported(Some((1, 5))), Protocol::V1);
    assert_eq!(Protocol::of_reported(Some((2, 0))), Protocol::V2);
    assert_eq!(Protocol::of_reported(Some((2, 1))), Protocol::V2_1);
    assert_eq!(Protocol::of_reported(Some((2, 7))), Protocol::V2_1);
}

fn set(protocol: Protocol, limits: Vec<Limit>) -> FlagSet {
    FlagSet {
        protocol,
        device_id: "d".to_owned(),
        number: 1,
        flags: vec![Flag {
            name: "f".to_owned(),
            limits,
            retry: None,
        }],
        disabled: Vec::new(),
        full_report: false,
    }
}

/// The CBOR of key 1 of the one flag of `set`, found after the flag's name.
fn limits_bytes(set: &FlagSet) -> Vec<u8> {
    let bytes = encode(set);
    let at = bytes.windows(2).position(|w| w == [0x01, 0x81]).unwrap();
    bytes[at + 2..].to_vec()
}

#[test]
fn an_agent_before_2_1_gets_a_shorter_end_padded_to_three_numbers() {
    let limits = vec![range(Some("38.30"), Some("39"))];
    for protocol in [Protocol::V1, Protocol::V2] {
        let padded = set(protocol, limits.clone());
        assert!(protocol.carries(&limits));
        // [[38, 30, 0], [39, 0, 0]]
        assert!(
            limits_bytes(&padded)
                .starts_with(&[0x82, 0x83, 0x18, 38, 0x18, 30, 0, 0x83, 0x18, 39, 0, 0]),
            "{protocol:?}"
        );
    }
    // [[38, 30], [39]], in a set of version [2, 1].
    let dotted = set(Protocol::V2_1, limits.clone());
    assert!(limits_bytes(&dotted).starts_with(&[0x82, 0x82, 0x18, 38, 0x18, 30, 0x81, 0x18, 39]));
    assert!(encode(&dotted).starts_with(&[0xa5, 0x00, 0x82, 0x02, 0x01]));
}

#[test]
fn an_agent_before_2_1_cannot_be_told_an_end_of_more_than_three_numbers() {
    let long = vec![
        Limit::Exact("1.2.3.4".to_owned()),
        range(Some("1.2.3.4"), None),
    ];
    assert!(!Protocol::V1.carries(&long));
    assert!(!Protocol::V2.carries(&long));
    assert!(Protocol::V2_1.carries(&long));
    let short = vec![
        Limit::Exact("1.2.3.4".to_owned()),
        range(None, Some("1.2.3")),
    ];
    assert!(Protocol::V1.carries(&short));
    assert!(Protocol::V2.carries(&short));
}

#[test]
fn a_set_reads_back_with_the_versions_it_was_given() {
    let limits = vec![
        range(Some("38.30"), None),
        range(Some("1.2.3"), Some("1.2.3.9")),
        Limit::Exact("1.2.3-rc.1".to_owned()),
    ];
    let set = set(Protocol::V2_1, limits.clone());
    let message = iof_protocol::flag_set::envelope(
        &iof_protocol::flag_set::protected(1),
        &encode(&set),
        &[0; 64],
    );
    let read = listed_on(&message, "f").unwrap().unwrap();
    assert_eq!(read, limits);
    let Limit::Range { max: Some(max), .. } = &read[1] else {
        panic!("{read:?}");
    };
    assert_eq!(max.numbers(), &[1, 2, 3, 9]);
}

/// An end longer than three numbers only by zeros at its end is the same version as its
/// first three, so an agent before [2, 1] is told it as those.
#[test]
fn an_end_longer_only_by_zeros_is_said_to_an_older_agent_as_three_numbers() {
    let limits = vec![range(Some("1.2.3.0"), Some("4.0.0.0.0"))];
    for protocol in [Protocol::V1, Protocol::V2] {
        assert!(protocol.carries(&limits), "{protocol:?}");
        // [[1, 2, 3], [4, 0, 0]]
        assert!(
            limits_bytes(&set(protocol, limits.clone()))
                .starts_with(&[0x82, 0x83, 1, 2, 3, 0x83, 4, 0, 0]),
            "{protocol:?}"
        );
    }
    // As written to an agent at [2, 1].
    assert!(
        limits_bytes(&set(Protocol::V2_1, limits.clone()))
            .starts_with(&[0x82, 0x84, 1, 2, 3, 0, 0x85, 4, 0, 0, 0, 0])
    );
    assert!(!Protocol::V2.carries(&[range(Some("1.2.3.0.1"), None)]));
}

/// An agent before [2, 1] matches a range only to a firmware version of exactly three
/// numbers, and an exact limit to any text; one at [2, 1] as `Limit::admits` does.
#[test]
fn what_an_agent_of_each_protocol_admits() {
    #[rustfmt::skip]
    let cases = [
        (range(Some("38.0"), None),          "38.30",     false, true),
        (range(Some("38.0"), None),          "38.30.0",   true,  true),
        (range(Some("38.0"), None),          "38.30.0.0", false, true),
        (range(Some("1.2.3"), None),         "1.2.4",     true,  true),
        (range(Some("1.2.3"), None),         "1.2.2",     false, false),
        (Limit::Exact("38.30".to_owned()),   "38.30",     true,  true),
        (Limit::Exact("1.2-rc".to_owned()),  "1.2-rc",    true,  true),
    ];
    for (limit, firmware, older, newer) in cases {
        for protocol in [Protocol::V1, Protocol::V2] {
            assert_eq!(
                limit.admits_on(firmware, protocol),
                older,
                "{limit:?} {firmware} {protocol:?}"
            );
        }
        assert_eq!(
            limit.admits_on(firmware, Protocol::V2_1),
            newer,
            "{limit:?} {firmware}"
        );
        assert_eq!(limit.admits(firmware), newer, "{limit:?} {firmware}");
    }
}
