//! The reports a simulated device sends, the `report` rule of `protocol/iof.cddl`, in protocol
//! version 1.0. The tests read each back with `iof_protocol::report::decode`, the decoder the
//! server uses.

use minicbor::Encoder;

/// The firmware every simulated device runs, and its hardware.
const FIRMWARE: &str = "1.0.0";
const HARDWARE: &str = "load";
/// The key the devices hold: the server signs with key 1 (scripts/load.sh).
const KEY_ID: u64 = 1;

/// A flag's state as a report gives it: off, or confirmed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum On {
    Off,
    Confirmed,
}

/// What every report starts with.
pub struct Header<'a> {
    pub device_id: &'a str,
    pub sequence: u64,
    pub held: Option<u64>,
}

/// A full report: the firmware declares every flag in `flags`, each in its state.
pub fn full(header: &Header<'_>, flags: &[(&str, On)]) -> Vec<u8> {
    let mut e = start(header, 3);
    e.u8(4)
        .and_then(|e| e.map(3)?.u8(0)?.str(FIRMWARE)?.u8(1)?.str(HARDWARE)?.u8(2))
        .and_then(|e| e.array(flags.len() as u64))
        .expect(INFALLIBLE);
    for (name, _) in flags {
        e.array(2)
            .and_then(|e| e.str(name)?.bool(false))
            .expect(INFALLIBLE);
    }
    states(&mut e, flags);
    e.u8(7)
        .and_then(|e| e.array(1)?.u64(KEY_ID))
        .expect(INFALLIBLE);
    e.into_writer()
}

/// A changes-only report with the flags whose state changed.
pub fn changes(header: &Header<'_>, changed: &[(&str, On)]) -> Vec<u8> {
    let mut e = start(header, 1);
    states(&mut e, changed);
    e.into_writer()
}

const INFALLIBLE: &str = "writing to a Vec cannot fail";

/// The version, device ID, sequence and held set, in a map of those and `more` entries.
fn start(header: &Header<'_>, more: u64) -> Encoder<Vec<u8>> {
    let mut e = Encoder::new(Vec::new());
    e.map(3 + u64::from(header.held.is_some()) + more)
        .and_then(|e| e.u8(0)?.array(2)?.u8(1)?.u8(0))
        .and_then(|e| e.u8(1)?.str(header.device_id))
        .and_then(|e| e.u8(2)?.u64(header.sequence))
        .expect(INFALLIBLE);
    if let Some(held) = header.held {
        e.u8(3).and_then(|e| e.u64(held)).expect(INFALLIBLE);
    }
    e
}

fn states(e: &mut Encoder<Vec<u8>>, flags: &[(&str, On)]) {
    e.u8(5)
        .and_then(|e| e.array(flags.len() as u64))
        .expect(INFALLIBLE);
    for (name, on) in flags {
        let state = match on {
            On::Off => 0,
            On::Confirmed => 2,
        };
        e.map(2)
            .and_then(|e| e.u8(0)?.str(name)?.u8(1)?.u8(state))
            .expect(INFALLIBLE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iof_protocol::report::{FlagState, decode};

    #[test]
    fn a_full_report_declares_every_flag_in_its_state() {
        let header = Header {
            device_id: "load-1",
            sequence: 4,
            held: Some(9),
        };
        let bytes = full(&header, &[("a", On::Confirmed), ("b", On::Off)]);
        let report = decode(&bytes).unwrap();
        assert_eq!(report.version, (1, 0));
        assert_eq!(report.device_id, "load-1");
        assert_eq!(report.sequence, 4);
        assert_eq!(report.held_set, Some(9));
        let full = report.full.unwrap();
        assert_eq!(full.firmware_version, FIRMWARE);
        let declared: Vec<_> = full.declared.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(declared, ["a", "b"]);
        let states: Vec<_> = report
            .states
            .iter()
            .map(|s| (s.name.as_str(), s.state))
            .collect();
        assert_eq!(states, [("a", FlagState::Confirmed), ("b", FlagState::Off)]);
        assert_eq!(report.key_ids, Some(vec![KEY_ID]));
    }

    #[test]
    fn a_first_full_report_holds_no_set() {
        let header = Header {
            device_id: "d",
            sequence: 1,
            held: None,
        };
        let report = decode(&full(&header, &[("a", On::Off)])).unwrap();
        assert_eq!(report.held_set, None);
    }

    #[test]
    fn a_changes_only_report_holds_its_set_and_names_only_the_changes() {
        let header = Header {
            device_id: "d",
            sequence: 2,
            held: Some(3),
        };
        let report = decode(&changes(&header, &[("b", On::Off)])).unwrap();
        assert_eq!(report.held_set, Some(3));
        assert!(report.full.is_none());
        assert_eq!(report.states.len(), 1);
        assert_eq!(report.states[0].state, FlagState::Off);
        let none = decode(&changes(&header, &[])).unwrap();
        assert!(none.states.is_empty());
    }
}
