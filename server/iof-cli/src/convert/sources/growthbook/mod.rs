//! GrowthBook: its features for one environment, from a saved answer of its REST API or
//! from the API itself (IOF-378, IOF-384). docs/migrate-from-growthbook.md says what it
//! carries.
//!
//! GrowthBook asks a feature's rules in order, and the first whose condition and share take
//! a device decides for it. A device outside a rollout's share falls through to the rules
//! after it. The rules are read first-match as they are, so a device a rollout's share left
//! out gets less in IoF than in GrowthBook, never more, and the report says where.

use std::collections::{BTreeMap, BTreeSet};

use clap::{Arg, ArgGroup, Command};
use reqwest::Url;
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::Error;
use crate::convert::model::{Condition, Flag, Holdings, Kind, Note, Rule, Selects, Serve, Test};
use crate::convert::source::Secret;
use crate::convert::{Credential, Given, Reading, Source};

pub(super) static SOURCE: &dyn Source = &GrowthBook;

/// A secret API key, which needs to read the features and the saved groups.
const KEY: Credential = Credential {
    option: "key-file",
    variable: "GROWTHBOOK_API_KEY",
    what: "GrowthBook API key",
};

/// How many features or saved groups one call asks for: the most the API gives.
const PAGE: usize = 100;

/// The attribute GrowthBook's SDKs hash a rollout on unless told otherwise.
const DEFAULT_ID: &str = "id";

/// The field every device reports.
const FIRMWARE_VERSION: &str = "firmware.version";

struct GrowthBook;

impl Source for GrowthBook {
    fn name(&self) -> &'static str {
        "growthbook"
    }

    fn command(&self) -> Command {
        Command::new("growthbook")
            .about("Convert GrowthBook's features for one environment, from a saved answer of its REST API or the API")
            .after_help(
                "Example:\n  iof convert growthbook production features.json \
                 --saved-groups groups.json > fleet.json\n  \
                 GROWTHBOOK_API_KEY=... iof convert growthbook production \
                 --url https://api.growthbook.io/api > fleet.json\n\n\
                 The file is what GrowthBook's REST API answers, as `growthbook features list \
                 --all -o json` writes it. docs/migrate-from-growthbook.md in IoF's repository \
                 says what it carries.",
            )
            .arg(
                Arg::new("environment")
                    .value_name("ENVIRONMENT")
                    .required(true)
                    .help("The GrowthBook environment whose state to convert, such as production"),
            )
            .arg(Arg::new("file").value_name("FILE").help(
                "The features, as GET /api/v2/features answers or the GrowthBook CLI writes \
                 them, or - to read standard input",
            ))
            .arg(
                Arg::new("url")
                    .long("url")
                    .value_name("URL")
                    .help("Read from the REST API at this URL, ending /api, not a file"),
            )
            .group(ArgGroup::new("from").args(["file", "url"]).required(true))
            .arg(
                Arg::new("saved-groups")
                    .long("saved-groups")
                    .value_name("FILE")
                    .conflicts_with("url")
                    .help("The saved groups, as GET /api/v1/saved-groups answers them"),
            )
            .arg(
                Arg::new("project")
                    .long("project")
                    .value_name("ID")
                    .requires("url")
                    .help("With --url, only this project's features. Without it, every project's"),
            )
            .arg(
                Arg::new("device-id-attribute")
                    .long("device-id-attribute")
                    .value_name("NAME")
                    .default_value(DEFAULT_ID)
                    .help("The attribute that holds the device's ID"),
            )
            .arg(
                Arg::new("firmware-version-attribute")
                    .long("firmware-version-attribute")
                    .value_name("NAME")
                    .help(
                        "The attribute that holds the device's firmware version, written as \
                         IoF's firmware.version",
                    ),
            )
            .arg(KEY.arg().requires("url"))
    }

    fn read<'a>(&'a self, given: &'a Given) -> Reading<'a> {
        Box::pin(async move {
            let (features, groups) = match given.text("url") {
                Some(url) => from_api(given, url).await?,
                None => {
                    let features = items(&given.read_file("file")?, "features", "the features")?;
                    let groups = match given.path("saved-groups") {
                        Some(_) => Some(items(
                            &given.read_file("saved-groups")?,
                            "savedGroups",
                            "the saved groups",
                        )?),
                        None => None,
                    };
                    (features, groups)
                }
            };
            let reader = Reader {
                environment: given.text("environment").expect("required").to_owned(),
                device_id: given
                    .text("device-id-attribute")
                    .unwrap_or(DEFAULT_ID)
                    .to_owned(),
                firmware_version: given.text("firmware-version-attribute").map(str::to_owned),
                groups: groups.map(|groups: Vec<SavedGroup>| {
                    groups
                        .into_iter()
                        .map(|group| (group.id.clone(), group))
                        .collect()
                }),
            };
            reader.holdings(&features)
        })
    }
}

