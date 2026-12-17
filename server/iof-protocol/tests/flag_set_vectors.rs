//! The flag set encoder against the shared vectors in `protocol/vectors/signed-flag-set`:
//! each set the vectors describe encodes to the vector's payload and protected header
//! byte for byte, and the vector's signature verifies over the bytes `to_be_signed` gives.

use iof_protocol::flag_set::{
    Flag, FlagSet, Limit, Protocol, Version, encode, envelope, flag_id, listed_on, protected,
    to_be_signed,
};
use iof_protocol::vectors::{open_sign1, read};
use p256::ecdsa::signature::Verifier;
use p256::ecdsa::{Signature, VerifyingKey};

/// The set every vector starts from: dev-1, number 1764547200000, nothing listed.
fn base() -> FlagSet {
    FlagSet {
        protocol: Protocol::V1,
        device_id: "dev-1".to_owned(),
        number: 1_764_547_200_000,
        flags: Vec::new(),
        disabled: Vec::new(),
        full_report: false,
    }
}

fn flag(name: &str) -> Flag {
    Flag {
        name: name.to_owned(),
        limits: Vec::new(),
        retry: None,
    }
}

fn version(text: &str) -> Version {
    Version::parse(text).unwrap()
}

/// Encodes `set`, signed by `key_id`, and checks it against the vector `name`, which must
/// read back as listing the flags of `set` on and no others.
fn check(name: &str, set: &FlagSet, key_id: u64) {
    let message = read(&format!("signed-flag-set/{name}.hex"));
    let (vector_protected, vector_payload, signature) = open_sign1(&message);

    let payload = encode(set);
    let header = protected(key_id);

    assert_eq!(payload, vector_payload, "{name}: payload");
    assert_eq!(header, vector_protected, "{name}: protected header");
    let point = read(&format!("keys/key-{key_id}-public.hex"));
    let key = VerifyingKey::from_sec1_bytes(&point).unwrap();
    let signature = Signature::from_slice(&signature).unwrap();
    key.verify(&to_be_signed(&header, &payload), &signature)
        .unwrap_or_else(|error| panic!("{name}: {error}"));
    let rebuilt = envelope(&header, &payload, &signature.to_bytes().into());
    assert_eq!(rebuilt, message, "{name}: envelope");
    for flag in &set.flags {
        let limits = listed_on(&message, &flag.name).unwrap();
        assert_eq!(limits.as_ref(), Some(&flag.limits), "{name}: {}", flag.name);
    }
    for other in set.disabled.iter().map(String::as_str).chain(["unlisted"]) {
        assert_eq!(listed_on(&message, other).unwrap(), None, "{name}: {other}");
    }
}

#[test]
fn a_new_device_s_set_asks_for_a_full_report() {
    let set = FlagSet {
        full_report: true,
        ..base()
    };
    check("ok-new-device", &set, 1);
}

#[test]
fn flags_with_exact_and_range_limits_a_retry_and_disabling() {
    let set = FlagSet {
        flags: vec![
            flag("fast-boot"),
            Flag {
                limits: vec![
                    Limit::Exact("2.1.0-rc1".to_owned()),
                    Limit::Range {
                        min: Some(version("2.0.0")),
                        max: None,
                    },
                ],
                ..flag("new-radio")
            },
            Flag {
                limits: vec![Limit::Range {
                    min: None,
                    max: Some(version("3.4.5")),
                }],
                retry: Some(7),
                ..flag("low-power")
            },
        ],
        disabled: vec!["old-sensor".to_owned()],
        ..base()
    };
    check("ok-flags", &set, 1);
}

#[test]
fn version_2_carries_each_name_as_its_identifier() {
    let set = FlagSet {
        protocol: Protocol::V2,
        flags: vec![
            flag("fast-boot"),
            Flag {
                limits: vec![Limit::Range {
                    min: Some(version("2.0.0")),
                    max: None,
                }],
                ..flag("new-radio")
            },
            Flag {
                retry: Some(7),
                ..flag("low-power")
            },
        ],
        disabled: vec!["old-sensor".to_owned()],
        ..base()
    };
    check("ok-identifiers", &set, 1);
}

/// The published 32-bit FNV-1a values, and two names that share one.
#[test]
fn a_flag_s_identifier_is_the_fnv_1a_hash_of_its_name() {
    assert_eq!(flag_id("a"), 0xe40c_292c);
    assert_eq!(flag_id("foobar"), 0xbf9c_f968);
    assert_eq!(flag_id("costarring"), flag_id("liquid"));
}

#[test]
fn a_set_signed_with_the_second_key_names_it() {
    let set = FlagSet {
        flags: vec![flag("fast-boot")],
        ..base()
    };
    check("ok-second-key", &set, 2);
}

#[test]
fn bytes_that_are_no_set_list_nothing() {
    let message = read("signed-flag-set/ok-flags.hex");
    assert!(listed_on(&[], "fast_sleep").is_err());
    assert!(listed_on(&message[..message.len() / 2], "fast_sleep").is_err());
}

#[test]
fn version_2_1_carries_range_ends_of_any_number_of_numbers() {
    let set = FlagSet {
        protocol: Protocol::V2_1,
        flags: vec![Flag {
            limits: vec![
                Limit::Range {
                    min: Some(version("38.30")),
                    max: Some(version("38.40")),
                },
                Limit::Range {
                    min: Some(version("1.2.3")),
                    max: None,
                },
                Limit::Range {
                    min: Some(version("1.2.3.4")),
                    max: Some(version("1.2.3.9")),
                },
            ],
            ..flag("new-radio")
        }],
        ..base()
    };
    check("ok-dotted", &set, 1);
}
