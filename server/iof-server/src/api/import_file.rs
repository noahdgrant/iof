//! The file that holds a project's state, as an import reads it: what each part of it says
//! and on which line. Whether it fits the project is `import`'s to say. The format is in
//! `docs/import.md`, and its schema is `ImportFile` in `openapi.json`.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use serde_json::{Map, Value, json};

use super::fields::{NewField, Target};
use super::lifecycle::Lifecycle;
use super::templates::{self, Template};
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
    /// The groups the file makes standing exclusions (IOF-400).
    pub standing_exclusions: Vec<Exclusion>,
    pub templates: Vec<NamedTemplate>,
    /// The line that says every new flag must start from a template (IOF-360).
    pub templates_required: Option<usize>,
    pub flags: Vec<Flag>,
    pub devices: Vec<Device>,
    broken: Broken,
}

/// A flag template, and the line of its name.
#[derive(Debug)]
pub(super) struct NamedTemplate {
    pub name: Lined<String>,
    pub value: Template,
}

/// The definitions that are refused, as far as each could be read: `None` is what could
/// not. What uses one is not at fault, so it is not refused for it.
#[derive(Debug, Default)]
struct Broken {
    fields: Vec<(Option<Target>, Option<String>)>,
    /// A refused group whose name was read is in the file's groups.
    unnamed_group: bool,
    /// A flag template is refused, so a flag that names one the file lacks may mean it.
    template: bool,
}

#[derive(Debug)]
pub(super) struct Group {
    pub name: Lined<String>,
    /// `None` when the file only names the group.
    pub holds: Option<Lined<Holds>>,
    /// The field that made the group of one of its values (IOF-366).
    pub made_by: Option<Lined<String>>,
}

/// A standing exclusion: its group, and the line and text of its note of why.
#[derive(Debug)]
pub(super) struct Exclusion {
    pub group: Lined<String>,
    pub why: String,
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
    /// The flag template a new flag starts from.
    pub template: Option<Lined<String>>,
    pub state: Option<Lined<Lifecycle>>,
    /// The line that says the flag is disabled.
    pub disabled: Option<usize>,
    /// The line that says the flag is frozen.
    pub frozen: Option<usize>,
    pub limits: Option<Lined<Limits>>,
    pub settings: Vec<Lined<Setting>>,
    pub fields: Vec<FieldValue>,
    /// What plugins attach to it. Those the file leaves out stay as they are (IOF-403).
    pub attachments: Option<Lined<Vec<super::attachments::Attachment>>>,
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
    fn defines(&self, on: Target, name: &str) -> bool {
        let mut fields = self.fields.iter().map(|field| &field.value);
        fields.any(|field| field.on == on && field.name == name)
    }

    /// Whether the file may define the field, in a part that is refused.
    pub(super) fn breaks_field(&self, on: Target, name: &str) -> bool {
        self.broken.fields.iter().any(|(of, named)| {
            of.is_none_or(|of| of == on) && named.as_ref().is_none_or(|named| named == name)
        })
    }

    /// Whether any group may be one the file makes, in a part that is refused.
    pub(super) fn breaks_groups(&self) -> bool {
        self.broken.unnamed_group
    }

    /// Whether any flag template may be one the file makes, in a part that is refused.
    pub(super) fn breaks_templates(&self) -> bool {
        self.broken.template
    }

    /// The flag template of that name the file makes.
    pub(super) fn template(&self, name: &str) -> Option<(&str, &Template)> {
        let mut templates = self.templates.iter();
        let found = templates.find(|template| template.name.value == name)?;
        Some((found.name.value.as_str(), &found.value))
    }

    /// The first line that says what a group holds, a value of a device or a device's
    /// setting. What an import of it changes tells what the project held of them.
    pub(super) fn of_devices(&self) -> Option<usize> {
        let groups = self.groups.iter().filter_map(|group| group.holds.as_ref());
        let devices = self.devices.iter().flat_map(|device| &device.fields);
        let settings = self.flags.iter().flat_map(|flag| &flag.settings);
        groups
            .map(|holds| holds.line)
            .chain(devices.map(|value| value.line))
            .chain(
                settings
                    .filter(|setting| setting.value.scope == "device")
                    .map(|setting| setting.line),
            )
            .min()
    }