/// The features and the saved groups, from the REST API.
async fn from_api(
    given: &Given,
    url: &str,
) -> Result<(Vec<Feature>, Option<Vec<SavedGroup>>), Error> {
    let key = given.credential(&KEY)?;
    let bearer = Secret::new(format!("Bearer {}", key.expose()));
    let api = given.api(url)?.secret_header("authorization", &bearer)?;
    let mut query = Vec::new();
    if let Some(project) = given.text("project") {
        query.push(("projectId", project));
    }
    let features = paged(&api, "v2/features", &query, "features").await?;
    let groups = paged(&api, "v1/saved-groups", &[], "savedGroups").await?;
    Ok((features, Some(groups)))
}

/// Every item of the list at `path`, a page at a time, as long as the API says it has more.
async fn paged<T: for<'de> Deserialize<'de>>(
    api: &crate::convert::api::Api,
    path: &str,
    query: &[(&str, &str)],
    member: &str,
) -> Result<Vec<T>, Error> {
    let mut all = Vec::new();
    let mut offset = 0;
    loop {
        let limit = PAGE.to_string();
        let at = offset.to_string();
        let mut pairs = query.to_vec();
        pairs.extend([("limit", limit.as_str()), ("offset", at.as_str())]);
        let url = Url::parse_with_params("http://query", &pairs).expect("a query is a URL's");
        let answer = api
            .get(&format!("{path}?{}", url.query().unwrap_or_default()))
            .await?;
        let not_page = |what: String| {
            Error::CannotRun(format!("GrowthBook's answer to {path} is not a page: {what}"))
        };
        let items = match answer.get(member) {
            Some(Value::Array(items)) => items.clone(),
            _ => return Err(not_page(format!("it has no list {member}"))),
        };
        let count = items.len();
        for item in items {
            all.push(serde_json::from_value(item).map_err(|error| not_page(error.to_string()))?);
        }
        let more = answer.get("hasMore").and_then(Value::as_bool) == Some(true);
        let next = answer
            .get("nextOffset")
            .and_then(Value::as_u64)
            .and_then(|next| usize::try_from(next).ok());
        match (more, next) {
            (true, Some(next)) if next > offset => offset = next,
            (true, _) if count > 0 => offset += count,
            _ => return Ok(all),
        }
    }
}

/// The items of `member` in `text`: a page of the REST API, a list of them, or the lines
/// the GrowthBook CLI streams with `--all`, each a page or an item.
fn items<T: for<'de> Deserialize<'de>>(text: &str, member: &str, what: &str) -> Result<Vec<T>, Error> {
    let not = |error: String| Error::CannotRun(format!("{what} are not GrowthBook's: {error}"));
    let values: Vec<Value> = match serde_json::from_str::<Value>(text) {
        Ok(value) => vec![value],
        Err(_) => text
            .lines()
            .enumerate()
            .filter(|(_, line)| !line.trim().is_empty())
            .map(|(at, line)| {
                serde_json::from_str(line).map_err(|error| not(format!("line {}: {error}", at + 1)))
            })
            .collect::<Result<_, _>>()?,
    };
    let mut items = Vec::new();
    for value in values {
        match value {
            Value::Array(list) => items.extend(list),
            Value::Object(mut object) if object.contains_key(member) => {
                match object.remove(member) {
                    Some(Value::Array(list)) => items.extend(list),
                    _ => return Err(not(format!("{member} is not a list"))),
                }
            }
            Value::Object(object) => items.push(Value::Object(object)),
            _ => return Err(not("it holds neither a list nor an object".to_owned())),
        }
    }
    items
        .into_iter()
        .map(|item| serde_json::from_value(item).map_err(|error| not(error.to_string())))
        .collect()
}

/// A feature, of the members read here. GrowthBook adds members over time, so one this does
/// not know is passed over.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Feature {
    id: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    archived: bool,
    #[serde(default = "boolean")]
    value_type: String,
    #[serde(default)]
    environments: BTreeMap<String, EnvironmentState>,
    #[serde(default)]
    prerequisites: Vec<String>,
    #[serde(default)]
    rules: Vec<FeatureRule>,
    #[serde(default)]
    holdout: Option<Holdout>,
}

