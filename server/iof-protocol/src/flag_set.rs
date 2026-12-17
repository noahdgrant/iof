//! Encoding the flag set IoF sends a device, the `flag-set` rule of `protocol/iof.cddl`,
//! and the COSE_Sign1 message that carries it (RFC 9052, algorithm ESP256).
//!
//! Signing is the caller's: `to_be_signed` gives the bytes to sign and `envelope` wraps
//! the payload with the signature, so the key can live in a file or a signing service.

use minicbor::data::{Tag, Type};
use minicbor::{Decoder, Encoder, decode};

/// The protocol version a set is written in. A device is sent sets of the major version it
/// last reported.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Protocol {
    /// `[1, 0]`: a set names each flag. A device that has not reported is sent this.
    #[default]
    V1,
    /// `[2, 0]`: a set carries each flag's identifier, `flag_id` of its name.
    V2,
    /// `[2, 1]`: as `V2`, and a range end may have any number of numbers.
    V2_1,
}

impl Protocol {
    /// The protocol a device that last reported `version`, `(major, minor)`, reads; `None`
    /// is a device that has not reported.
    pub fn of_reported(version: Option<(u64, u64)>) -> Self {
        match version {
            Some((2, 1..) | (3.., _)) => Protocol::V2_1,
            Some((2, _)) => Protocol::V2,
            _ => Protocol::V1,
        }
    }

    /// Whether an agent of this protocol can be told `limits`. One before `[2, 1]` reads a
    /// range end of exactly three numbers, so a shorter end is padded with zeros for it, and
    /// one longer only by zeros at its end is cut to three, which are the same version. Any
    /// other end can't be said: a flag with such limits is left out of its set, which keeps
    /// it off there (IOF-98).
    pub fn carries(self, limits: &[Limit]) -> bool {
        self.reads_any_length()
            || limits.iter().all(|limit| match limit {
                Limit::Exact(_) => true,
                Limit::Range { min, max } => [min, max]
                    .into_iter()
                    .flatten()
                    .all(|end| end.significant().len() <= 3),
            })
    }

    /// Whether its agent reads, and matches firmware versions to, range ends of any number
    /// of numbers.
    fn reads_any_length(self) -> bool {
        self == Protocol::V2_1
    }
}

/// A flag's identifier: the 32-bit FNV-1a hash of its name's UTF-8 bytes (IOF-252). Two
/// flags of a project may not share one (IOF-253).
pub fn flag_id(name: &str) -> u32 {
    name.bytes().fold(0x811c_9dc5, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    })
}

/// The external authenticated data, so no other signature by the same key passes as a
/// flag set.
const EXTERNAL_AAD: &[u8] = b"iof-flag-set";

/// ESP256: ECDSA on P-256 with SHA-256 (RFC 9864).
const ESP256: i64 = -9;

/// The COSE tag of a COSE_Sign1 message.
const COSE_SIGN1: u64 = 18;

/// What a flag set lists for one device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlagSet {
    pub protocol: Protocol,
    pub device_id: String,
    /// The set number. Numbers only increase.
    pub number: u64,
    /// The flags targeted on. A flag not listed is off.
    pub flags: Vec<Flag>,
    /// The names of disabled flags.
    pub disabled: Vec<String>,
    /// The set asks the device for a full report.
    pub full_report: bool,
}

/// A flag listed on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flag {
    pub name: String,
    /// The firmware versions the flag may run on. Empty is no limit.
    pub limits: Vec<Limit>,
    /// The revert number an operator retries.
    pub retry: Option<u64>,
}

/// One allowed firmware version, or range of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Limit {
    /// Matches only this exact text.
    Exact(String),
    /// Matches a version of dot-separated numbers between the ends, both included. `None`
    /// leaves that end open.
    Range {
        min: Option<Version>,
        max: Option<Version>,
    },
}

impl Limit {
    /// Whether an agent of `protocol` running the firmware version `firmware` matches this
    /// limit. One before `[2, 1]` matches a range only to a version of exactly three
    /// numbers, so any other runs the flag off there.
    pub fn admits_on(&self, firmware: &str, protocol: Protocol) -> bool {
        let readable = || {
            protocol.reads_any_length()
                || Version::parse(firmware).is_some_and(|version| version.numbers().len() == 3)
        };
        self.admits(firmware) && (matches!(self, Limit::Exact(_)) || readable())
    }

    /// Whether the firmware version `firmware` matches this limit (IOF-98, IOF-99).
    pub fn admits(&self, firmware: &str) -> bool {
        match self {
            Limit::Exact(text) => text == firmware,
            Limit::Range { min, max } => Version::parse(firmware).is_some_and(|version| {
                min.as_ref().is_none_or(|min| *min <= version)
                    && max.as_ref().is_none_or(|max| version <= *max)
            }),
        }
    }
}