    /// Reads the file, or refuses it for the first line that is wrong in itself. What is
    /// wrong later in the file is in `refusals` too, for the caller to weigh against what
    /// it finds: a file is refused for the first of all its errors.
    pub(super) fn read(text: &Text<'_>, refusals: &mut Vec<Refusal>) -> Self {
        let mut reader = Reader { refusals };
        let mut file = Self::default();
        let Some(root) = reader.keep(text.value()) else {
            return file;
        };
        let known = [
            "version",
            "fields",
            "groups",
            "standing_exclusions",
            "templates",
            "templates_required",
            "flags",
            "devices",
        ];
        let before = reader.refusals.len();
        let Some(mut members) = reader.object(root, "the file", &known) else {
            return file;
        };
        if reader.refusals.len() > before {
            // A misspelt or repeated part could define anything.
            file.broken.fields.push((None, None));
            file.broken.unnamed_group = true;
            file.broken.template = true;
        }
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
        match reader.section(&mut members, "fields") {
            Some(fields) => {
                for at in fields {
                    match reader.field(at) {
                        Ok(field) => {
                            let NewField { on, name, .. } = &field.value;
                            if file.defines(*on, name) {
                                // Which of the two is meant is not known.
                                let name = Some(name.clone());
                                file.broken.fields.push((Some(*on), name));
                            }
                            file.fields.push(field);
                        }
                        Err(broken) => file.broken.fields.push(broken),
                    }
                }
            }
            None => file.broken.fields.push((None, None)),
        }
        match reader.section(&mut members, "groups") {
            Some(groups) => {
                for at in groups {
                    let group = reader.group(at);
                    file.broken.unnamed_group |= group
                        .as_ref()
                        .is_none_or(|group| group.name.value.is_empty());
                    file.groups.extend(group);
                }
            }
            None => file.broken.unnamed_group = true,
        }
        let exclusions = reader.section(&mut members, "standing_exclusions");
        file.standing_exclusions = exclusions
            .unwrap_or_default()
            .into_iter()
            .filter_map(|at| reader.exclusion(at))
            .collect();
        match reader.section(&mut members, "templates") {
            Some(templates) => {
                for at in templates {
                    match reader.template(at) {
                        Some(template) => file.templates.push(template),
                        None => file.broken.template = true,
                    }
                }
            }
            None => file.broken.template = true,
        }
        if let Some(at) = members.remove("templates_required") {
            match reader.keep(at.read::<bool>()) {
                Some(true) => file.templates_required = Some(at.line()),
                Some(false) => reader.refuse(
                    at,
                    "\"templates_required\" is only true: an import requires no less, so leave \
                     it out",
                ),
                None => {}
            }
        }
        let flags = reader.section(&mut members, "flags").unwrap_or_default();
        let devices = reader.section(&mut members, "devices").unwrap_or_default();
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
            let given = !name.value.is_empty();
            given.then(|| (name.line, format!("the {what} \"{}\"", name.value)))
        };
        let groups = file.groups.iter();
        reader.each_once(groups.filter_map(|group| named("group", &group.name)));
        let exclusions = file.standing_exclusions.iter();
        reader
            .each_once(exclusions.filter_map(|exclusion| {
                named("standing exclusion of the group", &exclusion.group)
            }));
        let templates = file.templates.iter();
        reader.each_once(templates.filter_map(|template| named("flag template", &template.name)));
        let flags = file.flags.iter();
        reader.each_once(flags.filter_map(|flag| named("flag", &flag.name)));
        let devices = file.devices.iter();
        reader.each_once(devices.filter_map(|device| named("device", &device.id)));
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

