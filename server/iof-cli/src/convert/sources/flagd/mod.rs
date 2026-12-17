//! The OpenFeature flagd source: flagd's flag definition file, read as flagd evaluates it
//! (IOF-378 to IOF-384). flagd serves no definitions over an API, so the file is the only
//! input. docs/migrate-from-flagd.md says what it carries and what it can't.
//!
//! A flag's `targeting` is JsonLogic that answers a variant's name. Its `if` branches are
//! first-match rules, so each branch becomes a rule in order, a branch inside a branch
//! adding its condition to its parent's. A device no branch takes, or one a branch answers
//! `null` for, gets the `defaultVariant`.

use std::collections::BTreeMap;

use clap::{Arg, Command};
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::Error;
use crate::convert::model::{Condition, Flag, Holdings, Kind, Note, Rule, Selects, Serve, Test};
use crate::convert::{Given, Reading, Source};

pub(super) static SOURCE: &dyn Source = &Flagd;

struct Flagd;

/// The context property OpenFeature sets to the device's identity.
const TARGETING_KEY: &str = "targetingKey";

/// The condition field every device reports.
const FIRMWARE_VERSION: &str = "firmware.version";

/// How deep `$ref`s may refer to each other before the file is taken as a loop.
const MAX_REF_DEPTH: usize = 8;

impl Source for Flagd {
    fn name(&self) -> &'static str {
        "flagd"
    }

    fn command(&self) -> Command {
        Command::new("flagd")
            .about("Convert the flags of an OpenFeature flagd flag definition file")
            .after_help(
                "Example:\n  iof convert flagd flags.flagd.json --firmware-property appVersion > \
                 fleet.json\n\n\
                 docs/migrate-from-flagd.md in IoF's repository says what it carries.",
            )
            .arg(
                Arg::new("file")
                    .value_name("FILE")
                    .required(true)
                    .help("flagd's flag definition file, as JSON, or - to read standard input"),
            )
            .arg(
                Arg::new("firmware-property")
                    .long("firmware-property")
                    .value_name("NAME")
                    .help(
                        "The evaluation context property that holds the device's firmware \
                         version, which becomes firmware.version, which every device reports",
                    ),
            )
    }

    fn read<'a>(&'a self, given: &'a Given) -> Reading<'a> {
        Box::pin(async move {
            let text = given.read_file("file")?;
            read(&text, given.text("firmware-property"))
        })
    }
}

/// A flag definition file.
#[derive(Deserialize)]
struct File {
    flags: BTreeMap<String, FileFlag>,
    #[serde(default, rename = "$evaluators")]
    evaluators: Map<String, Value>,
}

/// A flag as the file gives it.
#[derive(Deserialize)]
struct FileFlag {
    state: String,
    variants: Map<String, Value>,
    #[serde(default, rename = "defaultVariant")]
    default_variant: Option<String>,
    #[serde(default)]
    targeting: Option<Value>,
    #[serde(default)]
    metadata: Map<String, Value>,
}

/// What the file holds, read with `firmware` as the property that holds firmware versions.
fn read(text: &str, firmware: Option<&str>) -> Result<Holdings, Error> {
    let file: File = serde_json::from_str(text).map_err(|error| {
        Error::CannotRun(format!(
            "the file is not a flagd flag definition file: {error}"
        ))
    })?;
    let mut holdings = Holdings::default();
    for (name, given) in &file.flags {
        let mut reader = Reader {
            name,
            variants: &given.variants,
            default: None,
            firmware,
            rules: Vec::new(),
            warnings: Vec::new(),
        };
        let flag = reader.flag(given, &file.evaluators)?;
        holdings.warnings.append(&mut reader.warnings);
        holdings.flags.push(flag);
    }
    Ok(holdings)
}

