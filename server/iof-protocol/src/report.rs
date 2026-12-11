//! Decoding the report a device sends back to IoF, the `report` rule of
//! `protocol/iof.cddl`.
//!
//! The bytes come from a connector, so the decoder trusts nothing in them: no length in
//! the message sizes an allocation, an unknown key's value is skipped without recursion,
//! and anything the schema refuses, or that this version cannot read, is an error.

use std::collections::BTreeMap;
use std::fmt;

use minicbor::Decoder;
use minicbor::data::Type;

/// The major protocol versions this decoder reads, whose reports are alike: a report
/// names its flags in each.
const MAJORS: [u64; 2] = [1, 2];

/// A decoded report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// The protocol version, `(major, minor)`.
    pub version: (u64, u64),
    pub device_id: String,
    /// The report sequence number.
    pub sequence: u64,
    /// The number of the flag set the device holds.
    pub held_set: Option<u64>,
    /// Present in a full report.
    pub full: Option<Full>,
    /// Every flag in a full report, otherwise the changed ones.
    pub states: Vec<State>,
    pub refusal: Option<Refusal>,
    /// The key IDs the firmware holds.
    pub key_ids: Option<Vec<u64>>,
    /// Every field value the firmware has set, by field name, when the report carries
    /// them: empty when it has none left.
    pub fields: Option<BTreeMap<String, String>>,
    /// Of two reports under one sequence number, the one with the higher was taken later.
    /// Older agents send none.
    pub take: Option<u64>,
}

/// What only a full report carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Full {
    pub firmware_version: String,
    pub hardware_revision: String,
    pub declared: Vec<Declared>,
}

/// A flag the firmware declares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declared {
    pub name: String,
    /// A restart flag, whose changes take effect at the next restart.
    pub restart: bool,
}

/// One flag's state on the device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    pub name: String,
    pub state: FlagState,
    pub waiting_for_restart: bool,
    pub revert_reason: Option<RevertReason>,
    pub revert_number: Option<u64>,
    /// The agent confirmed the flag by the firmware developer's condition, not on the
    /// firmware's word.
    pub confirmed_by_condition: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlagState {
    Off,
    OnTrial,
    Confirmed,
    Reverted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevertReason {
    Reset,
    Failure,
    LostContact,
}

/// A flag set the device refused, and why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refusal {
    pub set: u64,
    pub reason: RefusalReason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefusalReason {
    Signature,
    Device,
    Older,
    TooLarge,
    Version,
    Malformed,
}

/// Why a report could not be decoded, as a phrase for a log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeError(String);

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "malformed report: {}", self.0)
    }
}

impl std::error::Error for DecodeError {}

impl From<minicbor::decode::Error> for DecodeError {
    fn from(error: minicbor::decode::Error) -> Self {
        Self(error.to_string())
    }
}

fn invalid(message: impl Into<String>) -> DecodeError {
    DecodeError(message.into())
}

/// Decodes one report, which must fill `bytes` exactly.
pub fn decode(bytes: &[u8]) -> Result<Report, DecodeError> {
    let mut d = Decoder::new(bytes);
    let report = report(&mut d)?;
    if d.position() != bytes.len() {
        return Err(invalid("bytes follow the report"));
    }
    Ok(report)
}

fn report(d: &mut Decoder) -> Result<Report, DecodeError> {
    let mut version = None;
    let mut device_id = None;
    let mut sequence = None;
    let mut held_set = None;
    let mut full_report = None;
    let mut states = None;
    let mut refused = None;
    let mut key_ids = None;
    let mut field_values = None;
    let mut take = None;
    map(d, |d, key| match key {
        0 => set(&mut version, key, pair(d)?),
        1 => set(&mut device_id, key, text(d)?),
        2 => set(&mut sequence, key, d.u64()?),
        3 => set(&mut held_set, key, d.u64()?),
        4 => set(&mut full_report, key, full(d)?),
        5 => set(&mut states, key, array(d, state)?),
        6 => set(&mut refused, key, refusal(d)?),
        7 => set(&mut key_ids, key, array(d, |d| Ok(d.u64()?))?),
        8 => set(&mut field_values, key, values(d)?),
        9 => set(&mut take, key, d.u64()?),
        _ => {
            d.skip()?;
            Ok(())
        }
    })?;
    let version = version.ok_or_else(|| missing("report", 0))?;
    if !MAJORS.contains(&version.0) {
        return Err(invalid(format!(
            "protocol version {}.{} is not readable, only 1.x and 2.x",
            version.0, version.1
        )));
    }
    Ok(Report {
        version,
        device_id: device_id.ok_or_else(|| missing("report", 1))?,
        sequence: sequence.ok_or_else(|| missing("report", 2))?,
        held_set,
        full: full_report,
        states: states.unwrap_or_default(),
        refusal: refused,
        key_ids,
        fields: field_values,
        take,
    })
}

fn full(d: &mut Decoder) -> Result<Full, DecodeError> {
    let mut firmware_version = None;
    let mut hardware_revision = None;
    let mut declared = None;
    map(d, |d, key| match key {
        0 => set(&mut firmware_version, key, text(d)?),
        1 => set(&mut hardware_revision, key, text(d)?),
        2 => set(
            &mut declared,
            key,
            array(d, |d| {
                fixed(d, 2)?;
                Ok(Declared {
                    name: text(d)?,
                    restart: d.bool()?,
                })
            })?,
        ),
        _ => Ok(d.skip()?),
    })?;
    Ok(Full {
        firmware_version: firmware_version.ok_or_else(|| missing("full", 0))?,
        hardware_revision: hardware_revision.ok_or_else(|| missing("full", 1))?,
        declared: declared.ok_or_else(|| missing("full", 2))?,
    })
}

