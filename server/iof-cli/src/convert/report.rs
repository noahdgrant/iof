//! What a conversion carried, left out and warns of (IOF-383): one value, printed as JSON
//! for a script and as sentences for a person. See "The report" in design/converters.md.

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    /// The source's name.
    pub source: String,
    pub converted: Converted,
    pub left_out: Vec<Gap>,
    pub warnings: Vec<Warning>,
    /// The fields whose values the consumer must supply, since devices do not report them.
    pub fields_to_supply: Vec<String>,
}

/// What the file carries.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Converted {
    pub flags: Vec<String>,
    pub groups: Vec<String>,
    pub fields: Vec<String>,
    /// How many devices have a setting of their own.
    pub devices: usize,
}

/// Something left out, and why.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gap {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flag: Option<String>,
    /// The rule left out, by the source's name for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    /// The setting left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setting: Option<Setting>,
    pub why: Why,
    pub detail: String,
}

/// A setting as the report names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setting {
    /// `all_devices` or `group`.
    pub target: String,
    /// `on`, `off` or a percentage such as `20%`.
    pub value: String,
}

/// Why something was left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// The flag's values are not on and off (IOF-379).
    NotOnOrOff,
    /// The rule has no equal in IoF, so neither has its setting (IOF-380).
    NoEqual,
    /// The setting came after a rule left out that held devices back from it (IOF-380).
    AfterLeftOutRule,
    /// The source left it out.
    Source,
}

/// Something to know that is not a gap.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Warning {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flag: Option<String>,
    pub why: WarningWhy,
    pub detail: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WarningWhy {
    /// IoF picks other devices for a percentage than the source did (IOF-381).
    Percentage,
    /// A device ID the mapping file lacks, written as it is (IOF-382).
    UnmappedDevice,
    /// The source warns of it.
    Source,
}

impl Report {
    /// The report as JSON, indented, with a line break at the end.
    pub fn json(&self) -> String {
        let mut text = serde_json::to_string_pretty(self).expect("a report is always JSON");
        text.push('\n');
        text
    }

    /// The report in sentences, for the terminal.
    pub fn text(&self) -> String {
        let mut out = String::new();
        let converted = &self.converted;
        let _ = writeln!(
            out,
            "Converted from {}: {}, {}, {} and settings for {}.",
            self.source,
            counted(converted.flags.len(), "flag"),
            counted(converted.groups.len(), "group"),
            counted(converted.fields.len(), "field"),
            counted(converted.devices, "device"),
        );
        if !self.left_out.is_empty() {
            out.push_str("\nLeft out:\n");
            for gap in &self.left_out {
                let _ = writeln!(out, "  {}", gap.sentence());
            }
        }
        if !self.warnings.is_empty() {
            out.push_str("\nWarnings:\n");
            for warning in &self.warnings {
                let flag = warning
                    .flag
                    .as_deref()
                    .map(|flag| format!("{flag}: "))
                    .unwrap_or_default();
                let _ = writeln!(out, "  {flag}{}", warning.detail);
            }
        }
        if !self.fields_to_supply.is_empty() {
            let _ = writeln!(
                out,
                "\nDevices report only their ID and versions. Supply each device's values of: {}",
                self.fields_to_supply.join(", ")
            );
        }
        out
    }
}

impl Gap {
    /// The gap as one line of the terminal report.
    fn sentence(&self) -> String {
        let flag = self
            .flag
            .as_deref()
            .map(|flag| format!("{flag}: "))
            .unwrap_or_default();
        let setting = |setting: &Setting| match setting.target.as_str() {
            "all_devices" => format!("the setting {} for all devices", setting.value),
            _ => format!("its setting {}", setting.value),
        };
        let what = match (self.why, &self.rule, &self.setting) {
            (Why::NotOnOrOff, ..) => format!("the flag, as {}", self.detail),
            (Why::NoEqual, Some(rule), Some(given)) => format!(
                "rule \"{rule}\" and {}, as IoF has no equal for {}",
                setting(given),
                self.detail
            ),
            (Why::NoEqual, Some(rule), None) => {
                format!("rule \"{rule}\", as IoF has no equal for {}", self.detail)
            }
            (Why::AfterLeftOutRule, rule, Some(given)) => {
                let after = rule
                    .as_deref()
                    .map(|rule| format!(" of rule \"{rule}\""))
                    .unwrap_or_default();
                format!(
                    "{}{after}, as it comes after {}, which held devices back from it",
                    setting(given),
                    self.detail
                )
            }
            _ => self.detail.clone(),
        };
        format!("{flag}{what}")
    }
}

fn counted(count: usize, what: &str) -> String {
    if count == 1 {
        format!("1 {what}")
    } else {
        format!("{count} {what}s")
    }
}