/// Reads one flag.
struct Reader<'a> {
    name: &'a str,
    variants: &'a Map<String, Value>,
    /// What the `defaultVariant` gives, or `None` for the firmware's own default.
    default: Option<Serve>,
    /// The context property that holds the firmware version.
    firmware: Option<&'a str>,
    rules: Vec<Rule>,
    warnings: Vec<Note>,
}

/// Where a variant expression ends for the devices that reach it.
enum End {
    /// A variant, on, off or a share.
    Serve(Serve),
    /// `null`: the `defaultVariant`.
    Default,
    /// Something IoF has no equal for, and what it serves as far as it can be told.
    NoEqual(String, Serve),
}

impl Reader<'_> {
    fn flag(&mut self, given: &FileFlag, evaluators: &Map<String, Value>) -> Result<Flag, Error> {
        let description = given
            .metadata
            .get("description")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let mut flag = Flag {
            name: self.name.to_owned(),
            description,
            kind: Kind::OnOff,
            rules: Vec::new(),
            default: None,
            devices: Vec::new(),
        };
        if given.variants.is_empty() {
            return Err(self.mistake("has no variants"));
        }
        if let Some(other) = given.variants.values().find(|value| !value.is_boolean()) {
            flag.kind = Kind::Other(format!("its variants are {}", kind_of(other)));
            return Ok(flag);
        }
        match given.state.as_str() {
            "ENABLED" => {}
            "DISABLED" => {
                flag.default = Some(Serve::Off);
                return Ok(flag);
            }
            other => {
                return Err(self.mistake(&format!(
                    "has the state \"{other}\": it is ENABLED or DISABLED"
                )));
            }
        }
        if let Some(variant) = &given.default_variant {
            self.default = Some(self.variant(variant).ok_or_else(|| {
                self.mistake(&format!(
                    "has the defaultVariant \"{variant}\", which is not one of its variants"
                ))
            })?);
        }
        flag.default = self.default;
        if let Some(targeting) = &given.targeting {
            let targeting = self.expand(targeting, evaluators, 0)?;
            if let Some(end) = self.walk(&targeting, None, "targeting")? {
                flag.default = match end {
                    End::Serve(serve) => Some(serve),
                    End::Default => self.default,
                    End::NoEqual(detail, serves) => {
                        // It decides for every device, so nothing after it is reached.
                        self.rules.push(Rule {
                            name: "targeting".to_owned(),
                            selects: Selects::NoEqual(detail),
                            serves,
                        });
                        None
                    }
                };
            }
        }
        // A last rule that serves off, as a device no rule selects gets, decides nothing; in
        // IoF, where a device in two groups that disagree gets off, it would turn off what
        // the rules before it turn on.
        if matches!(flag.default, None | Some(Serve::Off)) {
            while self
                .rules
                .last()
                .is_some_and(|rule| rule.serves == Serve::Off)
            {
                self.rules.pop();
            }
        }
        flag.rules = std::mem::take(&mut self.rules);
        Ok(flag)
    }

    fn mistake(&self, what: &str) -> Error {
        Error::CannotRun(format!("the flag \"{}\" {what}", self.name))
    }

    /// What the variant named `key` gives, if the flag has it.
    fn variant(&self, key: &str) -> Option<Serve> {
        match self.variants.get(key)? {
            Value::Bool(true) => Some(Serve::On),
            _ => Some(Serve::Off),
        }
    }

    /// `expression` with each `{"$ref": name}` replaced by the shared evaluator it names.
    fn expand(
        &self,
        expression: &Value,
        evaluators: &Map<String, Value>,
        depth: usize,
    ) -> Result<Value, Error> {
        Ok(match expression {
            Value::Object(object) => {
                if let (1, Some(Value::String(reference))) = (object.len(), object.get("$ref")) {
                    if depth >= MAX_REF_DEPTH {
                        return Err(self.mistake("has evaluators that refer to each other in a loop"));
                    }
                    let evaluator = evaluators.get(reference).ok_or_else(|| {
                        self.mistake(&format!(
                            "refers to the evaluator \"{reference}\", which the file's \
                             $evaluators lack"
                        ))
                    })?;
                    return self.expand(evaluator, evaluators, depth + 1);
                }
                Value::Object(
                    object
                        .iter()
                        .map(|(key, value)| {
                            Ok((key.clone(), self.expand(value, evaluators, depth)?))
                        })
                        .collect::<Result<_, Error>>()?,
                )
            }
            Value::Array(items) => Value::Array(
                items
                    .iter()
                    .map(|item| self.expand(item, evaluators, depth))
                    .collect::<Result<_, _>>()?,
            ),
            other => other.clone(),
        })
    }

    /// Adds the rules for the devices `guard` selects, every device for `None`, for which
    /// `expression` answers the variant. Where it ends for every device, it answers that end
    /// instead of a rule, as what a device no rule selects gets.
    fn walk(
        &mut self,
        expression: &Value,
        guard: Option<Select>,
        name: &str,
    ) -> Result<Option<End>, Error> {
        if let Some(arguments) = operation(expression, &["if", "?:"]) {
            let arguments = list(arguments);
            let pairs = arguments.len() / 2;
            for branch in 0..pairs {
                let condition = self.select(&arguments[branch * 2]);
                let selects = match &guard {
                    None => condition,
                    Some(guard) => all(vec![guard.clone(), condition]),
                };
                let branch_name = within(name, &format!("branch {}", branch + 1));
                // A guarded walk ends in rules, so it answers no end.
                self.walk(&arguments[branch * 2 + 1], Some(selects), &branch_name)?;
            }
            let otherwise = if arguments.len() % 2 == 1 {
                arguments[arguments.len() - 1].clone()
            } else {
                Value::Null
            };
            let otherwise_name = if pairs == 0 {
                name.to_owned()
            } else {
                within(name, "else")
            };
            return self.walk(&otherwise, guard, &otherwise_name);
        }
        let end = self.end(expression);
        let Some(guard) = guard else {
            return Ok(Some(end));
        };
        let (selects, serves) = match end {
            End::Serve(serves) => (guard.selects(), serves),
            End::Default => (guard.selects(), self.default.unwrap_or(Serve::Off)),
            End::NoEqual(detail, serves) => (Selects::NoEqual(detail), serves),
        };
        self.rules.push(Rule {
            name: name.to_owned(),
            selects,
            serves,
        });
        Ok(None)
    }

    /// What a variant expression that is not an `if` gives.
    fn end(&mut self, expression: &Value) -> End {
        match expression {
            Value::Null => End::Default,
            Value::Object(object) if object.is_empty() => End::Default,
            Value::String(_) | Value::Bool(_) => {
                let key = variant_key(expression).expect("a string or a boolean");
                match self.variant(&key) {
                    Some(serve) => End::Serve(serve),
                    None => End::NoEqual(
                        format!("the variant \"{key}\", which the flag lacks"),
                        Serve::Off,
                    ),
                }
            }
            _ => match operation(expression, &["fractional"]) {
                Some(arguments) => self.fractional(arguments),
                None => End::NoEqual(
                    format!("a variant chosen by {}", shown(expression)),
                    Serve::Off,
                ),
            },
        }
    }

    /// A `fractional`: a percentage when its buckets name two variants at most.
    fn fractional(&mut self, arguments: &Value) -> End {
        let arguments = list(arguments);
        // A first argument that is not a bucket is the bucketing expression, which IoF
        // replaces with its own hash.
        let buckets = match arguments.first() {
            Some(Value::Array(_)) => &arguments[..],
            Some(_) => &arguments[1..],
            None => &[][..],
        };
        let mut variants: Vec<String> = Vec::new();
        let (mut on, mut total) = (0u64, 0u64);
        for bucket in buckets {
            let Some(bucket) = bucket.as_array().filter(|bucket| matches!(bucket.len(), 1 | 2))
            else {
                return End::NoEqual(
                    format!("a fractional bucket {}", shown(bucket)),
                    Serve::Off,
                );
            };
            let Some(key) = variant_key(&bucket[0]) else {
                return End::NoEqual(
                    format!("a fractional bucket whose variant is chosen by {}", shown(&bucket[0])),
                    Serve::Off,
                );
            };
            let weight = match bucket.get(1) {
                None => 1,
                Some(weight) => match weight.as_u64() {
                    Some(weight) => weight,
                    None => {
                        return End::NoEqual(
                            format!("a fractional weight of {}", shown(weight)),
                            Serve::Off,
                        );
                    }
                },
            };
            let Some(serve) = self.variant(&key) else {
                return End::NoEqual(
                    format!("the variant \"{key}\", which the flag lacks"),
                    Serve::Off,
                );
            };
            if !variants.contains(&key) {
                variants.push(key);
            }
            total += weight;
            if serve == Serve::On {
                on += weight;
            }
        }
        if total == 0 {
            return End::NoEqual("a fractional with no weight".to_owned(), Serve::Off);
        }
        let share = u8::try_from(on * 100 / total).expect("a share is at most 100");
        if variants.len() > 2 {
            return End::NoEqual(
                format!(
                    "a fractional over {} variants: {}",
                    variants.len(),
                    variants.join(", ")
                ),
                Serve::Percent(share),
            );
        }
        if on * 100 % total != 0 {
            self.warnings.push(Note {
                flag: Some(self.name.to_owned()),
                detail: format!(
                    "a fractional turns it on for {on} of {total} parts, which is written as \
                     {share}%, as IoF takes whole percentages"
                ),
            });
        }
        End::Serve(Serve::Percent(share))
    }

    /// The devices a JsonLogic condition selects.
    fn select(&self, condition: &Value) -> Select {
        let Some((operator, arguments)) = single(condition) else {
            return Select::NoEqual(format!("the condition {}", shown(condition)));
        };
        let arguments = list(arguments);
        match operator {
            "and" => all(arguments.iter().map(|part| self.select(part)).collect()),
            "or" => any(arguments.iter().map(|part| self.select(part)).collect()),
            "!" => match &arguments[..] {
                [inner] => negate(self.select(inner)),
                _ => Select::NoEqual(format!("the condition {}", shown(condition))),
            },
            "==" | "===" => self.compare(&arguments, false),
            "!=" | "!==" => self.compare(&arguments, true),
            "in" => self.within_list(&arguments),
            "starts_with" => self.starts_with(&arguments),
            "sem_ver" => self.version(&arguments),
            other => Select::NoEqual(format!("the JsonLogic operator \"{other}\"")),
        }
    }

    /// `==` or, `negated`, `!=`, of a property and a value.
    fn compare(&self, arguments: &[Value], negated: bool) -> Select {
        let (property, value) = match arguments {
            [left, right] => match (self.property(left), self.property(right)) {
                (Some(property), None) => (property, right),
                (None, Some(property)) => (property, left),
                _ => {
                    return Select::NoEqual(
                        "a comparison that is not of a property with a value".to_owned(),
                    );
                }
            },
            _ => return Select::NoEqual("a comparison that is not of two operands".to_owned()),
        };
        let property = match property {
            Ok(property) => property,
            Err(detail) => return Select::NoEqual(detail),
        };
        let Some(value) = scalar(value) else {
            return Select::NoEqual(format!("a comparison with {}", shown(value)));
        };
        match property {
            Property::Device if negated => {
                Select::NoEqual(format!("a test that {TARGETING_KEY} is not one value"))
            }
            Property::Device => Select::Devices(vec![value]),
            Property::Field(field) => {
                let test = if negated {
                    Test::NotEquals(value)
                } else {
                    Test::Equals(value)
                };
                Select::one(Condition { field, test })
            }
        }
    }

    /// `in`, of a property and a list of values. `in` on text tests for a part of it.
    fn within_list(&self, arguments: &[Value]) -> Select {
        let [property, Value::Array(values)] = arguments else {
            return Select::NoEqual("\"in\" on text, which tests for a part of it".to_owned());
        };
        let property = match self.property(property) {
            Some(Ok(property)) => property,
            Some(Err(detail)) => return Select::NoEqual(detail),
            None => {
                return Select::NoEqual("\"in\" that is not of a property".to_owned());
            }
        };
        let mut texts = Vec::new();
        for value in values {
            match scalar(value) {
                Some(text) => texts.push(text),
                None => return Select::NoEqual(format!("a list holding {}", shown(value))),
            }
        }
        match property {
            Property::Device => Select::Devices(texts),
            Property::Field(field) => Select::one(Condition {
                field,
                test: Test::In(texts),
            }),
        }
    }

    /// `starts_with`, of a property and a text, which compares case as IoF does.
    fn starts_with(&self, arguments: &[Value]) -> Select {
        let not_fitting = || {
            Select::NoEqual("starts_with that is not of a property and a text".to_owned())
        };
        let [property, Value::String(prefix)] = arguments else {
            return not_fitting();
        };
        match self.property(property) {
            Some(Ok(Property::Field(field))) => Select::one(Condition {
                field,
                test: Test::StartsWith(vec![prefix.clone()]),
            }),
            Some(Ok(Property::Device)) => {
                Select::NoEqual(format!("starts_with on {TARGETING_KEY}"))
            }
            Some(Err(detail)) => Select::NoEqual(detail),
            None => not_fitting(),
        }
    }

    /// `sem_ver`: a property, an operator and a version.
    fn version(&self, arguments: &[Value]) -> Select {
        let [property, Value::String(operator), Value::String(version)] = arguments else {
            return Select::NoEqual(
                "sem_ver that is not of a property, an operator and a version".to_owned(),
            );
        };
        let field = match self.property(property) {
            Some(Ok(Property::Field(field))) => field,
            Some(Ok(Property::Device)) => {
                return Select::NoEqual(format!("sem_ver on {TARGETING_KEY}"));
            }
            Some(Err(detail)) => return Select::NoEqual(detail),
            None => return Select::NoEqual("sem_ver that is not of a property".to_owned()),
        };
        let Some(version) = Version::parse(version) else {
            return Select::NoEqual(format!("the version \"{version}\", which is not semantic"));
        };
        let condition = |test| Condition {
            field: field.clone(),
            test,
        };
        let (any, tests) = match operator.as_str() {
            "=" => (false, vec![Test::Range(version.text(), version.text())]),
            "!=" => (
                true,
                vec![Test::Below(version.text()), Test::AtLeast(version.next())],
            ),
            ">" => (false, vec![Test::AtLeast(version.next())]),
            ">=" => (false, vec![Test::AtLeast(version.text())]),
            "<" => (false, vec![Test::Below(version.text())]),
            "<=" => (false, vec![Test::Below(version.next())]),
            // As flagd evaluates them: the same major version, or major and minor.
            "^" => (
                false,
                vec![
                    Test::AtLeast(format!("{}.0.0-0", version.major)),
                    Test::Below(format!("{}.0.0-0", version.major + 1)),
                ],
            ),
            "~" => (
                false,
                vec![
                    Test::AtLeast(format!("{}.{}.0-0", version.major, version.minor)),
                    Test::Below(format!("{}.{}.0-0", version.major, version.minor + 1)),
                ],
            ),
            other => return Select::NoEqual(format!("the sem_ver operator \"{other}\"")),
        };
        Select::Tests {
            any,
            conditions: tests.into_iter().map(condition).collect(),
        }
    }

    /// The property a `var` names, `None` when `value` is no `var`, or why IoF has no equal
    /// for it.
    fn property(&self, value: &Value) -> Option<Result<Property, String>> {
        let arguments = operation(value, &["var"])?;
        let name = match arguments {
            Value::String(name) => name,
            Value::Array(items) => match &items[..] {
                [Value::String(name)] => name,
                [Value::String(name), _] => {
                    return Some(Err(format!(
                        "the property \"{name}\" with a value for when it is missing"
                    )));
                }
                _ => return Some(Err(format!("the property {}", shown(value)))),
            },
            _ => return Some(Err(format!("the property {}", shown(value)))),
        };
        Some(Ok(if name == TARGETING_KEY {
            Property::Device
        } else if Some(name.as_str()) == self.firmware {
            Property::Field(FIRMWARE_VERSION.to_owned())
        } else {
            Property::Field(name.clone())
        }))
    }
}

