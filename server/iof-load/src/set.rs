//! What a simulated device reads of a signed flag set (`protocol/iof.cddl`): its number, the
//! flags it lists on and whether it asks for a full report. The device trusts the server, so
//! the signature is not checked.

use minicbor::Decoder;
use minicbor::data::Type;
use minicbor::decode::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Set {
    pub number: u64,
    /// The flags listed on, by name: the devices report protocol 1.0, so sets name flags.
    pub on: Vec<String>,
    pub full_report: bool,
}

impl Set {
    pub fn lists_on(&self, name: &str) -> bool {
        self.on.iter().any(|flag| flag == name)
    }
}

/// Reads the COSE_Sign1 message `message`.
pub fn read(message: &[u8]) -> Result<Set, Error> {
    let mut d = Decoder::new(message);
    d.tag()?;
    d.array()?;
    d.bytes()?;
    d.skip()?;
    let mut d = Decoder::new(d.bytes()?);
    let mut set = Set {
        number: 0,
        on: Vec::new(),
        full_report: false,
    };
    for _ in 0..stated(d.map()?)? {
        match d.u8()? {
            2 => set.number = d.u64()?,
            3 => {
                for _ in 0..stated(d.array()?)? {
                    for _ in 0..stated(d.map()?)? {
                        match d.u8()? {
                            0 if d.datatype()? == Type::String => set.on.push(d.str()?.to_owned()),
                            _ => d.skip()?,
                        }
                    }
                }
            }
            5 => set.full_report = d.bool()?,
            _ => d.skip()?,
        }
    }
    Ok(set)
}

fn stated(length: Option<u64>) -> Result<u64, Error> {
    length.ok_or_else(|| Error::message("a length is not stated"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use iof_protocol::flag_set::{self, Flag, FlagSet, Limit, Protocol};

    fn signed(set: &FlagSet) -> Vec<u8> {
        let protected = flag_set::protected(1);
        flag_set::envelope(&protected, &flag_set::encode(set), &[0; 64])
    }

    fn flag(name: &str, limits: Vec<Limit>) -> Flag {
        Flag {
            name: name.into(),
            limits,
            retry: Some(2),
        }
    }

    #[test]
    fn reads_the_number_the_flags_on_and_a_full_report_request() {
        let message = signed(&FlagSet {
            protocol: Protocol::V1,
            device_id: "load-1".into(),
            number: 42,
            flags: vec![
                flag("a", vec![Limit::Exact("1.0.0".into())]),
                flag("b", Vec::new()),
            ],
            disabled: vec!["c".into()],
            full_report: true,
        });
        let set = read(&message).unwrap();
        assert_eq!(set.number, 42);
        assert_eq!(set.on, ["a", "b"]);
        assert!(set.lists_on("b"));
        assert!(!set.lists_on("c"));
        assert!(set.full_report);
    }

    #[test]
    fn a_set_with_nothing_on_asks_for_nothing() {
        let message = signed(&FlagSet {
            protocol: Protocol::V1,
            device_id: "d".into(),
            number: 1,
            flags: Vec::new(),
            disabled: Vec::new(),
            full_report: false,
        });
        let set = read(&message).unwrap();
        assert!(set.on.is_empty());
        assert!(!set.full_report);
    }

    #[test]
    fn refuses_what_is_not_a_set() {
        assert!(read(&[0x01]).is_err());
    }
}