fn state(d: &mut Decoder) -> Result<State, DecodeError> {
    let mut name = None;
    let mut state = None;
    let mut waiting = None;
    let mut reason = None;
    let mut number = None;
    let mut by_condition = None;
    map(d, |d, key| match key {
        0 => set(&mut name, key, text(d)?),
        1 => set(&mut state, key, d.u64()?),
        2 => set(&mut waiting, key, d.bool()?),
        3 => set(&mut reason, key, d.u64()?),
        4 => set(&mut number, key, d.u64()?),
        5 => set(&mut by_condition, key, d.bool()?),
        _ => Ok(d.skip()?),
    })?;
    let state = match state.ok_or_else(|| missing("state", 1))? {
        0 => FlagState::Off,
        1 => FlagState::OnTrial,
        2 => FlagState::Confirmed,
        3 => FlagState::Reverted,
        other => return Err(invalid(format!("flag state {other} is not defined"))),
    };
    let revert_reason = match reason {
        None => None,
        Some(1) => Some(RevertReason::Reset),
        Some(2) => Some(RevertReason::Failure),
        Some(3) => Some(RevertReason::LostContact),
        Some(other) => return Err(invalid(format!("revert reason {other} is not defined"))),
    };
    Ok(State {
        name: name.ok_or_else(|| missing("state", 0))?,
        state,
        waiting_for_restart: waiting.unwrap_or(false),
        revert_reason,
        revert_number: number,
        confirmed_by_condition: by_condition.unwrap_or(false),
    })
}

fn refusal(d: &mut Decoder) -> Result<Refusal, DecodeError> {
    let (set, reason) = pair(d)?;
    let reason = match reason {
        1 => RefusalReason::Signature,
        2 => RefusalReason::Device,
        3 => RefusalReason::Older,
        4 => RefusalReason::TooLarge,
        5 => RefusalReason::Version,
        6 => RefusalReason::Malformed,
        other => return Err(invalid(format!("refusal reason {other} is not defined"))),
    };
    Ok(Refusal { set, reason })
}

/// Reads a map of text by text, of definite or indefinite length, refusing a name that
/// appears twice. The map grows with the entries actually read.
fn values(d: &mut Decoder) -> Result<BTreeMap<String, String>, DecodeError> {
    let mut values = BTreeMap::new();
    let mut entry = |d: &mut Decoder| {
        let name = text(d)?;
        if values.contains_key(&name) {
            return Err(invalid(format!("the field {name:?} appears twice")));
        }
        let value = text(d)?;
        values.insert(name, value);
        Ok(())
    };
    match d.map()? {
        Some(length) => {
            for _ in 0..length {
                entry(d)?;
            }
        }
        None => {
            while d.datatype()? != Type::Break {
                entry(d)?;
            }
            d.skip()?;
        }
    }
    Ok(values)
}

/// Reads a map with unsigned keys, of definite or indefinite length, calling `entry` with
/// each key and the decoder at its value.
fn map(
    d: &mut Decoder,
    mut entry: impl FnMut(&mut Decoder, u64) -> Result<(), DecodeError>,
) -> Result<(), DecodeError> {
    match d.map()? {
        Some(length) => {
            for _ in 0..length {
                let key = d.u64()?;
                entry(d, key)?;
            }
        }
        None => {
            while d.datatype()? != Type::Break {
                let key = d.u64()?;
                entry(d, key)?;
            }
            d.skip()?;
        }
    }
    Ok(())
}

/// Reads an array of definite or indefinite length, each item with `item`. The vector
/// grows with the items actually read, never with the length the message claims.
fn array<T>(
    d: &mut Decoder,
    mut item: impl FnMut(&mut Decoder) -> Result<T, DecodeError>,
) -> Result<Vec<T>, DecodeError> {
    let mut items = Vec::new();
    match d.array()? {
        Some(length) => {
            for _ in 0..length {
                items.push(item(d)?);
            }
        }
        None => {
            while d.datatype()? != Type::Break {
                items.push(item(d)?);
            }
            d.skip()?;
        }
    }
    Ok(items)
}

/// Reads the start of an array that must hold exactly `length` items, of definite length.
fn fixed(d: &mut Decoder, length: u64) -> Result<(), DecodeError> {
    match d.array()? {
        Some(found) if found == length => Ok(()),
        _ => Err(invalid(format!("expected an array of {length} items"))),
    }
}

/// Reads `[uint, uint]`.
fn pair(d: &mut Decoder) -> Result<(u64, u64), DecodeError> {
    fixed(d, 2)?;
    Ok((d.u64()?, d.u64()?))
}

/// Reads a text string, of definite or indefinite length.
fn text(d: &mut Decoder) -> Result<String, DecodeError> {
    let mut text = String::new();
    for chunk in d.str_iter()? {
        text.push_str(chunk?);
    }
    Ok(text)
}

/// Stores a key's value, refusing a key that appears twice in one map.
fn set<T>(slot: &mut Option<T>, key: u64, value: T) -> Result<(), DecodeError> {
    if slot.replace(value).is_some() {
        return Err(invalid(format!("key {key} appears twice")));
    }
    Ok(())
}

fn missing(rule: &str, key: u64) -> DecodeError {
    invalid(format!("{rule} lacks key {key}"))
}
