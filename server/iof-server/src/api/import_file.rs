//! The file that holds a project's state, as an import reads it: what each part of it says
//! and on which line. Whether it fits the project is `import`'s to say. The format is in
//! `docs/import.md`, and its schema is `ImportFile` in `openapi.json`.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use serde_json::{Value, json};

use super::fields::{NewField, Target};
use super::lifecycle::Lifecycle;
use super::{Error, Limits, SettingValue};
use crate::conditions::{self, Condition};
use crate::lined::{At, Refusal, Text};

/// The version of the format this server reads and writes.
pub(super) const VERSION: u64 = 1;

/// A part of the file, and the line it is on.
#[derive(Debug)]
pub(super) struct Lined<T> {
    pub line: usize,
    pub value: T,
}

#[derive(Debug, Default)]
pub(super) struct File {
    pub fields: Vec<Lined<NewField>>,
    pub groups: Vec<Group>,
    pub flags: Vec<Flag>,
    pub devices: Vec<Device>,
}

#[derive(Debug)]
pub(super) struct Group {
    pub name: Lined<String>,
    /// `None` when the file only names the group.
    pub holds: Option<Lined<Holds>>,
}

/// Which devices a group holds.
#[derive(Debug)]
pub(super) enum Holds {
    Devices(BTreeSet<String>),
    Match {
        conditions: Vec<Lined<Condition>>,
        any: bool,
    },
}

/// A flag. What the file does not say of it is `None` or left out.
#[derive(Debug)]
pub(super) struct Flag {
    pub name: Lined<String>,
    pub description: Option<Lined<String>>,
    pub state: Option<Lined<Lifecycle>>,
    /// The line that says the flag is killed.
    pub killed: Option<usize>,
    pub limits: Option<Lined<Limits>>,
    pub settings: Vec<Lined<Setting>>,
    pub fields: Vec<FieldValue>,
}

#[derive(Debug)]
pub(super) struct Setting {
    /// `all`, `group` or `device`, with the group's name or the device's ID.
    pub scope: &'static str,
    pub scope_id: String,
    /// The setting as it is stored.
    pub value: String,
}

#[derive(Debug)]
pub(super) struct Device {
    pub id: Lined<String>,
    pub fields: Vec<FieldValue>,
}

#[derive(Debug)]
pub(super) struct FieldValue {
    pub line: usize,
    pub name: String,
    pub value: String,
}

impl File {
    /// Reads the file, or refuses it for the first line that is wrong in itself. What is
    /// wrong later in the file is in `refusals` too, for the caller to weigh against what
    /// it finds: a file is refused for the first of all its errors.
    pub(super) fn read(text: &Text<'_>, refusals: &mut Vec<Refusal>) -> Self {
        let mut reader = Reader { refusals };
        let mut file = Self::default();
        let Some(root) = reader.keep(text.value()) else {
            return file;
        };
        let known = ["version", "fields", "groups", "flags", "devices"];
        let Some(mut members) = reader.object(root, "the file", &known) else {
            return file;
        };
        match members.remove("version") {
            Some(version) => {
                let given = reader.keep(version.read::<Value>());
                if given.is_some_and(|given| given != json!(VERSION)) {
                    let message = format!("this server reads version {VERSION} of the format");
                    reader.refuse(version, message);
                }
            }
            None => reader.refuse(root, format!("the file needs \"version\": {VERSION}")),
        }
        let fields = reader.section(&mut members, "fields");
        let groups = reader.section(&mut members, "groups");
        let flags = reader.section(&mut members, "flags");
        let devices = reader.section(&mut members, "devices");

        file.fields = fields
            .into_iter()
            .filter_map(|at| reader.field(at))
            .collect();
        file.groups = groups
            .into_iter()
            .filter_map(|at| reader.group(at))
            .collect();
        file.flags = flags.into_iter().filter_map(|at| reader.flag(at)).collect();
        file.devices = devices
            .into_iter()
            .filter_map(|at| reader.device(at))
            .collect();

        reader.each_once(file.fields.iter().map(|field| {
            let NewField { on, name, .. } = &field.value;
            (field.line, format!("the {} field \"{name}\"", on.as_str()))
        }));
        let named = |what: &'static str, name: &Lined<String>| {
            (name.line, format!("the {what} \"{}\"", name.value))
        };
        reader.each_once(file.groups.iter().map(|group| named("group", &group.name)));
        reader.each_once(file.flags.iter().map(|flag| named("flag", &flag.name)));
        reader.each_once(
            file.devices
                .iter()
                .map(|device| named("device", &device.id)),
        );
        file
    }
}

type Members<'a> = BTreeMap<String, At<'a>>;

/// Reads the parts of a file and keeps the refusals, so the first by line can be named
/// however the parts are read.
struct Reader<'r> {
    refusals: &'r mut Vec<Refusal>,
}

