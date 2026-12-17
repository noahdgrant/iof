//! Flagsmith: one environment's environment document, from a file or from its API, with the
//! identity overrides the document may lack read from the Admin API (IOF-378, IOF-384).
//! docs/migrate-from-flagsmith.md says what it carries.
//!
//! A feature's `enabled` is the flag; a feature that holds a value anywhere is left out, as
//! firmware may read the value. A segment override is a rule, in the segments' priority,
//! lowest number first, which Flagsmith applies first-match; an identity override is a
//! device's own state, which Flagsmith applies before every segment.

use std::collections::BTreeMap;

use clap::{Arg, ArgAction, ArgGroup, Command};
use serde::Deserialize;
use serde_json::Value;

use crate::Error;
use crate::convert::model::{
    Condition, DeviceState, Flag, Holdings, Kind, Note, Rule, Selects, Serve, Test,
};
use crate::convert::{Credential, Given, Reading, Secret, Source};

pub(super) static SOURCE: &dyn Source = &Flagsmith;

/// The environment's server-side key, which reads its environment document.
const ENVIRONMENT_KEY: Credential = Credential {
    option: "environment-key-file",
    variable: "FLAGSMITH_ENVIRONMENT_KEY",
    what: "Flagsmith server-side environment key",
};

/// An Admin API key of the organisation, which reads the identity overrides.
const API_KEY: Credential = Credential {
    option: "api-key-file",
    variable: "FLAGSMITH_API_KEY",
    what: "Flagsmith Admin API key",
};

/// The property of the evaluation context that holds the identity's identifier: here, the
/// device's ID.
const IDENTIFIER: &str = "$.identity.identifier";

/// What a value that compares as a semantic version ends with.
const SEMVER: &str = ":semver";

struct Flagsmith;

impl Source for Flagsmith {
    fn name(&self) -> &'static str {
        "flagsmith"
    }

    fn command(&self) -> Command {
        Command::new("flagsmith")
            .about(
                "Convert one Flagsmith environment's environment document, from a file or its API",
            )
            .after_help(
                "Example:\n  iof convert flagsmith environment.json --identity-overrides-in-file \
                 > fleet.json\n  FLAGSMITH_ENVIRONMENT_KEY=ser.... FLAGSMITH_API_KEY=... \
                 iof convert flagsmith --url https://api.flagsmith.com > fleet.json\n\n\
                 docs/migrate-from-flagsmith.md in IoF's repository says what it carries.",
            )
            .arg(Arg::new("file").value_name("FILE").help(
                "The environment document, as `flagsmith environment document` prints \
                         it, or - to read standard input",
            ))
            .arg(Arg::new("url").long("url").value_name("URL").help(
                "Read from the API of the Flagsmith at this URL, such as \
                         https://api.flagsmith.com, not a file",
            ))
            .group(ArgGroup::new("from").args(["file", "url"]).required(true))
            .arg(
                Arg::new("identity-overrides-in-file")
                    .long("identity-overrides-in-file")
                    .action(ArgAction::SetTrue)
                    .conflicts_with("url")
                    .help(
                        "Say that the file holds every identity override: the environment's \
                         \"Use identity overrides in local evaluation\" is on. Without it a \
                         file is refused, as an override missing from it could turn a flag \
                         on that it turned off",
                    ),
            )
            .arg(
                Arg::new("firmware-version-field")
                    .long("firmware-version-field")
                    .value_name("NAME")
                    .help(
                        "The trait that holds the device's firmware version, such as \
                         firmware_version, written as IoF's firmware.version",
                    ),
            )
            .arg(ENVIRONMENT_KEY.arg().requires("url"))
            .arg(API_KEY.arg().requires("url"))
    }

    fn read<'a>(&'a self, given: &'a Given) -> Reading<'a> {
        Box::pin(async move {
            let firmware = given.text("firmware-version-field");
            let document = match given.text("url") {
                Some(url) => from_api(given, url).await?,
                None => {
                    let document = parse(&given.read_file("file")?)?;
                    if !document.use_identity_overrides_in_local_eval
                        && !given.matches.get_flag("identity-overrides-in-file")
                    {
                        return Err(Error::CannotRun(
                            "the file does not say it holds the identity overrides, and one \
                             missing could turn a flag on that it turned off: turn on \"Use \
                             identity overrides in local evaluation\" for the environment and \
                             export it again, read the API with --url, or pass \
                             --identity-overrides-in-file if it holds them all"
                                .to_owned(),
                        ));
                    }
                    document
                }
            };
            Ok(holdings(&document, firmware))
        })
    }
}