fn boolean() -> String {
    "boolean".to_owned()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EnvironmentState {
    enabled: bool,
    #[serde(default)]
    default_value: Option<String>,
}

#[derive(Deserialize)]
struct Holdout {
    id: String,
    value: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FeatureRule {
    #[serde(default)]
    id: Option<String>,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default = "yes")]
    enabled: bool,
    #[serde(default = "yes")]
    all_environments: bool,
    #[serde(default)]
    environments: Vec<String>,
    #[serde(default = "yes")]
    all_projects: bool,
    #[serde(default)]
    projects: Vec<String>,
    #[serde(default)]
    condition: Option<String>,
    #[serde(default)]
    saved_group_targeting: Vec<Targeting>,
    #[serde(default)]
    prerequisites: Vec<RulePrerequisite>,
    #[serde(default)]
    schedule_rules: Vec<Value>,
    #[serde(default)]
    schedule_type: Option<String>,
    /// A force or rollout rule's value, or an experiment rule's values and weights.
    #[serde(default)]
    value: Option<Value>,
    #[serde(default)]
    coverage: Option<f64>,
    #[serde(default)]
    hash_attribute: Option<String>,
    #[serde(default)]
    variations: Vec<Variation>,
    #[serde(default)]
    control_value: Option<String>,
    #[serde(default)]
    variation_value: Option<String>,
}

fn yes() -> bool {
    true
}

#[derive(Deserialize)]
struct Variation {
    value: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Targeting {
    match_type: String,
    saved_groups: Vec<String>,
}

#[derive(Deserialize)]
struct RulePrerequisite {
    id: String,
    condition: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavedGroup {
    id: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    condition: Option<String>,
    #[serde(default)]
    attribute_key: Option<String>,
    #[serde(default)]
    values: Vec<String>,
}

impl SavedGroup {
    fn shown(&self) -> String {
        format!("the saved group \"{}\"", self.name.as_deref().unwrap_or(&self.id))
    }
}

/// One way a device is selected: it is each of `devices`, when given, and meets every
/// condition.
#[derive(Clone, Debug, Default, PartialEq)]
struct Branch {
    devices: Option<Vec<String>>,
    conditions: Vec<Condition>,
}

impl Branch {
    fn and(&self, other: &Branch) -> Branch {
        let devices = match (&self.devices, &other.devices) {
            (Some(a), Some(b)) => Some(a.iter().filter(|id| b.contains(id)).cloned().collect()),
            (Some(a), None) | (None, Some(a)) => Some(a.clone()),
            (None, None) => None,
        };
        let mut conditions = self.conditions.clone();
        conditions.extend(other.conditions.iter().cloned());
        Branch {
            devices,
            conditions,
        }
    }

    fn every_device(&self) -> bool {
        self.devices.is_none() && self.conditions.is_empty()
    }
}

/// The devices any of the branches selects. No branch selects no device; one branch with
/// nothing in it selects every device.
type Selection = Vec<Branch>;

fn every_device() -> Selection {
    vec![Branch::default()]
}

/// The devices both select.
fn and(a: &Selection, b: &Selection) -> Selection {
    a.iter()
        .flat_map(|left| b.iter().map(|right| left.and(right)))
        .collect()
}

/// What a value of a feature is, as GrowthBook's SDKs read it.
type Known = Value;

struct Reader {
    environment: String,
    /// The attribute that holds the device's ID.
    device_id: String,
    /// The attribute read as `firmware.version`.
    firmware_version: Option<String>,
    /// The saved groups by ID, when known.
    groups: Option<BTreeMap<String, SavedGroup>>,
}

/// What a rule does, read.
enum Read {
    /// It decides for no device.
    Nothing,
    /// It serves this to the devices it selects, or IoF has no equal for which they are.
    Serves(Serve, Result<Selection, String>),
}

impl Reader {
    fn holdings(&self, features: &[Feature]) -> Result<Holdings, Error> {
        if !features.is_empty()
            && features
                .iter()
                .all(|feature| !feature.environments.contains_key(&self.environment))
        {
            let named: BTreeSet<&str> = features
                .iter()
                .flat_map(|feature| feature.environments.keys().map(String::as_str))
                .collect();
            return Err(Error::CannotRun(format!(
                "no feature has the environment \"{}\"; they have {}",
                self.environment,
                quoted(&named.into_iter().collect::<Vec<_>>())
            )));
        }
        let by_id: BTreeMap<&str, &Feature> = features
            .iter()
            .map(|feature| (feature.id.as_str(), feature))
            .collect();
        let mut holdings = Holdings::default();
        for feature in features.iter().filter(|feature| !feature.archived) {
            let flag = self.flag(feature, &by_id, &mut holdings.warnings);
            holdings.flags.push(flag);
        }
        Ok(holdings)
    }

