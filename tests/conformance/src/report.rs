//! The reports a simulated device sends, as `protocol/iof.cddl` defines them.

/// A full report from `device_id` with sequence 1: firmware "1.0", hardware "r1", no
/// declared flags, holding key `key_id`. IoF answers it with a flag set for that device.
pub fn full(device_id: &str, key_id: u64) -> Vec<u8> {
    // {0: [1, 0], 1: device ID, 2: 1, 4: {0: "1.0", 1: "r1", 2: []}, 7: [key ID]}
    let mut report = vec![0xa5, 0x00, 0x82, 0x01, 0x00, 0x01];
    report.extend(text(device_id));
    report.extend([0x02, 0x01, 0x04, 0xa3, 0x00]);
    report.extend(text("1.0"));
    report.push(0x01);
    report.extend(text("r1"));
    report.extend([0x02, 0x80, 0x07, 0x81]);
    report.extend(uint(key_id));
    report
}

/// A CBOR text string.
fn text(value: &str) -> Vec<u8> {
    let mut bytes = head(3, value.len() as u64);
    bytes.extend(value.as_bytes());
    bytes
}

fn uint(value: u64) -> Vec<u8> {
    head(0, value)
}

/// A CBOR head: major type `major` and argument `value`, in the shortest form.
fn head(major: u8, value: u64) -> Vec<u8> {
    let major = major << 5;
    match value {
        0..=23 => vec![major | value as u8],
        24..=0xff => vec![major | 24, value as u8],
        0x100..=0xffff => [vec![major | 25], (value as u16).to_be_bytes().to_vec()].concat(),
        0x1_0000..=0xffff_ffff => {
            [vec![major | 26], (value as u32).to_be_bytes().to_vec()].concat()
        }
        _ => [vec![major | 27], value.to_be_bytes().to_vec()].concat(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::process::Command;

    use iof_protocol::report::{Full, Report, decode};

    use super::full;

    /// Every report the suite builds is a `report` by `protocol/iof.cddl`, checked with
    /// the `cddl` tool as `scripts/check-schema.sh` checks the shared vectors, and IoF's
    /// own decoder reads it as the report it means to be.
    #[test]
    fn full_report_matches_schema() {
        for (device_id, key_id) in [("dev", 1), (&*"a".repeat(30), 300)] {
            let bytes = full(device_id, key_id);
            assert_eq!(
                decode(&bytes).unwrap(),
                Report {
                    version: (1, 0),
                    device_id: device_id.to_owned(),
                    sequence: 1,
                    held_set: None,
                    full: Some(Full {
                        firmware_version: "1.0".to_owned(),
                        hardware_revision: "r1".to_owned(),
                        declared: Vec::new(),
                    }),
                    states: Vec::new(),
                    refusal: None,
                    key_ids: Some(vec![key_id]),
                    fields: None,
                    take: None,
                }
            );
            let result = validate("report", &bytes);
            assert!(result.contains("is successful"), "{device_id}: {result}");
        }
    }

    /// The `cddl` tool's verdict on `message` against `root` in `protocol/iof.cddl`.
    fn validate(root: &str, message: &[u8]) -> String {
        let schema = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../protocol/iof.cddl");
        let schema = std::fs::read_to_string(schema).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let cddl = dir.path().join("schema.cddl");
        let cbor = dir.path().join("message.cbor");
        std::fs::write(&cddl, format!("root = {root}\n{schema}")).unwrap();
        std::fs::write(&cbor, message).unwrap();
        let output = Command::new("cddl")
            .arg("validate")
            .arg("--cddl")
            .arg(&cddl)
            .arg("--cbor")
            .arg(&cbor)
            .output()
            .expect("the cddl tool: cargo install cddl --locked");
        format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    }

    #[test]
    fn full_report_bytes() {
        assert_eq!(
            hex::encode(full("dev", 1)),
            "a5008201000163646576020104a3006331\
             2e30016272310280078101"
        );
    }

    #[test]
    fn long_device_id_and_key_id() {
        let id = "a".repeat(30);
        let report = full(&id, 300);
        assert_eq!(&report[6..8], [0x78, 30]);
        assert_eq!(&report[report.len() - 3..], [0x19, 0x01, 0x2c]);
    }
}