impl Reader<'_> {
    fn refuse(&mut self, at: At<'_>, message: impl Into<String>) {
        self.refusals.push(Refusal::new(at.line(), message));
    }

    fn keep<T>(&mut self, read: Result<T, Refusal>) -> Option<T> {
        read.map_err(|refusal| self.refusals.push(refusal)).ok()
    }

    /// The members of `what`, refusing any it does not have.
    fn object<'a>(&mut self, at: At<'a>, what: &str, known: &[&str]) -> Option<Members<'a>> {
        let members = self.keep(at.members())?;
        for (name, value) in &members {
            if !known.contains(&name.as_str()) {
                let known = known.join(", ");
                self.refuse(*value, format!("{what} has no \"{name}\": it has {known}"));
            }
        }
        Some(members.into_iter().collect())
    }

    /// The items of one of the file's lists, which may be left out.
    fn section<'a>(&mut self, members: &mut Members<'a>, name: &str) -> Vec<At<'a>> {
        let section = members.remove(name);
        section
            .and_then(|at| self.keep(at.list()))
            .unwrap_or_default()
    }

    /// The name or ID in the member `key` of `what`, which is not blank.
    fn name(
        &mut self,
        at: At<'_>,
        members: &mut Members<'_>,
        what: &str,
        key: &str,
    ) -> Option<Lined<String>> {
        let Some(given) = members.remove(key) else {
            self.refuse(at, format!("{what} needs \"{key}\""));
            return None;
        };
        let value: String = self.keep(given.read())?;
        if value.trim().is_empty() {
            self.refuse(given, format!("the \"{key}\" of {what} cannot be empty"));
            return None;
        }
        let line = given.line();
        Some(Lined { line, value })
    }

    /// Refuses a thing named twice, at its second line.
    fn each_once(&mut self, named: impl Iterator<Item = (usize, String)>) {
        let mut seen = HashSet::new();
        for (line, name) in named {
            if seen.contains(&name) {
                let message = format!("{name} is in the file twice");
                self.refusals.push(Refusal::new(line, message));
            }
            seen.insert(name);
        }
    }

    fn field(&mut self, at: At<'_>) -> Option<Lined<NewField>> {
        let value: NewField = self.keep(at.read())?;
        if let Err(message) = value.check() {
            self.refuse(at, message);
            return None;
        }
        let line = at.line();
        Some(Lined { line, value })
    }

    fn group(&mut self, at: At<'_>) -> Option<Group> {
        let known = ["name", "devices", "match", "conditions", "any"];
        let mut members = self.object(at, "a group", &known)?;
        let name = self.name(at, &mut members, "a group", "name")?;
        let given: Vec<(&str, At<'_>)> = ["devices", "match", "conditions"]
            .into_iter()
            .filter_map(|key| Some((key, members.remove(key)?)))
            .collect();
        let any = members.remove("any");
        if let Some((_, second)) = given.get(1) {
            self.refuse(
                *second,
                format!(
                    "the group \"{}\" has one of devices, match and conditions",
                    name.value
                ),
            );
        }
        let holds = given.first().and_then(|(key, at)| {
            let value = match *key {
                "devices" => Holds::Devices(self.group_devices(*at)?),
                key => self.conditions(*at, key == "match")?,
            };
            let line = at.line();
            Some(Lined { line, value })
        });
        let Some(any) = any else {
            return Some(Group { name, holds });
        };
        let asked = self.keep(any.read::<bool>()).unwrap_or_default();
        let holds = holds.map(|holds| Lined {
            line: holds.line,
            value: match holds.value {
                Holds::Match { conditions, .. } => Holds::Match {
                    // With no condition there is nothing for any of them to mean.
                    any: asked && !conditions.is_empty(),
                    conditions,
                },
                listed => listed,
            },
        });
        if !matches!(given.first(), Some(("match" | "conditions", _))) {
            self.refuse(any, "\"any\" goes with a group's match or conditions");
        }
        Some(Group { name, holds })
    }

    fn group_devices(&mut self, at: At<'_>) -> Option<BTreeSet<String>> {
        let mut devices = BTreeSet::new();
        for item in self.keep(at.list())? {
            let Some(id) = self.keep(item.read::<String>()) else {
                continue;
            };
            if id.is_empty() {
                self.refuse(item, "a device ID cannot be empty");
            } else if devices.contains(&id) {
                self.refuse(item, format!("the group lists the device \"{id}\" twice"));
            } else {
                devices.insert(id);
            }
        }
        Some(devices)
    }

    /// A group's `conditions`, or with `equal` its `match`: the value each field equals.
    fn conditions(&mut self, at: At<'_>, equal: bool) -> Option<Holds> {
        let given: Vec<(At<'_>, Option<Value>)> = if equal {
            self.keep(at.members())?
                .into_iter()
                .map(|(field, at)| {
                    let value = self.keep(at.read::<String>());
                    let condition =
                        value.map(|value| json!({"field": field, "op": "equals", "value": value}));
                    (at, condition)
                })
                .collect()
        } else {
            self.keep(at.list())?
                .into_iter()
                .map(|at| (at, self.keep(at.read::<Value>())))
                .collect()
        };
        let mut conditions = Vec::new();
        for (at, condition) in given {
            let line = at.line();
            match condition.map(Condition::given) {
                Some(Ok(value)) => conditions.push(Lined { line, value }),
                Some(Err(message)) => self.refuse(at, message),
                None => {}
            }
        }
        let any = false;
        Some(Holds::Match { conditions, any })
    }

    fn flag(&mut self, at: At<'_>) -> Option<Flag> {
        let known = [
            "name",
            "description",
            "state",
            "killed",
            "limits",
            "settings",
            "fields",
        ];
        let mut members = self.object(at, "a flag", &known)?;
        let name = self.name(at, &mut members, "a flag", "name")?;
        let mut flag = Flag {
            name,
            description: None,
            state: None,
            killed: None,
            limits: None,
            settings: Vec::new(),
            fields: Vec::new(),
        };
        for (key, at) in members {
            let line = at.line();
            match key.as_str() {
                "description" => {
                    flag.description = self.keep(at.read()).map(|value| Lined { line, value });
                }
                "state" => flag.state = self.keep(at.read()).map(|value| Lined { line, value }),
                "killed" => match self.keep(at.read()) {
                    Some(true) => flag.killed = Some(line),
                    Some(false) => self.refuse(
                        at,
                        "\"killed\" is only true: an import lifts no kill, so leave it out",
                    ),
                    None => {}
                },
                "limits" => {
                    let Some(value) = self.keep(at.read::<Limits>()) else {
                        continue;
                    };
                    match value.rows().err() {
                        Some(Error::BadRequest(message)) => self.refuse(at, message),
                        _ => flag.limits = Some(Lined { line, value }),
                    }
                }
                "settings" => flag.settings = self.settings(at),
                "fields" => flag.fields = self.values(at),
                // Refused above.
                _ => {}
            }
        }
        Some(flag)
    }

    fn settings(&mut self, at: At<'_>) -> Vec<Lined<Setting>> {
        let known = ["all_devices", "groups", "devices"];
        let Some(mut members) = self.object(at, "a flag's settings", &known) else {
            return Vec::new();
        };
        let mut given: Vec<(&'static str, String, At<'_>)> = Vec::new();
        if let Some(all) = members.remove("all_devices") {
            given.push(("all", String::new(), all));
        }
        for (key, scope) in [("groups", "group"), ("devices", "device")] {
            let targets = members.remove(key).and_then(|at| self.keep(at.members()));
            for (target, at) in targets.unwrap_or_default() {
                given.push((scope, target, at));
            }
        }
        let mut settings = Vec::new();
        for (scope, scope_id, at) in given {
            let Some(value) = self.keep(at.read::<SettingValue>()) else {
                continue;
            };
            if scope == "device" && scope_id.is_empty() {
                self.refuse(at, "a device ID cannot be empty");
                continue;
            }
            if scope == "device" && matches!(value, SettingValue::Percentage(_)) {
                self.refuse(
                    at,
                    "a percentage is for all devices or a group, not for one device",
                );
                continue;
            }
            let Some(value) = value.stored() else {
                self.refuse(
                    at,
                    "an import removes no setting: give on, off or a percentage, or leave it out",
                );
                continue;
            };
            settings.push(Lined {
                line: at.line(),
                value: Setting {
                    scope,
                    scope_id,
                    value,
                },
            });
        }
        settings
    }

    fn device(&mut self, at: At<'_>) -> Option<Device> {
        let mut members = self.object(at, "a device", &["id", "fields"])?;
        let id = self.name(at, &mut members, "a device", "id")?;
        let fields = members.remove("fields");
        let fields = fields.map(|at| self.values(at)).unwrap_or_default();
        Some(Device { id, fields })
    }

    fn values(&mut self, at: At<'_>) -> Vec<FieldValue> {
        let mut values = Vec::new();
        for (name, at) in self.keep(at.members()).unwrap_or_default() {
            let Some(value) = self.keep(at.read::<String>()) else {
                continue;
            };
            if !conditions::is_value(&value) {
                let message = format!(
                    "the value of the field \"{name}\" must be text with no control characters"
                );
                self.refuse(at, message);
                continue;
            }
            let line = at.line();
            values.push(FieldValue { line, name, value });
        }
        values
    }
}

/// What carries a field, in the words of a refusal.
pub(super) fn undefined(on: Target, name: &str) -> String {
    format!(
        "no {} field is named \"{name}\", in the project or in the file",
        on.as_str()
    )
}