    /// The members of an object, refusing any given twice.
    fn members<'a>(&mut self, at: At<'a>) -> Option<Vec<(String, At<'a>)>> {
        let members = at.members(self.refusals);
        self.keep(members)
    }

    /// The members of `what`, refusing any it does not have.
    fn object<'a>(&mut self, at: At<'a>, what: &str, known: &[&str]) -> Option<Members<'a>> {
        let members = self.members(at)?;
        for (name, value) in &members {
            if !known.contains(&name.as_str()) {
                let known = known.join(", ");
                self.refuse(*value, format!("{what} has no \"{name}\": it has {known}"));
            }
        }
        Some(members.into_iter().collect())
    }

    /// The items of one of the file's lists, which may be left out, or `None` when it is
    /// no list.
    fn section<'a>(&mut self, members: &mut Members<'a>, name: &str) -> Option<Vec<At<'a>>> {
        match members.remove(name) {
            Some(at) => self.keep(at.list()),
            None => Some(Vec::new()),
        }
    }

    /// The name or ID in the member `key` of `what`. One that is missing or blank is
    /// refused and read as empty, so that the rest of `what` is still read: an earlier line
    /// of it can be wrong too.
    fn name(
        &mut self,
        at: At<'_>,
        members: &mut Members<'_>,
        what: &str,
        key: &str,
    ) -> Lined<String> {
        let mut value = String::new();
        let Some(given) = members.remove(key) else {
            self.refuse(at, format!("{what} needs \"{key}\""));
            let line = at.line();
            return Lined { line, value };
        };
        if let Some(name) = self.keep(given.read::<String>()) {
            if name.trim().is_empty() {
                self.refuse(given, format!("the \"{key}\" of {what} cannot be empty"));
            } else {
                value = name;
            }
        }
        let line = given.line();
        Lined { line, value }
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

    /// The definition of a field, or what could be read of one that is refused.
    fn field(&mut self, at: At<'_>) -> Result<Lined<NewField>, (Option<Target>, Option<String>)> {
        let Some(value) = self.keep(at.read::<NewField>()) else {
            // The definition has its refusal, so what is wrong with a member says no more.
            let members = at.members(&mut Vec::new()).unwrap_or_default();
            let member = |key: &str| members.iter().find(|(name, _)| name == key);
            return Err((
                member("on").and_then(|(_, at)| at.read().ok()),
                member("name").and_then(|(_, at)| at.read().ok()),
            ));
        };
        let (on, name) = (value.on, value.name.clone());
        let value = match value.checked() {
            Ok(value) => value,
            Err(message) => {
                self.refuse(at, message);
                return Err((Some(on), Some(name)));
            }
        };
        let line = at.line();
        Ok(Lined { line, value })
    }

    fn exclusion(&mut self, at: At<'_>) -> Option<Exclusion> {
        let what = "a standing exclusion";
        let mut members = self.object(at, what, &["group", "why"])?;
        let group = self.name(at, &mut members, what, "group");
        let why = self.name(at, &mut members, what, "why");
        Some(Exclusion {
            group,
            why: why.value.trim().to_owned(),
        })
    }

    fn group(&mut self, at: At<'_>) -> Option<Group> {
        let known = ["name", "devices", "match", "conditions", "any", "made_by"];
        let mut members = self.object(at, "a group", &known)?;
        let name = self.name(at, &mut members, "a group", "name");
        let made_by = members.remove("made_by").and_then(|at| {
            let line = at.line();
            match self.keep(at.read::<String>())? {
                value if value.is_empty() => {
                    self.refuse(at, "the \"made_by\" of a group cannot be empty");
                    None
                }
                value => Some(Lined { line, value }),
            }
        });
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
            return Some(Group {
                name,
                holds,
                made_by,
            });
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
        Some(Group {
            name,
            holds,
            made_by,
        })
    }

    /// A flag template, with its settings as they are stored, or `None` when it is refused.
    fn template(&mut self, at: At<'_>) -> Option<NamedTemplate> {
        let mut members: Map<String, Value> = Map::new();
        let mut name = None;
        for (key, member) in self.members(at)? {
            if key == "name" {
                name = Some(member);
            } else {
                members.insert(key, self.keep(member.read())?);
            }
        }
        let Some(given) = name else {
            self.refuse(at, "a flag template needs \"name\"");
            return None;
        };
        let value = self.keep(given.read::<String>())?;
        if let Err(Error::BadRequest(message)) = super::named("flag template", &value) {
            self.refuse(given, message);
            return None;
        }
        let template = templates::given(members).and_then(|template| {
            template.limits.rows()?;
            Ok(template)
        });
        match template {
            Ok(template) => Some(NamedTemplate {
                name: Lined {
                    line: given.line(),
                    value,
                },
                value: template,
            }),
            Err(error) => {
                let message = match error {
                    Error::BadRequest(message) => message,
                    other => format!("{other:?}"),
                };
                self.refuse(at, message);
                None
            }
        }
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
            self.members(at)?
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
                .map(|at| (at, self.condition(at)))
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

    /// A condition as it is given, a line of text or an object.
    fn condition(&mut self, at: At<'_>) -> Option<Value> {
        if !at.is_object() {
            return self.keep(at.read());
        }
        let mut condition = Map::new();
        for (name, at) in self.members(at)? {
            condition.insert(name, self.keep(at.read())?);
        }
        Some(Value::Object(condition))
    }

    fn flag(&mut self, at: At<'_>) -> Option<Flag> {
        let known = [
            "name",
            "description",
            "template",
            "state",
            "disabled",
            "frozen",
            "limits",
            "settings",
            "fields",
            "attachments",
        ];
        let mut members = self.object(at, "a flag", &known)?;
        let name = self.name(at, &mut members, "a flag", "name");
        let mut flag = Flag {
            name,
            description: None,
            template: None,
            state: None,
            disabled: None,
            frozen: None,
            limits: None,
            settings: Vec::new(),
            fields: Vec::new(),
            attachments: None,
        };
        for (key, at) in members {
            let line = at.line();
            match key.as_str() {
                "description" => {
                    flag.description = self.keep(at.read()).map(|value| Lined { line, value });
                }
                "template" => match self.keep(at.read::<String>()) {
                    Some(value) if value.trim().is_empty() => {
                        self.refuse(at, "the \"template\" of a flag cannot be empty");
                    }
                    Some(value) => flag.template = Some(Lined { line, value }),
                    None => {}
                },
                "state" => flag.state = self.keep(at.read()).map(|value| Lined { line, value }),
                "disabled" => match self.keep(at.read()) {
                    Some(true) => flag.disabled = Some(line),
                    Some(false) => self.refuse(
                        at,
                        "\"disabled\" is only true: an import enables no flag, so leave it out",
                    ),
                    None => {}
                },
                "frozen" => match self.keep(at.read()) {
                    Some(true) => flag.frozen = Some(line),
                    Some(false) => self.refuse(
                        at,
                        "\"frozen\" is only true: an import unfreezes no flag, so leave it out",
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
                "attachments" => {
                    let Some(value) = self.keep(at.read::<Vec<super::attachments::Attachment>>())
                    else {
                        continue;
                    };
                    match super::attachments::distinct(&value) {
                        Err(Error::BadRequest(message)) => self.refuse(at, message),
                        _ => flag.attachments = Some(Lined { line, value }),
                    }
                }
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
            let targets = members.remove(key).and_then(|at| self.members(at));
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
        let id = self.name(at, &mut members, "a device", "id");
        let fields = members.remove("fields");
        let fields = fields.map(|at| self.values(at)).unwrap_or_default();
        Some(Device { id, fields })
    }

    fn values(&mut self, at: At<'_>) -> Vec<FieldValue> {
        let mut values = Vec::new();
        for (name, at) in self.members(at).unwrap_or_default() {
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
