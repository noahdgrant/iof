//! Writes the signed flag set IoF's server would send a device with N flags turned on,
//! with iof-protocol's encoder, and prints its size. The signature is 64 zero bytes: an
//! ESP256 signature is always 64 bytes, so its value does not change the size.
//!
//! Usage: set-size-flag-set <flags> <device-id> <limits: yes|no> <out-file>

use iof_protocol::flag_set::{self, Flag, FlagSet, Limit, Version};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let [_, count, device_id, limits, out] = args.as_slice() else {
        eprintln!("usage: set-size-flag-set <flags> <device-id> <limits: yes|no> <out-file>");
        std::process::exit(2);
    };
    let count: usize = count.parse().expect("flags is a number");
    let limits = match limits.as_str() {
        "yes" => vec![Limit::Range {
            min: Some(Version {
                major: 1,
                minor: 0,
                patch: 0,
            }),
            max: None,
        }],
        _ => Vec::new(),
    };
    let set = FlagSet {
        protocol: flag_set::Protocol::V1,
        device_id: device_id.clone(),
        number: 1_000_000,
        flags: (0..count)
            .map(|i| Flag {
                name: name(i),
                limits: limits.clone(),
                retry: None,
            })
            .collect(),
        killed: Vec::new(),
        full_report: false,
    };
    let payload = flag_set::encode(&set);
    let message = flag_set::envelope(&flag_set::protected(1), &payload, &[0; 64]);
    std::fs::write(out, &message).expect("out-file is writable");
    println!("{}", message.len());
}

/// A flag name of 20 characters, as the C side names its flags.
fn name(i: usize) -> String {
    format!("new-behaviour-{i:06}")
}