/// What a `var` names.
enum Property {
    /// The device's ID.
    Device,
    /// Any other property, as a field.
    Field(String),
}

/// The devices a condition selects, while the conditions are combined.
#[derive(Clone, Debug)]
enum Select {
    /// All the conditions, or with `any` one of them. One condition is either.
    Tests {
        any: bool,
        conditions: Vec<Condition>,
    },
    Devices(Vec<String>),
    NoEqual(String),
}

impl Select {
    fn one(condition: Condition) -> Self {
        Select::Tests {
            any: false,
            conditions: vec![condition],
        }
    }

    fn selects(self) -> Selects {
        match self {
            Select::Tests { any, conditions } => Selects::Conditions {
                any: any && conditions.len() > 1,
                conditions,
            },
            Select::Devices(devices) => Selects::Devices(devices),
            Select::NoEqual(detail) => Selects::NoEqual(detail),
        }
    }
}

/// The devices every part selects. IoF's group holds all of its conditions or any of them,
/// so an `or` of several inside an `and` has no equal.
fn all(parts: Vec<Select>) -> Select {
    combine(parts, false)
}

/// The devices any part selects.
fn any(parts: Vec<Select>) -> Select {
    combine(parts, true)
}

fn combine(parts: Vec<Select>, any: bool) -> Select {
    let (word, other) = if any { ("or", "and") } else { ("and", "or") };
    let mut conditions = Vec::new();
    let mut devices: Option<Vec<String>> = None;
    for part in parts {
        match part {
            Select::NoEqual(detail) => return Select::NoEqual(detail),
            Select::Devices(ids) => match (&mut devices, any) {
                (Some(known), true) => known.extend(ids),
                (None, _) => devices = Some(ids),
                (Some(_), false) => {
                    return Select::NoEqual(format!(
                        "an and of tests of {TARGETING_KEY}"
                    ));
                }
            },
            Select::Tests {
                any: inner,
                conditions: more,
            } => {
                if inner != any && more.len() > 1 {
                    return Select::NoEqual(format!("an \"{other}\" inside an \"{word}\""));
                }
                conditions.extend(more);
            }
        }
    }
    match (devices, conditions.is_empty()) {
        (Some(devices), true) => Select::Devices(devices),
        (Some(_), false) => Select::NoEqual(format!(
            "an \"{word}\" of {TARGETING_KEY} with another property"
        )),
        (None, true) => Select::NoEqual(format!("an empty \"{word}\"")),
        (None, false) => Select::Tests { any, conditions },
    }
}

