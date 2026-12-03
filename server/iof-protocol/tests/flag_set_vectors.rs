//! The flag set encoder against the shared vectors in `protocol/vectors/signed-flag-set`:
//! each set the vectors describe encodes to the vector's payload and protected header
//! byte for byte, and the vector's signature verifies over the bytes `to_be_signed` gives.

use iof_protocol::flag_set::{
    Flag, FlagSet, Limit, Version, encode, envelope, protected, to_be_signed,
};
use iof_protocol::vectors::{open_sign1, read};
use p256::ecdsa::signature::Verifier;
use p256::ecdsa::{Signature, VerifyingKey};

/// The set every vector starts from: dev-1, number 1764547200000, nothing listed.
fn base() -> FlagSet {
    FlagSet {
        device_id: "dev-1".to_owned(),
        number: 1_764_547_200_000,
        flags: Vec::new(),
        killed: Vec::new(),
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

fn version(major: u64, minor: u64, patch: u64) -> Version {
    Version {
        major,
        minor,
        patch,
    }
}

/// Encodes `set`, signed by `key_id`, and checks it against the vector `name`.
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
fn flags_with_exact_and_range_limits_a_retry_and_a_kill() {
    let set = FlagSet {
        flags: vec![
            flag("fast-boot"),
            Flag {
                limits: vec![
                    Limit::Exact("2.1.0-rc1".to_owned()),
                    Limit::Range {
                        min: Some(version(2, 0, 0)),
                        max: None,
                    },
                ],
                ..flag("new-radio")
            },
            Flag {
                limits: vec![Limit::Range {
                    min: None,
                    max: Some(version(3, 4, 5)),
                }],
                retry: Some(7),
                ..flag("low-power")
            },
        ],
        killed: vec!["old-sensor".to_owned()],
        ..base()
    };
    check("ok-flags", &set, 1);
}

#[test]
fn a_set_signed_with_the_second_key_names_it() {
    let set = FlagSet {
        flags: vec![flag("fast-boot")],
        ..base()
    };
    check("ok-second-key", &set, 2);
}