/// The environment document, with its identity overrides from the Admin API when it does
/// not hold them.
async fn from_api(given: &Given, url: &str) -> Result<Document, Error> {
    let environment_key = given.credential(&ENVIRONMENT_KEY)?;
    let document = given
        .api(url)?
        .secret_header("x-environment-key", &environment_key)?
        .get("api/v1/environment-document/")
        .await?;
    let mut document: Document = serde_json::from_value(document).map_err(|error| {
        Error::CannotRun(format!(
            "the environment document Flagsmith answered is not one: {error}"
        ))
    })?;
    if document.use_identity_overrides_in_local_eval {
        return Ok(document);
    }
    let api_key = given.credential(&API_KEY)?;
    let admin = given.api(url)?.secret_header(
        "authorization",
        &Secret::new(format!("Api-Key {}", api_key.expose())),
    )?;
    let mut overrides: BTreeMap<String, Vec<FeatureState>> = BTreeMap::new();
    for state in &document.feature_states {
        let feature = &state.feature;
        let path = format!(
            "api/v1/environments/{}/edge-identity-overrides?feature={}",
            document.api_key, feature.id
        );
        let answer = admin.find(&path).await?.ok_or_else(|| {
            Error::CannotRun(
                "Flagsmith has no identity overrides route for the environment, which only \
                 an Edge project has: turn on \"Use identity overrides in local evaluation\" \
                 for the environment, so its document holds them"
                    .to_owned(),
            )
        })?;
        let answer: EdgeOverrides = serde_json::from_value(answer).map_err(|error| {
            Error::CannotRun(format!(
                "the identity overrides Flagsmith answered for \"{}\" are not a list: {error}",
                feature.name
            ))
        })?;
        for item in answer.results {
            overrides
                .entry(item.identifier)
                .or_default()
                .push(FeatureState {
                    feature: feature.clone(),
                    enabled: item.feature_state.enabled,
                    feature_state_value: item.feature_state.feature_state_value,
                    feature_segment: None,
                    multivariate_feature_state_values: item
                        .feature_state
                        .multivariate_feature_state_values,
                });
        }
    }
    // The Admin API holds every override, those the document has among them.
    document.identity_overrides = overrides
        .into_iter()
        .map(|(identifier, identity_features)| Identity {
            identifier,
            identity_features,
        })
        .collect();
    Ok(document)
}

fn parse(text: &str) -> Result<Document, Error> {
    serde_json::from_str(text).map_err(|error| {
        Error::CannotRun(format!(
            "the file is not Flagsmith's environment document: {error}"
        ))
    })
}

/// Flagsmith's environment document, of the members read here. Flagsmith adds members over
/// time, so one this does not know is passed over.
#[derive(Deserialize)]
struct Document {
    api_key: String,
    /// Whether `identity_overrides` holds every identity override.
    #[serde(default)]
    use_identity_overrides_in_local_eval: bool,
    #[serde(default)]
    feature_states: Vec<FeatureState>,
    #[serde(default)]
    identity_overrides: Vec<Identity>,
    project: Project,
}

#[derive(Deserialize)]
struct Project {
    #[serde(default)]
    segments: Vec<Segment>,
}

#[derive(Deserialize)]
struct Segment {
    name: String,
    #[serde(default)]
    rules: Vec<SegmentRule>,
    #[serde(default)]
    feature_states: Vec<FeatureState>,
}

#[derive(Deserialize)]
struct SegmentRule {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    rules: Vec<SegmentRule>,
    #[serde(default)]
    conditions: Vec<SegmentCondition>,
}

#[derive(Deserialize)]
struct SegmentCondition {
    operator: String,
    #[serde(default, alias = "property")]
    property_: Option<String>,
    #[serde(default)]
    value: Option<Value>,
}

#[derive(Deserialize, Clone)]
struct FeatureState {
    feature: Feature,
    enabled: bool,
    #[serde(default)]
    feature_state_value: Option<Value>,
    #[serde(default)]
    feature_segment: Option<FeatureSegment>,
    #[serde(default)]
    multivariate_feature_state_values: Vec<Value>,
}

#[derive(Deserialize, Clone)]
struct Feature {
    id: u64,
    name: String,
}

#[derive(Deserialize, Clone)]
struct FeatureSegment {
    #[serde(default)]
    priority: Option<i64>,
}

#[derive(Deserialize)]
struct Identity {
    identifier: String,
    #[serde(default)]
    identity_features: Vec<FeatureState>,
}

/// What the Admin API answers for a feature's identity overrides.
#[derive(Deserialize)]
struct EdgeOverrides {
    results: Vec<EdgeOverride>,
}