    /// The rules of `feature` that apply in the environment.
    fn rules<'f>(&self, feature: &'f Feature) -> impl Iterator<Item = &'f FeatureRule> {
        feature.rules.iter().filter(|rule| {
            rule.enabled
                && (rule.all_environments || rule.environments.contains(&self.environment))
        })
    }

    /// What every device gets of `feature`, when that is the same for each: null when it
    /// is off or archived. `None` when it depends on the device, or IoF can't tell.
    fn constant(&self, feature: Option<&&Feature>) -> Option<Known> {
        let feature = feature?;
        let state = feature.environments.get(&self.environment);
        if feature.archived || !state.is_some_and(|state| state.enabled) {
            return Some(Value::Null);
        }
        if self.rules(feature).next().is_some()
            || !feature.prerequisites.is_empty()
            || feature.holdout.is_some()
        {
            return None;
        }
        let text = state?.default_value.clone().unwrap_or_default();
        Some(serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }

    fn flag(
        &self,
        feature: &Feature,
        by_id: &BTreeMap<&str, &Feature>,
        warnings: &mut Vec<Note>,
    ) -> Flag {
        let mut flag = Flag {
            name: feature.id.clone(),
            description: feature.description.clone().filter(|text| !text.is_empty()),
            kind: Kind::OnOff,
            rules: Vec::new(),
            default: Some(Serve::Off),
            devices: Vec::new(),
        };
        if feature.value_type != "boolean" {
            flag.kind = Kind::Other(format!(
                "its values are {}",
                match feature.value_type.as_str() {
                    "string" => "strings".to_owned(),
                    "number" => "numbers".to_owned(),
                    "json" => "JSON".to_owned(),
                    other => format!("of the type \"{other}\""),
                }
            ));
            return flag;
        }
        let Some(state) = feature
            .environments
            .get(&self.environment)
            .filter(|state| state.enabled)
        else {
            return flag;
        };
        let default = match state.default_value.as_deref() {
            Some("true") => Serve::On,
            Some("false") => Serve::Off,
            other => {
                flag.kind = Kind::Other(format!(
                    "its default value is {}, which is not true or false",
                    other.map_or("missing".to_owned(), |value| format!("\"{value}\""))
                ));
                return flag;
            }
        };
        // A device whose parent feature is not true gets null, which is off.
        for parent in &feature.prerequisites {
            match self.constant(by_id.get(parent.as_str())) {
                Some(Value::Bool(true)) => {}
                Some(_) => {
                    flag.rules.clear();
                    return flag;
                }
                None => flag.rules.push(Rule {
                    name: format!("its prerequisite {parent}"),
                    selects: Selects::NoEqual(prerequisite(parent, by_id)),
                    serves: Serve::Off,
                }),
            }
        }
        if let Some(holdout) = &feature.holdout {
            flag.rules.push(Rule {
                name: format!("its holdout {}", holdout.id),
                selects: Selects::NoEqual(
                    "a holdout, which keeps a share of devices out of the feature".to_owned(),
                ),
                serves: if holdout.value == "true" {
                    Serve::On
                } else {
                    Serve::Off
                },
            });
        }
        // The rollout to every device that came first, which those after it fall through.
        let mut share: Option<(String, u8)> = None;
        // The rollouts to some devices, by name.
        let mut rollouts: Vec<String> = Vec::new();
        let mut last = default;
        for (index, rule) in self.rules(feature).enumerate() {
            let name = rule_name(index + 1, rule);
            let (serves, selection) = match self.rule(&feature.id, &name, rule, by_id, warnings) {
                Read::Nothing => continue,
                Read::Serves(serves, Err(what)) => {
                    flag.rules.push(Rule {
                        name,
                        selects: Selects::NoEqual(what),
                        serves,
                    });
                    continue;
                }
                Read::Serves(serves, Ok(selection)) => (serves, selection),
            };
            if selection.iter().any(Branch::every_device) {
                match (serves, &share) {
                    (Serve::Percent(p), None) => share = Some((name, p)),
                    (Serve::Percent(_), Some((before, p))) => {
                        // Only the devices outside both shares reach the rules after it.
                        warnings.push(fell_through(&feature.id, before, *p, &name, serves));
                    }
                    (Serve::Off, _) => {
                        last = Serve::Off;
                        break;
                    }
                    (serves, Some((before, p))) => {
                        // The share's devices fell through to this one in GrowthBook.
                        warnings.push(fell_through(&feature.id, before, *p, &name, serves));
                        break;
                    }
                    (serves, None) => {
                        last = serves;
                        break;
                    }
                }
                continue;
            }
            let branches = selection.len();
            if matches!(serves, Serve::Percent(_)) {
                rollouts.push(name.clone());
            }
            for (at, branch) in selection.into_iter().enumerate() {
                let name = if branches > 1 {
                    format!("{name}, branch {}", at + 1)
                } else {
                    name.clone()
                };
                let selects = match branch.devices {
                    Some(devices) if branch.conditions.is_empty() => Selects::Devices(devices),
                    Some(_) => Selects::NoEqual(format!(
                        "the attribute \"{}\" beside other conditions, which one group can't hold",
                        self.device_id
                    )),
                    None => Selects::Conditions {
                        any: false,
                        conditions: branch.conditions,
                    },
                };
                flag.rules.push(Rule {
                    name,
                    selects,
                    serves,
                });
            }
        }
        flag.default = Some(match &share {
            Some((before, p)) => {
                if last != Serve::Off {
                    warnings.push(fell_through(&feature.id, before, *p, "the default", last));
                }
                Serve::Percent(*p)
            }
            None => last,
        });
        // A device outside a group's share falls through to the default in GrowthBook. In
        // IoF it gets its other groups' settings, as the rules after it gave, and with none
        // it is off whatever all devices get.
        let default = flag.default.unwrap_or(Serve::Off);
        if default != Serve::Off {
            for name in rollouts {
                warnings.push(Note {
                    flag: Some(feature.id.clone()),
                    detail: format!(
                        "{name} is a rollout: GrowthBook gave the devices outside its share that \
                         no later rule took the default, {}, and IoF gives them off",
                        value(default)
                    ),
                });
            }
        }
        flag
    }

    /// What the rule `name` of the feature `feature` serves, and to which devices.
    fn rule(
        &self,
        feature: &str,
        name: &str,
        rule: &FeatureRule,
        by_id: &BTreeMap<&str, &Feature>,
        warnings: &mut Vec<Note>,
    ) -> Read {
        let value = |value: Option<&Value>| match value {
            Some(Value::String(text)) if text == "true" => Some(true),
            Some(Value::String(text)) if text == "false" => Some(false),
            _ => None,
        };
        let serves = match rule.kind.as_str() {
            "force" => match value(rule.value.as_ref()) {
                Some(true) => Serve::On,
                Some(false) => Serve::Off,
                None => return no_equal(Serve::Off, "a value that is not true or false"),
            },
            "rollout" => {
                let coverage = rule.coverage.unwrap_or(1.0);
                if !(0.0..=1.0).contains(&coverage) {
                    return no_equal(Serve::Off, &format!("a coverage of {coverage}"));
                }
                let percent = coverage * 100.0;
                let whole = if (percent - percent.round()).abs() < 1e-9 {
                    percent.round()
                } else {
                    percent.floor()
                };
                // Whole, and between 0 and 100, so it fits.
                let share = whole as u8;
                match (value(rule.value.as_ref()), share) {
                    (_, 0) => return Read::Nothing,
                    (Some(false), 100) => Serve::Off,
                    (Some(false), _) => {
                        return no_equal(
                            Serve::Off,
                            "a rollout of false, whose devices outside its share fall through \
                             to the rules after it",
                        );
                    }
                    (None, _) => {
                        return no_equal(Serve::Off, "a value that is not true or false");
                    }
                    (Some(true), 100) => Serve::On,
                    (Some(true), share) => {
                        if whole != percent {
                            warnings.push(Note {
                                flag: Some(feature.to_owned()),
                                detail: format!(
                                    "{name} rolls out to {}%, which IoF rounds down to {share}%",
                                    shown(percent)
                                ),
                            });
                        }
                        let hashed = rule.hash_attribute.as_deref().unwrap_or(DEFAULT_ID);
                        if hashed != self.device_id {
                            warnings.push(Note {
                                flag: Some(feature.to_owned()),
                                detail: format!(
                                    "{name} picks its share by the attribute \"{hashed}\", where \
                                     IoF's percentage picks by the device"
                                ),
                            });
                        }
                        Serve::Percent(share)
                    }
                }
            }
            kind => {
                let mut values: Vec<&str> = rule
                    .variations
                    .iter()
                    .map(|variation| variation.value.as_str())
                    .chain(rule.control_value.as_deref())
                    .chain(rule.variation_value.as_deref())
                    .collect();
                if let Some(Value::Array(weighted)) = &rule.value {
                    values.extend(weighted.iter().filter_map(|one| one["value"].as_str()));
                }
                let serves = if !values.is_empty() && values.iter().all(|one| *one == "true") {
                    Serve::On
                } else {
                    Serve::Off
                };
                return no_equal(
                    serves,
                    &format!("a rule of the type \"{kind}\", which serves values by weight to measure them"),
                );
            }
        };
        if !rule.schedule_rules.is_empty()
            || rule
                .schedule_type
                .as_deref()
                .is_some_and(|kind| kind != "none")
        {
            return no_equal(serves, "a schedule, which turns the rule on or off at a time");
        }
        if !rule.all_projects {
            return no_equal(
                serves,
                &format!(
                    "a scope to the projects {}, which IoF's devices are not in",
                    quoted(&rule.projects.iter().map(String::as_str).collect::<Vec<_>>())
                ),
            );
        }
        for prerequisite in &rule.prerequisites {
            let parent = self.constant(by_id.get(prerequisite.id.as_str()));
            match parent.and_then(|value| met(&prerequisite.condition, &value)) {
                Some(true) => {}
                Some(false) => return Read::Nothing,
                None => return no_equal(serves, &self::prerequisite(&prerequisite.id, by_id)),
            }
        }
        let selection = self
            .condition(rule.condition.as_deref().unwrap_or_default())
            .and_then(|selection| Ok(and(&selection, &self.saved(&rule.saved_group_targeting)?)));
        match selection {
            Ok(selection) if selection.is_empty() => Read::Nothing,
            selection => Read::Serves(serves, selection),
        }
    }

    /// The devices a rule's condition selects, or why IoF has no equal for it.
    fn condition(&self, text: &str) -> Result<Selection, String> {
        if text.trim().is_empty() {
            return Ok(every_device());
        }
        match serde_json::from_str::<Value>(text) {
            Ok(Value::Object(object)) => self.object(&object, true),
            _ => Err(format!("the condition {text}, which is not a JSON object")),
        }
    }

    /// The devices that meet every member of `object`. Only the top level may hold `$and`
    /// and `$or`.
    fn object(&self, object: &Map<String, Value>, top: bool) -> Result<Selection, String> {
        let mut selection = every_device();
        for (key, value) in object {
            let part = match key.as_str() {
                "$and" | "$or" if !top => {
                    return Err(format!("{key} nested more than one level deep"));
                }
                "$and" | "$or" => {
                    let Value::Array(parts) = value else {
                        return Err(format!("{key} with no list"));
                    };
                    let mut parts = parts.iter().map(|part| match part {
                        Value::Object(part) => self.object(part, false),
                        _ => Err(format!("{key} of what is not an object")),
                    });
                    if key == "$and" {
                        parts.try_fold(every_device(), |all, part| {
                            Ok::<_, String>(and(&all, &part?))
                        })?
                    } else {
                        parts.try_fold(Vec::new(), |mut any, part| {
                            any.extend(part?);
                            Ok::<_, String>(any)
                        })?
                    }
                }
                key if key.starts_with('$') => return Err(format!("the operator {key}")),
                attribute => self.attribute(attribute, value)?,
            };
            selection = and(&selection, &part);
        }
        Ok(selection)
    }

    /// The devices whose `attribute` meets `test`.
    fn attribute(&self, attribute: &str, test: &Value) -> Result<Selection, String> {
        let text = |value: &Value| match value {
            Value::String(text) => Ok(text.clone()),
            Value::Number(number) => Ok(number.to_string()),
            Value::Bool(yes) => Ok(yes.to_string()),
            _ => Err(format!("a value of \"{attribute}\" that is not text, a number or true or false")),
        };
        let texts = |value: &Value| match value {
            Value::Array(values) => values.iter().map(text).collect::<Result<Vec<_>, _>>(),
            _ => Err(format!("a list of \"{attribute}\" that is not a list")),
        };
        let mut tests = Vec::new();
        match test {
            Value::Object(operators) if operators.keys().all(|key| key.starts_with('$')) => {
                let at_least = operators.get("$vgte").map(text).transpose()?;
                let below = operators.get("$vlt").map(text).transpose()?;
                match (at_least, below) {
                    (Some(min), Some(max)) => tests.push(Test::Range(min, max)),
                    (Some(min), None) => tests.push(Test::AtLeast(min)),
                    (None, Some(max)) => tests.push(Test::Below(max)),
                    (None, None) => {}
                }
                for (operator, value) in operators {
                    match operator.as_str() {
                        "$eq" => tests.push(Test::Equals(text(value)?)),
                        "$ne" => tests.push(Test::NotEquals(text(value)?)),
                        "$in" => tests.push(match texts(value)?.as_slice() {
                            [one] => Test::Equals(one.clone()),
                            values => Test::In(values.to_vec()),
                        }),
                        "$nin" => tests.push(match texts(value)?.as_slice() {
                            [one] => Test::NotEquals(one.clone()),
                            values => Test::NotIn(values.to_vec()),
                        }),
                        "$vgte" | "$vlt" => {}
                        other => return Err(format!("the operator {other} on \"{attribute}\"")),
                    }
                }
            }
            Value::Object(_) | Value::Array(_) => {
                return Err(format!(
                    "a condition on \"{attribute}\" that matches a whole object or list"
                ));
            }
            value => tests.push(Test::Equals(text(value)?)),
        }
        let mut branch = Branch::default();
        for test in tests {
            if attribute == self.device_id {
                let ids = match test {
                    Test::Equals(id) => vec![id],
                    Test::In(ids) => ids,
                    _ => {
                        return Err(format!(
                            "the attribute \"{attribute}\" tested other than by a value or a list"
                        ));
                    }
                };
                branch = branch.and(&Branch {
                    devices: Some(ids),
                    conditions: Vec::new(),
                });
                continue;
            }
            let field = match &self.firmware_version {
                Some(name) if name == attribute => FIRMWARE_VERSION.to_owned(),
                _ => attribute.to_owned(),
            };
            branch.conditions.push(Condition { field, test });
        }
        Ok(vec![branch])
    }

    /// The devices a rule's saved groups select, or why IoF has no equal for them. A rule
    /// ANDs each of its targetings.
    fn saved(&self, targetings: &[Targeting]) -> Result<Selection, String> {
        let mut selection = every_device();
        for targeting in targetings {
            let mut groups = Vec::new();
            for id in &targeting.saved_groups {
                let group = self
                    .groups
                    .as_ref()
                    .ok_or_else(|| {
                        format!(
                            "the saved group {id}, which the features do not hold: give the saved \
                             groups with --saved-groups"
                        )
                    })?
                    .get(id)
                    .ok_or_else(|| format!("the saved group {id}, which the saved groups lack"))?;
                groups.push(group);
            }
            let part = match targeting.match_type.as_str() {
                "all" => groups.iter().try_fold(every_device(), |all, group| {
                    Ok::<_, String>(and(&all, &self.group(group)?))
                })?,
                "any" => groups.iter().try_fold(Vec::new(), |mut any, group| {
                    any.extend(self.group(group)?);
                    Ok::<_, String>(any)
                })?,
                "none" => groups.iter().try_fold(every_device(), |all, group| {
                    Ok::<_, String>(and(&all, &self.outside(group)?))
                })?,
                other => return Err(format!("saved groups matched by \"{other}\"")),
            };
            selection = and(&selection, &part);
        }
        Ok(selection)
    }

    /// The devices in the saved group.
    fn group(&self, group: &SavedGroup) -> Result<Selection, String> {
        match group.kind.as_str() {
            "condition" => self.condition(group.condition.as_deref().unwrap_or_default()),
            "list" => {
                let attribute = self.list_attribute(group)?;
                let value = Value::Object(Map::from_iter([(
                    "$in".to_owned(),
                    Value::from(group.values.clone()),
                )]));
                self.attribute(attribute, &value)
            }
            other => Err(format!(
                "{}, of the type \"{other}\", whose members GrowthBook does not hold",
                group.shown()
            )),
        }
    }

    /// The devices outside the saved group.
    fn outside(&self, group: &SavedGroup) -> Result<Selection, String> {
        let not = || format!("not being in {}", group.shown());
        let (attribute, values) = match group.kind.as_str() {
            "list" => (self.list_attribute(group)?, Value::from(group.values.clone())),
            "condition" => {
                let selection = self.group(group)?;
                let [branch] = selection.as_slice() else {
                    return Err(not());
                };
                match (&branch.devices, branch.conditions.as_slice()) {
                    (None, [condition]) => {
                        let negated = match &condition.test {
                            Test::Equals(value) => Test::NotEquals(value.clone()),
                            Test::In(values) => Test::NotIn(values.clone()),
                            Test::NotEquals(value) => Test::Equals(value.clone()),
                            Test::NotIn(values) => Test::In(values.clone()),
                            _ => return Err(not()),
                        };
                        return Ok(vec![Branch {
                            devices: None,
                            conditions: vec![Condition {
                                field: condition.field.clone(),
                                test: negated,
                            }],
                        }]);
                    }
                    _ => return Err(not()),
                }
            }
            _ => return self.group(group).and_then(|_| Err(not())),
        };
        if attribute == self.device_id {
            return Err(format!("{}, of devices IoF can't leave out of a group", not()));
        }
        let value = Value::Object(Map::from_iter([("$nin".to_owned(), values)]));
        self.attribute(attribute, &value)
    }

    /// The attribute a list group lists values of.
    fn list_attribute<'g>(&self, group: &'g SavedGroup) -> Result<&'g str, String> {
        if group.values.is_empty() {
            return Err(format!(
                "{}, a list with no value, which GrowthBook reads as everyone or no one by its \
                 settings",
                group.shown()
            ));
        }
        group
            .attribute_key
            .as_deref()
            .filter(|key| !key.is_empty())
            .ok_or_else(|| format!("{}, which names no attribute", group.shown()))
    }
}

