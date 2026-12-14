//! Encoding the flag set IoF sends a device, the `flag-set` rule of `protocol/iof.cddl`,
//! and the COSE_Sign1 message that carries it (RFC 9052, algorithm ESP256).
//!
//! Signing is the caller's: `to_be_signed` gives the bytes to sign and `envelope` wraps
//! the payload with the signature, so the key can live in a file or a signing service.

use minicbor::data::{Tag, Type};
use minicbor::{Decoder, Encoder, decode};

/// The protocol version a set is written in. A device is sent sets of the major version it
/// last reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    /// `[1, 0]`: a set names each flag.
    V1,
    /// `[2, 0]`: a set carries each flag's identifier, `flag_id` of its name.
    V2,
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
    /// Matches a major.minor.patch version between the ends, both included. `None` leaves
    /// that end open.
    Range {
        min: Option<Version>,
        max: Option<Version>,
    },
}

impl Limit {
    /// Whether the firmware version `firmware` matches this limit (IOF-98, IOF-99).
    pub fn admits(&self, firmware: &str) -> bool {
        match self {
            Limit::Exact(text) => text == firmware,
            Limit::Range { min, max } => Version::parse(firmware).is_some_and(|version| {
                min.is_none_or(|min| min <= version) && max.is_none_or(|max| version <= max)
            }),
        }
    }
}

/// A firmware version of the form major.minor.patch, the only form a range compares.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl Version {
    /// Reads exactly three dot-separated runs of digits. Any other text is not a `Version`
    /// and can match a limit only exactly.
    pub fn parse(text: &str) -> Option<Self> {
        let number = |part: &str| {
            if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            part.parse().ok()
        };
        let mut parts = text.split('.');
        let version = Self {
            major: number(parts.next()?)?,
            minor: number(parts.next()?)?,
            patch: number(parts.next()?)?,
        };
        parts.next().is_none().then_some(version)
    }
}

/// Writing to a `Vec` cannot fail.
const INFALLIBLE: &str = "encoding into a Vec cannot fail";

/// The CBOR payload of `set`.
pub fn encode(set: &FlagSet) -> Vec<u8> {
    let mut e = Encoder::new(Vec::new());
    let major = match set.protocol {
        Protocol::V1 => 1,
        Protocol::V2 => 2,
    };
    e.map(if set.full_report { 6 } else { 5 })
        .and_then(|e| e.u8(0)?.array(2)?.u8(major)?.u8(0))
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
        Protocol::V2 => e.u32(flag_id(name)),
    }
    .expect(INFALLIBLE);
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
                            Some(v) => e
                                .array(3)
                                .and_then(|e| e.u64(v.major)?.u64(v.minor)?.u64(v.patch)),
                            None => e.null(),
                        }
                        .expect(INFALLIBLE);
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
    let mut d = Decoder::new(message);
    d.tag()?;
    d.array()?;
    d.bytes()?;
    d.skip()?;
    let mut d = Decoder::new(d.bytes()?);
    let mut found = None;
    for _ in 0..length(d.map()?)? {
        if d.u8()? != 3 {
            d.skip()?;
            continue;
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
    Ok(found)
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
            d.array()?;
            Ok(Some(Version {
                major: d.u64()?,
                minor: d.u64()?,
                patch: d.u64()?,
            }))
        };
        let (min, max) = (end()?, end()?);
        limits.push(Limit::Range { min, max });
    }
    Ok(limits)
}