#[derive(Deserialize)]
struct EdgeOverride {
    identifier: String,
    feature_state: EdgeFeatureState,
}

#[derive(Deserialize)]
struct EdgeFeatureState {
    enabled: bool,
    #[serde(default)]
    feature_state_value: Option<Value>,
    #[serde(default)]
    multivariate_feature_state_values: Vec<Value>,
}

/// What the environment holds. `firmware` names the trait read as `firmware.version`.
fn holdings(document: &Document, firmware: Option<&str>) -> Holdings {
    let mut holdings = Holdings::default();
    holdings.warnings.push(Note {
        flag: None,
        detail: "Flagsmith leaves archived features out of the environment document, so none \
                 is converted"
            .to_owned(),
    });
    for state in &document.feature_states {
        let flag = flag(document, state, firmware, &mut holdings.warnings);
        holdings.flags.push(flag);
    }
    holdings
}

/// One part of what a segment matches, all of whose parts a device must meet.
enum Part {
    Condition(Condition),
    /// The identity's identifier is one of these.
    Devices(Vec<String>),
    /// A percentage split, its value as Flagsmith gives it.
    Split(String),
    NoEqual(String),
}

/// What a branch of a segment's match turns on.
enum Reach {
    /// The same for every device that reaches it.
    All(Serve),
    Some(Rule),
    /// Nothing, as a split of 0% takes in no device.
    None,
}

fn flag(
    document: &Document,
    state: &FeatureState,
    firmware: Option<&str>,
    warnings: &mut Vec<Note>,
) -> Flag {
    let feature = &state.feature;
    let mut overrides: Vec<(&Segment, &FeatureState)> = document
        .project
        .segments
        .iter()
        .flat_map(|segment| {
            segment
                .feature_states
                .iter()
                .filter(|state| state.feature.id == feature.id)
                .map(move |state| (segment, state))
        })
        .collect();
    // Lowest number first; an override with none comes last.
    overrides.sort_by_key(|(_, state)| {
        state
            .feature_segment
            .as_ref()
            .and_then(|segment| segment.priority)
            .map_or((1, 0), |priority| (0, priority))
    });
    let identities: Vec<(&str, &FeatureState)> = document
        .identity_overrides
        .iter()
        .flat_map(|identity| {
            identity
                .identity_features
                .iter()
                .filter(|state| state.feature.id == feature.id)
                .map(|state| (identity.identifier.as_str(), state))
        })
        .collect();
    let mut flag = Flag {
        name: feature.name.clone(),
        description: None,
        kind: Kind::OnOff,
        rules: Vec::new(),
        default: Some(Serve::Off),
        devices: Vec::new(),
    };
    let valued = std::iter::once(("".to_owned(), state))
        .chain(
            overrides
                .iter()
                .map(|(segment, state)| (format!(" in the segment \"{}\"", segment.name), *state)),
        )
        .chain(
            identities
                .iter()
                .map(|(id, state)| (format!(" for the identity \"{id}\""), *state)),
        )
        .find_map(|(place, state)| what_is_valued(state).map(|what| format!("{what}{place}")));
    if let Some(what) = valued {
        flag.kind = Kind::Other(format!("{what}, which firmware may read"));
        return flag;
    }
    flag.devices = identities
        .iter()
        .map(|(id, state)| DeviceState {
            id: (*id).to_owned(),
            on: state.enabled,
        })
        .collect();
    let mut all: Option<Serve> = None;
    'segments: for (segment, state) in overrides {
        for reach in segment_rules(segment, state.enabled, firmware, &feature.name, warnings) {
            match reach {
                Reach::None => {}
                Reach::Some(rule) => flag.rules.push(rule),
                // Every device that reaches it gets the same: no later segment decides.
                Reach::All(serve @ (Serve::On | Serve::Off)) => {
                    all = Some(serve);
                    break 'segments;
                }
                Reach::All(Serve::Percent(share)) => {
                    all = Some(match all {
                        Some(Serve::Percent(before)) => Serve::Percent(before.max(share)),
                        _ => Serve::Percent(share),
                    });
                }
            }
        }
    }
    flag.default = Some(match (all, state.enabled) {
        // A split for every device leaves those it does not take in to the environment's.
        (Some(Serve::Percent(_)), true) => Serve::On,
        (Some(serve), _) => serve,
        (None, true) => Serve::On,
        (None, false) => Serve::Off,
    });
    flag
}

