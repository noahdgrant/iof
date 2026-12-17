//! The rules every converter keeps (IOF-379 to IOF-382): what a source holds, turned into
//! an import file (IOF-275) and a report. Never wider: what can't be carried is left out
//! with whatever depends on it, so a flag stays off where it was. See "The shared rules" in
//! design/converters.md.

use std::collections::{BTreeMap, BTreeSet};

use iof_protocol::condition_version::{is_version, version_order};
use serde::Serialize;

use super::model::{Condition, Device, Flag, Holdings, Kind, Rule, Selects, Serve, Test};
use super::report::{Gap, Report, Setting, Warning, WarningWhy, Why};

/// The condition field every device reports, which needs no definition.
const FIRMWARE_VERSION: &str = "firmware.version";

/// An import file, in the order the import guide shows its parts.
#[derive(Debug, Serialize)]
pub struct File {
    version: u8,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    fields: Vec<FieldDefinition>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    groups: Vec<Group>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    flags: Vec<FileFlag>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    devices: Vec<FileDevice>,
}

impl File {
    /// The file indented, a value to a line, so a refusal's line is one a person finds.
    pub fn json(&self) -> String {
        let mut text = serde_json::to_string_pretty(self).expect("a file is always JSON");
        text.push('\n');
        text
    }
}