/// A rule left out, which would have served `serves`.
fn no_equal(serves: Serve, what: &str) -> Read {
    Read::Serves(serves, Err(what.to_owned()))
}

/// The warning that the devices outside a rollout to every device got `serves` from the
/// rule `then` in GrowthBook, and get off in IoF.
fn fell_through(feature: &str, rollout: &str, share: u8, then: &str, serves: Serve) -> Note {
    let gives = value(serves);
    Note {
        flag: Some(feature.to_owned()),
        detail: format!(
            "{rollout} rolls out to {share}% of every device, and GrowthBook gave the devices \
             outside it what {then} gives, {gives}, where IoF gives them off"
        ),
    }
}

/// Why IoF has no equal for a prerequisite on the feature `parent`.
fn prerequisite(parent: &str, by_id: &BTreeMap<&str, &Feature>) -> String {
    if by_id.contains_key(parent) {
        format!("a prerequisite on the feature \"{parent}\", whose value depends on the device")
    } else {
        format!("a prerequisite on the feature \"{parent}\", which the features do not hold")
    }
}

/// What a setting serves, as the file writes it.
fn value(serves: Serve) -> String {
    match serves {
        Serve::On => "on".to_owned(),
        Serve::Off => "off".to_owned(),
        Serve::Percent(p) => format!("{p}%"),
    }
}