/// What in the feature state is more than on or off, if anything.
fn what_is_valued(state: &FeatureState) -> Option<String> {
    if !state.multivariate_feature_state_values.is_empty() {
        return Some("it has multivariate values".to_owned());
    }
    match &state.feature_state_value {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) if text.is_empty() => None,
        Some(value) => Some(format!("its value is {value}")),
    }
}

/// The rules the segment's override gives, in order: one for each branch of its match.
fn segment_rules(
    segment: &Segment,
    enabled: bool,
    firmware: Option<&str>,
    feature: &str,
    warnings: &mut Vec<Note>,
) -> Vec<Reach> {
    let name = format!("segment {}", segment.name);
    let serves = if enabled { Serve::On } else { Serve::Off };
    // A segment with no rules matches no identity.
    if segment.rules.is_empty() {
        return Vec::new();
    }
    let branches = segment
        .rules
        .iter()
        .map(|rule| rule_branches(rule, firmware))
        .fold(vec![Vec::new()], product);
    // Each branch one condition: one group that takes any of them.
    if branches.len() > 1
        && branches
            .iter()
            .all(|branch| matches!(branch.as_slice(), [Part::Condition(_)]))
    {
        let conditions = branches
            .into_iter()
            .flatten()
            .map(|part| match part {
                Part::Condition(condition) => condition,
                _ => unreachable!("each part is a condition"),
            })
            .collect();
        return vec![Reach::Some(Rule {
            name,
            selects: Selects::Conditions {
                any: true,
                conditions,
            },
            serves,
        })];
    }
    let count = branches.len();
    branches
        .into_iter()
        .enumerate()
        .map(|(index, branch)| {
            let name = if count > 1 {
                format!("{name}, branch {}", index + 1)
            } else {
                name.clone()
            };
            branch_reach(name, branch, enabled, feature, warnings)
        })
        .collect()
}

/// What one branch, all of whose parts a device must meet, turns on.
fn branch_reach(
    name: String,
    branch: Vec<Part>,
    enabled: bool,
    feature: &str,
    warnings: &mut Vec<Note>,
) -> Reach {
    let mut serves = if enabled { Serve::On } else { Serve::Off };
    let mut conditions = Vec::new();
    let mut devices = None;
    let mut no_equal = Vec::new();
    let mut splits = 0;
    for part in branch {
        match part {
            Part::Condition(condition) => conditions.push(condition),
            Part::Devices(ids) => devices = Some(ids),
            Part::NoEqual(what) => no_equal.push(what),
            Part::Split(value) => {
                splits += 1;
                match split(&value) {
                    None => no_equal.push(format!("a percentage split of {value}")),
                    Some(share) => {
                        if (share.floor() - share).abs() > f64::EPSILON {
                            warnings.push(Note {
                                flag: Some(feature.to_owned()),
                                detail: format!(
                                    "the percentage split of {value} in the {name} is written \
                                     as {}%, as IoF's percentages are whole",
                                    share.floor()
                                ),
                            });
                        }
                        // Within 0 to 100, so it fits.
                        let share = share.floor() as u8;
                        match (enabled, share) {
                            (_, 0) => return Reach::None,
                            (_, 100) => {}
                            (true, share) => serves = Serve::Percent(share),
                            (false, share) => no_equal.push(format!(
                                "a percentage split of {share}% whose override is off, which \
                                 turns a share of devices off"
                            )),
                        }
                    }
                }
            }
        }
    }
    if splits > 1 {
        no_equal.push("two percentage splits in one branch".to_owned());
    }
    if devices.is_some() && !conditions.is_empty() {
        no_equal.push(format!("{IDENTIFIER} beside other conditions"));
    }
    if !no_equal.is_empty() {
        return Reach::Some(Rule {
            name,
            selects: Selects::NoEqual(no_equal.join(", and ")),
            serves,
        });
    }
    let selects = match devices {
        Some(ids) => Selects::Devices(ids),
        None if conditions.is_empty() => return Reach::All(serves),
        None => Selects::Conditions {
            any: false,
            conditions,
        },
    };
    Reach::Some(Rule {
        name,
        selects,
        serves,
    })
}

/// The share a split's value gives, from 0 to 100, or `None` for one that is not.
fn split(value: &str) -> Option<f64> {
    value
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|share| share.is_finite() && (0.0..=100.0).contains(share))
}