/// A firmware version of one or more dot-separated numbers, each of 64 bits at most, such as
/// `38.30` or `1.2.3.4`: the only form a range compares (IOF-98). Versions compare number by
/// number from the left, a missing number counting as 0, so `2.3` equals `2.3.0`. The
/// numbers are kept as written, to say the version as it was given.
#[derive(Debug, Clone)]
pub struct Version(Vec<u64>);

impl Version {
    /// The version of these numbers, or `None` for none.
    pub fn from_numbers(numbers: Vec<u64>) -> Option<Self> {
        (!numbers.is_empty()).then_some(Self(numbers))
    }

    /// Reads one or more dot-separated runs of digits, each fitting 64 bits. Any other text,
    /// a pre-release included, is not a `Version` and can match a limit only exactly.
    pub fn parse(text: &str) -> Option<Self> {
        let number = |part: &str| {
            if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            part.parse().ok()
        };
        text.split('.').map(number).collect::<Option<_>>().map(Self)
    }

    /// The numbers, as written.
    pub fn numbers(&self) -> &[u64] {
        &self.0
    }

    /// The numbers with no zeros at the end, which is what decides the order.
    pub fn significant(&self) -> &[u64] {
        let kept = self.0.iter().rposition(|&n| n != 0).map_or(0, |at| at + 1);
        &self.0[..kept]
    }
}

impl PartialEq for Version {
    fn eq(&self, other: &Self) -> bool {
        self.significant() == other.significant()
    }
}

impl Eq for Version {}

impl std::hash::Hash for Version {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.significant().hash(state);
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Version {
    /// Number by number from the left; without zeros at the end, a missing number is the
    /// lower, as 0 is the lowest a number can be.
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.significant().cmp(other.significant())
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (at, number) in self.0.iter().enumerate() {
            if at > 0 {
                f.write_str(".")?;
            }
            write!(f, "{number}")?;
        }
        Ok(())
    }
}

/// Writing to a `Vec` cannot fail.
const INFALLIBLE: &str = "encoding into a Vec cannot fail";

/// The CBOR payload of `set`.
pub fn encode(set: &FlagSet) -> Vec<u8> {
    let mut e = Encoder::new(Vec::new());
    let (major, minor) = match set.protocol {
        Protocol::V1 => (1, 0),
        Protocol::V2 => (2, 0),
        Protocol::V2_1 => (2, 1),
    };
    e.map(if set.full_report { 6 } else { 5 })
        .and_then(|e| e.u8(0)?.array(2)?.u8(major)?.u8(minor))
        .and_then(|e| e.u8(1)?.str(&set.device_id))
        .and_then(|e| e.u8(2)?.u64(set.number))
        .and_then(|e| e.u8(3)?.array(set.flags.len() as u64))
        .expect(INFALLIBLE);
    for flag in &set.flags {
        encode_flag(&mut e, set.protocol, flag);
    }
    e.u8(4)
        .and_then(|e| e.array(set.disabled.len() as u64))
        .expect(INFALLIBLE);
    for name in &set.disabled {
        encode_name(&mut e, set.protocol, name);
    }
    if set.full_report {
        e.u8(5).and_then(|e| e.bool(true)).expect(INFALLIBLE);
    }
    e.into_writer()
}

/// A flag as `protocol` carries it: its name, or its identifier.
fn encode_name(e: &mut Encoder<Vec<u8>>, protocol: Protocol, name: &str) {
    match protocol {
        Protocol::V1 => e.str(name),
        Protocol::V2 | Protocol::V2_1 => e.u32(flag_id(name)),
    }
    .expect(INFALLIBLE);
}

/// A range end. To an agent before `[2, 1]` it is written without zeros at its end, padded
/// with zeros to three numbers, which it reads alike; a longer one is written as it is, so
/// its caller leaves out a flag [`Protocol::carries`] refuses.
fn encode_version(e: &mut Encoder<Vec<u8>>, protocol: Protocol, version: &Version) {
    let (numbers, padded) = if protocol.reads_any_length() {
        (version.numbers(), version.numbers().len())
    } else {
        (version.significant(), version.significant().len().max(3))
    };
    e.array(padded as u64).expect(INFALLIBLE);
    for at in 0..padded {
        e.u64(numbers.get(at).copied().unwrap_or(0))
            .expect(INFALLIBLE);
    }
}

fn encode_flag(e: &mut Encoder<Vec<u8>>, protocol: Protocol, flag: &Flag) {
    let entries = 1 + u64::from(!flag.limits.is_empty()) + u64::from(flag.retry.is_some());
    e.map(entries).and_then(|e| e.u8(0)).expect(INFALLIBLE);
    encode_name(e, protocol, &flag.name);
    // The schema wants at least one limit, so no limits is no key 1.
    if !flag.limits.is_empty() {
        e.u8(1)
            .and_then(|e| e.array(flag.limits.len() as u64))
            .expect(INFALLIBLE);
        for limit in &flag.limits {
            match limit {
                Limit::Exact(text) => {
                    e.str(text).expect(INFALLIBLE);
                }
                Limit::Range { min, max } => {
                    e.array(2).expect(INFALLIBLE);
                    for end in [min, max] {
                        match end {
                            Some(version) => encode_version(e, protocol, version),
                            None => {
                                e.null().expect(INFALLIBLE);
                            }
                        }
                    }
                }
            }
        }
    }
    if let Some(retry) = flag.retry {
        e.u8(2).and_then(|e| e.u64(retry)).expect(INFALLIBLE);
    }
}