#[derive(Debug, Serialize)]
struct FieldDefinition {
    on: &'static str,
    name: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    version: bool,
    must_be_known: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct Group {
    name: String,
    #[serde(flatten)]
    members: Members,
}

/// Who is in a group: the same members make the same group.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
enum Members {
    Devices {
        devices: Vec<String>,
    },
    Conditions {
        conditions: Vec<FileCondition>,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        any: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct FileCondition {
    field: String,
    op: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    values: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    min: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max: Option<String>,
}

#[derive(Debug, Serialize)]
struct FileFlag {
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(skip_serializing_if = "Settings::is_empty")]
    settings: Settings,
}

/// A device's field values.
#[derive(Debug, Serialize)]
struct FileDevice {
    id: String,
    fields: BTreeMap<String, String>,
}

#[derive(Debug, Default, Serialize)]
struct Settings {
    #[serde(skip_serializing_if = "Option::is_none")]
    all_devices: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    groups: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    devices: BTreeMap<String, String>,
}

impl Settings {
    fn is_empty(&self) -> bool {
        self.all_devices.is_none() && self.groups.is_empty() && self.devices.is_empty()
    }
}

/// The source's device IDs and IoF's, from `--device-map`.
pub type DeviceMap = BTreeMap<String, String>;

/// Turns what `source` holds into an import file and its report. `map`, when given,
/// renames each device.
pub fn convert(source: &str, holdings: &Holdings, map: Option<&DeviceMap>) -> (File, Report) {
    let mut work = Work {
        source,
        map,
        fields: BTreeMap::new(),
        groups: Vec::new(),
        unmapped: BTreeSet::new(),
        devices: BTreeSet::new(),
        valued: BTreeSet::new(),
        report: Report {
            source: source.to_owned(),
            ..Report::default()
        },
    };
    let flags = holdings
        .flags
        .iter()
        .filter_map(|flag| work.flag(flag))
        .collect();
    for note in &holdings.gaps {
        work.report.left_out.push(Gap {
            flag: note.flag.clone(),
            rule: None,
            setting: None,
            why: Why::Source,
            detail: note.detail.clone(),
        });
    }
    for note in &holdings.warnings {
        work.report.warnings.push(Warning {
            flag: note.flag.clone(),
            why: WarningWhy::Source,
            detail: note.detail.clone(),
        });
    }
    let devices = work.values(&holdings.devices);
    for id in &work.unmapped {
        work.report.warnings.push(Warning {
            flag: None,
            why: WarningWhy::UnmappedDevice,
            detail: format!("the device map has no \"{id}\", so it is written as it is"),
        });
    }
    // A field only values name is unmarked: the file gives what values the source has.
    let mut definitions: BTreeMap<String, (bool, bool)> = work
        .fields
        .iter()
        .map(|(name, version)| (name.clone(), (*version, true)))
        .collect();
    for name in &work.valued {
        definitions.entry(name.clone()).or_insert((false, false));
    }
    let fields: Vec<FieldDefinition> = definitions
        .into_iter()
        .map(|(name, (version, must_be_known))| FieldDefinition {
            on: "device",
            name,
            version,
            must_be_known,
        })
        .collect();
    work.report.converted.fields = fields.iter().map(|field| field.name.clone()).collect();
    work.report.fields_to_supply = work.fields.keys().cloned().collect();
    work.report.converted.devices = work.devices.len();
    work.report.converted.groups = work.groups.iter().map(|group| group.name.clone()).collect();
    let file = File {
        version: 1,
        fields,
        groups: work.groups,
        flags,
        devices,
    };
    (file, work.report)
}

struct Work<'a> {
    source: &'a str,
    map: Option<&'a DeviceMap>,
    /// Each field a written group names, and whether a rule compares it as a version.
    fields: BTreeMap<String, bool>,
    groups: Vec<Group>,
    unmapped: BTreeSet<String>,
    /// The devices with a setting of their own.
    devices: BTreeSet<String>,
    /// Each field the file gives a device a value of.
    valued: BTreeSet<String>,
    report: Report,
}

impl Work<'_> {
    /// The flag as the file carries it, or `None` when it is left out.
    fn flag(&mut self, flag: &Flag) -> Option<FileFlag> {
        let name = &flag.name;
        if let Kind::Other(what) = &flag.kind {
            self.gap(name, None, None, Why::NotOnOrOff, what.clone());
            return None;
        }
        let mut settings = Settings::default();
        let mut percentages: Vec<u8> = Vec::new();
        // The first rule left out that kept its devices from what comes after it.
        let mut held_back: Option<&str> = None;
        for rule in &flag.rules {
            let serves = normal(rule.serves);
            let members = match self.members(rule) {
                Err(detail) => {
                    let setting = setting("group", serves);
                    self.gap(name, Some(&rule.name), Some(setting), Why::NoEqual, detail);
                    if serves != Serve::On && held_back.is_none() {
                        held_back = Some(&rule.name);
                    }
                    continue;
                }
                Ok(members) => members,
            };
            if let Some(before) = held_back
                && serves != Serve::Off
            {
                let setting = setting("group", serves);
                let detail = format!("rule \"{before}\"");
                self.gap(
                    name,
                    Some(&rule.name),
                    Some(setting),
                    Why::AfterLeftOutRule,
                    detail,
                );
                continue;
            }
            self.define_fields(&members);
            let group = self.group(name, members);
            // First match: a later rule that selects the same devices decides for none.
            if let std::collections::btree_map::Entry::Vacant(entry) = settings.groups.entry(group)
            {
                percentages.extend(percent(serves));
                entry.insert(value(serves));
            }
        }
        if let Some(default) = flag.default.map(normal) {
            match held_back {
                Some(before) if default != Serve::Off => {
                    let setting = setting("all_devices", default);
                    let detail = format!("rule \"{before}\"");
                    self.gap(name, None, Some(setting), Why::AfterLeftOutRule, detail);
                }
                _ => {
                    percentages.extend(percent(default));
                    settings.all_devices = Some(value(default));
                }
            }
        }
        for state in &flag.devices {
            let id = self.device(&state.id);
            self.devices.insert(id.clone());
            let on = if state.on { "on" } else { "off" };
            settings.devices.entry(id).or_insert_with(|| on.to_owned());
        }
        if !percentages.is_empty() {
            let shares: Vec<String> = percentages
                .iter()
                .map(|share| format!("{share}%"))
                .collect();
            self.report.warnings.push(Warning {
                flag: Some(name.clone()),
                why: WarningWhy::Percentage,
                detail: format!(
                    "IoF picks other devices for {} than the source did, as its hash is its \
                     own: some devices turn the behaviour off and others on",
                    shares.join(" and ")
                ),
            });
        }
        self.report.converted.flags.push(name.clone());
        Some(FileFlag {
            name: name.clone(),
            description: flag.description.clone(),
            settings,
        })
    }

    fn gap(
        &mut self,
        flag: &str,
        rule: Option<&str>,
        setting: Option<Setting>,
        why: Why,
        detail: String,
    ) {
        self.report.left_out.push(Gap {
            flag: Some(flag.to_owned()),
            rule: rule.map(str::to_owned),
            setting,
            why,
            detail,
        });
    }

    /// Who the rule selects, as a group's members, or what IoF has no equal for.
    fn members(&mut self, rule: &Rule) -> Result<Members, String> {
        match &rule.selects {
            Selects::NoEqual(what) => Err(what.clone()),
            Selects::Devices(devices) => {
                let mut ids: Vec<String> = devices.iter().map(|id| self.device(id)).collect();
                ids.dedup();
                Ok(Members::Devices { devices: ids })
            }
            Selects::Conditions { any, conditions } => {
                if conditions.is_empty() {
                    return Err("a rule with no conditions".to_owned());
                }
                let conditions = conditions
                    .iter()
                    .map(file_condition)
                    .collect::<Result<_, _>>()?;
                Ok(Members::Conditions {
                    conditions,
                    any: *any,
                })
            }
        }
    }