/// Whether a prerequisite's condition is met by its parent's value, or `None` when it is
/// one this does not read.
fn met(condition: &str, value: &Known) -> Option<bool> {
    let condition: Value = serde_json::from_str(condition).ok()?;
    let object = condition.as_object()?;
    if object.len() != 1 {
        return None;
    }
    match object.get("value")? {
        Value::Object(test) if test.len() == 1 => match test.iter().next()? {
            (operator, expected) if operator == "$eq" => Some(value == expected),
            (operator, expected) if operator == "$ne" => Some(value != expected),
            (operator, Value::Bool(exists)) if operator == "$exists" => {
                Some(value.is_null() != *exists)
            }
            _ => None,
        },
        Value::Object(_) | Value::Array(_) => None,
        expected => Some(value == expected),
    }
}

/// The rule's name in the report: its place, its type and its description.
fn rule_name(position: usize, rule: &FeatureRule) -> String {
    let mut name = format!("rule {position}, {}", rule.kind);
    match (
        rule.description.as_deref().filter(|text| !text.is_empty()),
        rule.id.as_deref(),
    ) {
        (Some(text), _) => name.push_str(&format!(" ({text})")),
        (None, Some(id)) => name.push_str(&format!(" ({id})")),
        (None, None) => {}
    }
    name
}

/// A share as a person writes it, such as 33.3 and not 33.300000000000004.
fn shown(percent: f64) -> String {
    let text = format!("{percent:.4}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// The names, each in quotes.
fn quoted(names: &[&str]) -> String {
    names
        .iter()
        .map(|name| format!("\"{name}\""))
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests;