/// The devices a condition does not select, where IoF has a test for that.
fn negate(select: Select) -> Select {
    match select {
        Select::Tests { conditions, .. } if conditions.len() == 1 => {
            let Condition { field, test } = conditions.into_iter().next().expect("one");
            let test = match test {
                Test::Equals(value) => Test::NotEquals(value),
                Test::NotEquals(value) => Test::Equals(value),
                Test::In(values) => Test::NotIn(values),
                Test::NotIn(values) => Test::In(values),
                Test::StartsWith(_) => {
                    return Select::NoEqual("\"!\" of a starts_with".to_owned());
                }
                _ => return Select::NoEqual("\"!\" of a sem_ver".to_owned()),
            };
            Select::one(Condition { field, test })
        }
        Select::NoEqual(detail) => Select::NoEqual(detail),
        Select::Devices(_) => Select::NoEqual(format!("\"!\" of a test of {TARGETING_KEY}")),
        Select::Tests { .. } => Select::NoEqual("\"!\" of an \"and\" or an \"or\"".to_owned()),
    }
}

/// A semantic version as flagd reads it: a leading `v` dropped, a missing minor or patch
/// taken as 0, and build data ignored.
struct Version {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Option<String>,
}

impl Version {
    fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let text = text.strip_prefix(['v', 'V']).unwrap_or(text);
        let text = text.split_once('+').map_or(text, |(version, _)| version);
        let (core, pre) = text
            .split_once('-')
            .map_or((text, None), |(core, pre)| (core, Some(pre.to_owned())));
        let mut numbers = core.split('.').map(|part| {
            (!part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
                .then(|| part.parse::<u64>().ok())
                .flatten()
        });
        let major = numbers.next()??;
        let minor = numbers.next().unwrap_or(Some(0))?;
        let patch = numbers.next().unwrap_or(Some(0))?;
        if numbers.next().is_some() {
            return None;
        }
        Some(Self {
            major,
            minor,
            patch,
            pre,
        })
    }