/// The protected header: the algorithm and the key ID, as the big-endian bytes of the
/// number with no leading zeros (one zero byte for key 0).
pub fn protected(key_id: u64) -> Vec<u8> {
    let bytes = key_id.to_be_bytes();
    let first = bytes
        .iter()
        .position(|&b| b != 0)
        .unwrap_or(bytes.len() - 1);
    let mut e = Encoder::new(Vec::new());
    e.map(2)
        .and_then(|e| e.u8(1)?.i64(ESP256))
        .and_then(|e| e.u8(4)?.bytes(&bytes[first..]))
        .expect(INFALLIBLE);
    e.into_writer()
}

/// The bytes a signer signs: the COSE `Sig_structure` of a COSE_Sign1 message with this
/// protected header and payload.
pub fn to_be_signed(protected: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut e = Encoder::new(Vec::new());
    e.array(4)
        .and_then(|e| e.str("Signature1"))
        .and_then(|e| e.bytes(protected))
        .and_then(|e| e.bytes(EXTERNAL_AAD))
        .and_then(|e| e.bytes(payload))
        .expect(INFALLIBLE);
    e.into_writer()
}

/// The tagged COSE_Sign1 message, with an empty unprotected header.
pub fn envelope(protected: &[u8], payload: &[u8], signature: &[u8; 64]) -> Vec<u8> {
    let mut e = Encoder::new(Vec::new());
    e.tag(Tag::new(COSE_SIGN1))
        .and_then(|e| e.array(4))
        .and_then(|e| e.bytes(protected))
        .and_then(|e| e.map(0))
        .and_then(|e| e.bytes(payload))
        .and_then(|e| e.bytes(signature))
        .expect(INFALLIBLE);
    e.into_writer()
}

/// The firmware limits with which the signed set `message`, as [`envelope`] gives it, lists
/// the flag `name` on, or `None` when the set does not list it on. The signature is not
/// checked: this reads back a set the server keeps.
pub fn listed_on(message: &[u8], name: &str) -> Result<Option<Vec<Limit>>, decode::Error> {
    listed(message, name).map(|(_, found)| found)
}

/// What [`listed_on`] gives, and the protocol the set is written in, which says how its
/// agent matches the limits ([`Limit::admits_on`]).
pub fn listed(message: &[u8], name: &str) -> Result<(Protocol, Option<Vec<Limit>>), decode::Error> {
    let mut d = Decoder::new(message);
    d.tag()?;
    d.array()?;
    d.bytes()?;
    d.skip()?;
    let mut d = Decoder::new(d.bytes()?);
    let mut found = None;
    let mut protocol = Protocol::V1;
    for _ in 0..length(d.map()?)? {
        match d.u8()? {
            0 => {
                d.array()?;
                protocol = Protocol::of_reported(Some((d.u64()?, d.u64()?)));
                continue;
            }
            3 => {}
            _ => {
                d.skip()?;
                continue;
            }
        }
        for _ in 0..length(d.array()?)? {
            let mut named = false;
            let mut limits = Vec::new();
            for _ in 0..length(d.map()?)? {
                match d.u8()? {
                    0 if d.datatype()? == Type::String => named = d.str()? == name,
                    0 => named = d.u32()? == flag_id(name),
                    1 => limits = decode_limits(&mut d)?,
                    _ => d.skip()?,
                }
            }
            if named {
                found = Some(limits);
            }
        }
    }
    Ok((protocol, found))
}

/// A length [`encode`] wrote, which is always stated.
fn length(stated: Option<u64>) -> Result<u64, decode::Error> {
    stated.ok_or_else(|| decode::Error::message("a length is not stated"))
}

fn decode_limits(d: &mut Decoder<'_>) -> Result<Vec<Limit>, decode::Error> {
    let mut limits = Vec::new();
    for _ in 0..length(d.array()?)? {
        if d.datatype()? == Type::String {
            limits.push(Limit::Exact(d.str()?.to_owned()));
            continue;
        }
        d.array()?;
        let mut end = || -> Result<Option<Version>, decode::Error> {
            if d.datatype()? == Type::Null {
                d.null()?;
                return Ok(None);
            }
            let numbers = (0..length(d.array()?)?)
                .map(|_| d.u64())
                .collect::<Result<Vec<_>, _>>()?;
            Version::from_numbers(numbers)
                .map(Some)
                .ok_or_else(|| decode::Error::message("a version has no number"))
        };
        let (min, max) = (end()?, end()?);
        limits.push(Limit::Range { min, max });
    }
    Ok(limits)
}