    fn define_fields(&mut self, members: &Members) {
        let Members::Conditions { conditions, .. } = members else {
            return;
        };
        for condition in conditions {
            if condition.field != FIRMWARE_VERSION {
                let version = matches!(condition.op, "at_least" | "below" | "range");
                *self.fields.entry(condition.field.clone()).or_default() |= version;
            }
        }
    }

    /// The name of the group with these members, made when no rule made it before.
    fn group(&mut self, flag: &str, members: Members) -> String {
        if let Some(group) = self.groups.iter().find(|group| group.members == members) {
            return group.name.clone();
        }
        let stem = format!("{}-{}", self.source, name_part(flag));
        let name = (1..)
            .map(|n| format!("{stem}-{n}"))
            .find(|name| self.groups.iter().all(|group| &group.name != name))
            .expect("some number is free");
        self.groups.push(Group {
            name: name.clone(),
            members,
        });
        name
    }

    /// The devices' field values as the file gives them, by IoF's device IDs. A value a
    /// field can't hold is left out with a warning: it serves no setting, so nothing is
    /// wider without it.
    fn values(&mut self, devices: &[Device]) -> Vec<FileDevice> {
        let mut values: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
        for device in devices {
            let id = self.device(&device.id);
            for (field, value) in &device.fields {
                let why = if !field_name(field) {
                    Some(format!("\"{field}\" can't be a field's name"))
                } else if value.is_empty() || value.chars().any(char::is_control) {
                    Some(
                        "a value is text that is not empty and has no control character".to_owned(),
                    )
                } else {
                    None
                };
                if let Some(why) = why {
                    self.report.warnings.push(Warning {
                        flag: None,
                        why: WarningWhy::Source,
                        detail: format!(
                            "the value of \"{field}\" for the device \"{}\" is left out: {why}",
                            device.id
                        ),
                    });
                    continue;
                }
                self.valued.insert(field.clone());
                values
                    .entry(id.clone())
                    .or_default()
                    .insert(field.clone(), value.clone());
            }
        }
        values
            .into_iter()
            .map(|(id, fields)| FileDevice { id, fields })
            .collect()
    }

    /// The device's ID in IoF.
    fn device(&mut self, id: &str) -> String {
        match self.map {
            None => id.to_owned(),
            Some(map) => map.get(id).cloned().unwrap_or_else(|| {
                self.unmapped.insert(id.to_owned());
                id.to_owned()
            }),
        }
    }
}

/// 0% is off and 100% on.
fn normal(serve: Serve) -> Serve {
    match serve {
        Serve::Percent(0) => Serve::Off,
        Serve::Percent(share) if share >= 100 => Serve::On,
        other => other,
    }
}

fn percent(serve: Serve) -> Option<u8> {
    match serve {
        Serve::Percent(share) => Some(share),
        _ => None,
    }
}

fn value(serve: Serve) -> String {
    match serve {
        Serve::On => "on".to_owned(),
        Serve::Off => "off".to_owned(),
        Serve::Percent(share) => format!("{share}%"),
    }
}

fn setting(target: &str, serve: Serve) -> Setting {
    Setting {
        target: target.to_owned(),
        value: value(serve),
    }
}

/// The text of a name with each character a group's name can't hold turned into `-`.
fn name_part(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect()
}