/// The branches of what `rule` matches: a device meets the rule when it meets every part of
/// one branch. A rule's type joins its conditions, and its nested rules apart from them, and
/// a device must meet both; with none of either, that half is met.
fn rule_branches(rule: &SegmentRule, firmware: Option<&str>) -> Vec<Vec<Part>> {
    let none = rule.kind == "NONE";
    let conditions: Vec<Vec<Vec<Part>>> = rule
        .conditions
        .iter()
        .map(|condition| vec![vec![part(condition, none, firmware)]])
        .collect();
    let nested: Vec<Vec<Vec<Part>>> = if none && !rule.rules.is_empty() {
        vec![vec![vec![Part::NoEqual(
            "a rule nested in a NONE rule".to_owned(),
        )]]]
    } else {
        rule.rules
            .iter()
            .map(|nested| rule_branches(nested, firmware))
            .collect()
    };
    // NONE's conditions are each negated, so a device must meet them all.
    let kind = if none { "ALL" } else { rule.kind.as_str() };
    product(join(kind, conditions), join(kind, nested))
}

/// What the rule's type makes of these, each its branches: every one met for ALL, any one
/// for ANY.
fn join(kind: &str, each: Vec<Vec<Vec<Part>>>) -> Vec<Vec<Part>> {
    if each.is_empty() {
        return vec![Vec::new()];
    }
    match kind {
        "ALL" => each.into_iter().fold(vec![Vec::new()], product),
        "ANY" => each.into_iter().flatten().collect(),
        other => vec![vec![Part::NoEqual(format!("a rule of the type {other}"))]],
    }
}

/// Every branch of `left` with every branch of `right`: both must be met.
fn product(left: Vec<Vec<Part>>, right: Vec<Vec<Part>>) -> Vec<Vec<Part>> {
    let mut branches = Vec::new();
    for a in &left {
        for b in &right {
            branches.push(a.iter().chain(b).map(Part::copy).collect());
        }
    }
    branches
}

impl Part {
    fn copy(&self) -> Part {
        match self {
            Part::Condition(condition) => Part::Condition(condition.clone()),
            Part::Devices(ids) => Part::Devices(ids.clone()),
            Part::Split(value) => Part::Split(value.clone()),
            Part::NoEqual(what) => Part::NoEqual(what.clone()),
        }
    }
}

/// The part the condition says, or with `negated` what it says in a NONE rule: only an
/// equal or a list negates to a condition.
fn part(condition: &SegmentCondition, negated: bool, firmware: Option<&str>) -> Part {
    let operator = condition.operator.as_str();
    let value = match &condition.value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
    };
    let property = condition.property_.as_deref().unwrap_or_default();
    let shown = format!("the condition {property} {operator}");
    if operator == "PERCENTAGE_SPLIT" {
        return if negated {
            Part::NoEqual("a percentage split in a NONE rule".to_owned())
        } else {
            Part::Split(value)
        };
    }
    if property == IDENTIFIER {
        return match (operator, negated) {
            ("EQUAL", false) => Part::Devices(vec![value]),
            ("IN", false) => Part::Devices(list(&value)),
            _ => Part::NoEqual(shown),
        };
    }
    if property.starts_with("$.") {
        return Part::NoEqual(format!(
            "{shown}, on a property of the evaluation context no device property holds"
        ));
    }
    let field = match firmware {
        Some(name) if name == property => "firmware.version".to_owned(),
        _ => property.to_owned(),
    };
    let semver = value.strip_suffix(SEMVER).map(str::to_owned);
    let shown = if negated {
        format!("{shown} in a NONE rule")
    } else {
        shown
    };
    let test = match (operator, negated, semver) {
        ("EQUAL", false, None) => Test::Equals(value),
        ("EQUAL", true, None) | ("NOT_EQUAL", false, None) => Test::NotEquals(value),
        ("IN", negated, None) => {
            let values = list(&value);
            match (values.as_slice(), negated) {
                ([one], false) => Test::Equals(one.clone()),
                ([one], true) => Test::NotEquals(one.clone()),
                (_, false) => Test::In(values),
                (_, true) => Test::NotIn(values),
            }
        }
        ("GREATER_THAN_INCLUSIVE", false, Some(version)) => Test::AtLeast(version),
        ("LESS_THAN", false, Some(version)) => Test::Below(version),
        _ => return Part::NoEqual(shown),
    };
    Part::Condition(Condition { field, test })
}

/// The values of an IN condition: a JSON array of text, or else text split at each comma.
fn list(value: &str) -> Vec<String> {
    if value.trim_start().starts_with('[')
        && let Ok(values) = serde_json::from_str::<Vec<Value>>(value)
    {
        return values
            .into_iter()
            .map(|value| match value {
                Value::String(text) => text,
                other => other.to_string(),
            })
            .collect();
    }
    value.split(',').map(str::to_owned).collect()
}

#[cfg(test)]
mod tests;