    fn text(&self) -> String {
        let core = format!("{}.{}.{}", self.major, self.minor, self.patch);
        match &self.pre {
            Some(pre) => format!("{core}-{pre}"),
            None => core,
        }
    }

    /// The lowest version above this one, so that "above" is "at least" it. Above a release
    /// comes the next patch's lowest pre-release; above a pre-release, the same with `.0`.
    fn next(&self) -> String {
        match &self.pre {
            Some(pre) => format!("{}.{}.{}-{pre}.0", self.major, self.minor, self.patch),
            None => format!("{}.{}.{}-0", self.major, self.minor, self.patch + 1),
        }
    }
}

/// The arguments of `expression` when it is one of `operators`.
fn operation<'v>(expression: &'v Value, operators: &[&str]) -> Option<&'v Value> {
    let (operator, arguments) = single(expression)?;
    operators.contains(&operator).then_some(arguments)
}

/// The operator and arguments of a JsonLogic operation: an object of one member.
fn single(expression: &Value) -> Option<(&str, &Value)> {
    let object = expression.as_object()?;
    if object.len() != 1 {
        return None;
    }
    object.iter().next().map(|(key, value)| (key.as_str(), value))
}

/// JsonLogic's arguments: an array, or one argument on its own.
fn list(arguments: &Value) -> Vec<Value> {
    match arguments {
        Value::Array(items) => items.clone(),
        other => vec![other.clone()],
    }
}

/// The variant a result names: a string, or a boolean as `"true"` or `"false"`.
fn variant_key(value: &Value) -> Option<String> {
    match value {
        Value::String(key) => Some(key.clone()),
        Value::Bool(value) => Some(value.to_string()),
        _ => None,
    }
}

/// A value compared with a property, as text.
fn scalar(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(value) => Some(value.to_string()),
        _ => None,
    }
}

/// What kind of value a variant is, for the report.
fn kind_of(value: &Value) -> &'static str {
    match value {
        Value::String(_) => "strings",
        Value::Number(_) => "numbers",
        Value::Object(_) => "objects",
        Value::Array(_) => "arrays",
        Value::Null => "null",
        Value::Bool(_) => "booleans",
    }
}

/// An expression for the report, cut short when long.
fn shown(value: &Value) -> String {
    const MOST: usize = 60;
    let text = value.to_string();
    if text.chars().count() <= MOST {
        text
    } else {
        format!("{}...", text.chars().take(MOST).collect::<String>())
    }
}

/// The name of a part of the expression `parent` names.
fn within(parent: &str, part: &str) -> String {
    if parent == "targeting" {
        part.to_owned()
    } else {
        format!("{parent} > {part}")
    }
}

#[cfg(test)]
mod tests;