/// Whether `name` can be a field's: one or more ASCII letters, digits, `-` and `_`.
fn field_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The condition as the file writes it, or why IoF has no equal for it. It keeps to what
/// the server takes, so the dry run refuses none of them.
fn file_condition(condition: &Condition) -> Result<FileCondition, String> {
    let field = &condition.field;
    let firmware = field == FIRMWARE_VERSION;
    if !firmware && !field_name(field) {
        return Err(format!(
            "the property \"{field}\", whose name can't be a field's"
        ));
    }
    let test = &condition.test;
    if firmware && !test.compares_versions() {
        return Err(format!(
            "{FIRMWARE_VERSION} tested other than by at least, below or a range"
        ));
    }
    let operands: Vec<&String> = match test {
        Test::Equals(value)
        | Test::NotEquals(value)
        | Test::AtLeast(value)
        | Test::Below(value) => vec![value],
        Test::In(values) | Test::NotIn(values) | Test::StartsWith(values) => {
            values.iter().collect()
        }
        Test::Range(min, max) => vec![min, max],
    };
    if operands.is_empty()
        || operands
            .iter()
            .any(|value| value.is_empty() || value.chars().any(char::is_control))
    {
        return Err(format!("a value of \"{field}\" that is empty or not text"));
    }
    if matches!(test, Test::In(_) | Test::NotIn(_) | Test::StartsWith(_))
        && operands
            .iter()
            .any(|value| value.contains(',') || value.trim() != value.as_str())
    {
        return Err(format!(
            "a listed value of \"{field}\" with a comma or a space at either end"
        ));
    }
    if test.compares_versions() && operands.iter().any(|value| !is_version(value)) {
        return Err(format!("a value of \"{field}\" that is not a version"));
    }
    if let Test::Range(min, max) = test
        && version_order(min, max).is_gt()
    {
        return Err(format!(
            "a range of \"{field}\" from {min} to {max}, whose ends are the wrong way round"
        ));
    }
    let one = |op, value: &String| FileCondition {
        field: field.clone(),
        op,
        value: Some(value.clone()),
        values: None,
        min: None,
        max: None,
    };
    let many = |op, values: &Vec<String>| FileCondition {
        field: field.clone(),
        op,
        value: None,
        values: Some(values.clone()),
        min: None,
        max: None,
    };
    Ok(match test {
        Test::Equals(value) => one("equals", value),
        Test::NotEquals(value) => one("not_equals", value),
        Test::AtLeast(value) => one("at_least", value),
        Test::Below(value) => one("below", value),
        Test::In(values) => many("in", values),
        Test::NotIn(values) => many("not_in", values),
        Test::StartsWith(values) => many("starts_with", values),
        Test::Range(min, max) => FileCondition {
            field: field.clone(),
            op: "range",
            value: None,
            values: None,
            min: Some(min.clone()),
            max: Some(max.clone()),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::{Condition, Test, file_condition};

    /// A prefix keeps to the rules of a list, as the server's `starts_with` does.
    #[test]
    fn a_prefix_condition_is_written_as_a_list_of_prefixes() {
        let serial = |prefixes: &[&str]| Condition {
            field: "serial".to_owned(),
            test: Test::StartsWith(prefixes.iter().map(|one| (*one).to_owned()).collect()),
        };
        let written = file_condition(&serial(&["SN-7", "SN_8"])).unwrap();
        assert_eq!(
            serde_json::to_value(&written).unwrap(),
            serde_json::json!({"field": "serial", "op": "starts_with", "values": ["SN-7", "SN_8"]})
        );
        assert_eq!(
            file_condition(&serial(&["SN, 7"])),
            Err("a listed value of \"serial\" with a comma or a space at either end".to_owned())
        );
        assert_eq!(
            file_condition(&serial(&[" SN"])),
            Err("a listed value of \"serial\" with a comma or a space at either end".to_owned())
        );
        assert_eq!(
            file_condition(&serial(&[""])),
            Err("a value of \"serial\" that is empty or not text".to_owned())
        );
        assert_eq!(
            file_condition(&Condition {
                field: "firmware.version".to_owned(),
                test: Test::StartsWith(vec!["1.".to_owned()]),
            }),
            Err("firmware.version tested other than by at least, below or a range".to_owned())
        );
    }

    fn on_firmware(test: Test) -> Condition {
        Condition {
            field: "firmware.version".to_owned(),
            test,
        }
    }

    /// A version is what the server compares in a condition: any number of dotted numbers,
    /// then a pre-release and build metadata.
    #[test]
    fn a_version_condition_takes_what_the_server_compares() {
        for test in [
            Test::AtLeast("2.4".to_owned()),
            Test::Below("1.2.3.4".to_owned()),
            Test::Range("38.30".to_owned(), "38.31.0.1".to_owned()),
            Test::AtLeast("1.2.3-rc.1+b7".to_owned()),
            Test::AtLeast("2024.01".to_owned()),
        ] {
            let condition = on_firmware(test.clone());
            assert!(file_condition(&condition).is_ok(), "{test:?}");
        }
        // The server refuses a range whose ends are the wrong way round.
        assert_eq!(
            file_condition(&on_firmware(Test::Range(
                "2.0".to_owned(),
                "1.9".to_owned()
            ))),
            Err(
                "a range of \"firmware.version\" from 2.0 to 1.9, whose ends are the wrong \
                 way round"
                    .to_owned()
            )
        );
        assert!(
            file_condition(&on_firmware(Test::Range(
                "2.0".to_owned(),
                "2.0.0".to_owned()
            )))
            .is_ok()
        );
        for bad in ["v2", "nightly", "1.2.3-", "1.2.3-01", "1..2", "1.2.x"] {
            assert_eq!(
                file_condition(&on_firmware(Test::AtLeast(bad.to_owned()))),
                Err("a value of \"firmware.version\" that is not a version".to_owned()),
                "{bad}"
            );
        }
    }
}
