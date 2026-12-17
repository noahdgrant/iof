//! What a source found, in the one shape every source answers with. A source says what it
//! holds and decides nothing: `rules.rs` decides what of it the import file carries. See
//! "What a source is" in design/converters.md.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Everything a source holds.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Holdings {
    /// The flags, in the order the report lists them.
    #[serde(default)]
    pub flags: Vec<Flag>,
    /// What the source left out of its own accord, such as a feature no flag can use.
    #[serde(default)]
    pub gaps: Vec<Note>,
    /// What the operator should know that is not a gap.
    #[serde(default)]
    pub warnings: Vec<Note>,
    /// Field values of devices, for a source that keeps values the operator asked for.
    #[serde(default)]
    pub devices: Vec<Device>,
}

/// A device's field values, by the source's device ID.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Device {
    pub id: String,
    /// Each value by its field's name.
    pub fields: BTreeMap<String, String>,
}

/// A gap or a warning only the source knows of.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Note {
    /// The flag it is about, if one.
    #[serde(default)]
    pub flag: Option<String>,
    /// What was left out or should be known, in a sentence.
    pub detail: String,
}

/// One flag of the source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Flag {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    /// Whether its values are on and off.
    #[serde(default)]
    pub kind: Kind,
    /// Its rules in the source's order: the first that selects a device decides for it.
    #[serde(default)]
    pub rules: Vec<Rule>,
    /// What a device no rule selects gets, or `None` when the source says nothing.
    #[serde(default)]
    pub default: Option<Serve>,
    /// Each device's own state, by the source's device ID, for a source that keeps one. It
    /// takes precedence over every rule.
    #[serde(default)]
    pub devices: Vec<DeviceState>,
}

/// What kind of values a flag has.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// On and off.
    #[default]
    OnOff,
    /// Anything else, said for the report, such as "its values are strings".
    Other(String),
}

/// A rule of a flag.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// How the source names it, or a description of it, for the report.
    pub name: String,
    pub selects: Selects,
    pub serves: Serve,
}

/// The devices a rule selects.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Selects {
    /// These devices, by the source's IDs.
    Devices(Vec<String>),
    /// The devices that meet all the conditions, or with `any` one of them.
    Conditions {
        #[serde(default)]
        any: bool,
        conditions: Vec<Condition>,
    },
    /// Something IoF has no equal for, said for the report, such as "membership of a
    /// segment".
    NoEqual(String),
}

/// A condition on a device property, as IoF's field conditions have them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Condition {
    /// The property, or `firmware.version`.
    pub field: String,
    pub test: Test,
}

/// What a condition tests. The comparisons of versions mark the field as a version.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Test {
    Equals(String),
    NotEquals(String),
    In(Vec<String>),
    NotIn(Vec<String>),
    /// Starts with one of these, compared as text, case included.
    StartsWith(Vec<String>),
    AtLeast(String),
    Below(String),
    Range(String, String),
}

impl Test {
    /// Whether it compares versions.
    pub fn compares_versions(&self) -> bool {
        matches!(self, Test::AtLeast(_) | Test::Below(_) | Test::Range(..))
    }
}

/// What a rule, the default or a device's own state gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Serve {
    On,
    Off,
    /// On for this share of the devices, 0 to 100.
    Percent(u8),
}

/// A device's own state of a flag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceState {
    /// The source's ID for the device.
    pub id: String,
    pub on: bool,
}
