//! Unleash: its feature export for one environment, from a file or from its Admin API
//! (IOF-378, IOF-384). docs/migrate-from-unleash.md says what it carries.
//!
//! Unleash turns a feature on where any of its strategies is on. The flags here are read
//! first-match, so the strategies are put in an order whose first match is never wider than
//! the source: those that turn the flag on before those that turn it on for a share, and
//! those IoF has no equal for last, where leaving them out holds back nothing.

use std::collections::BTreeMap;

use clap::{Arg, ArgGroup, Command};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::Error;
use crate::convert::model::{Condition, Flag, Holdings, Kind, Note, Rule, Selects, Serve, Test};
use crate::convert::{Credential, Given, Reading, Source};

pub(super) static SOURCE: &dyn Source = &Unleash;

/// The Admin API token, which needs to read the project's features and the segments.
const TOKEN: Credential = Credential {
    option: "token-file",
    variable: "UNLEASH_TOKEN",
    what: "Unleash Admin API token",
};

/// The context field Unleash's SDKs fill with the user's ID: here, the device's.
const USER_ID: &str = "userId";

struct Unleash;

impl Source for Unleash {
    fn name(&self) -> &'static str {
        "unleash"
    }

    fn command(&self) -> Command {
        Command::new("unleash")
            .about("Convert Unleash's feature export for one environment, from a file or its Admin API")
            .after_help(
                "Example:\n  iof convert unleash production export.json > fleet.json\n  \
                 UNLEASH_TOKEN=... iof convert unleash production \
                 --url https://unleash.example.net > fleet.json\n\n\
                 docs/migrate-from-unleash.md in IoF's repository says what it carries.",
            )
            .arg(
                Arg::new("environment")
                    .value_name("ENVIRONMENT")
                    .required(true)
                    .help("The Unleash environment whose state to convert, such as production"),
            )
            .arg(
                Arg::new("file")
                    .value_name("FILE")
                    .help("The feature export, or - to read standard input"),
            )
            .arg(
                Arg::new("url")
                    .long("url")
                    .value_name("URL")
                    .help("Read from the Admin API of the Unleash at this URL, not a file"),
            )
            .group(ArgGroup::new("from").args(["file", "url"]).required(true))
            .arg(
                Arg::new("project")
                    .long("project")
                    .value_name("NAME")
                    .requires("url")
                    .help("With --url, only this project's features. Without it, every project's"),
            )
            .arg(
                Arg::new("segments")
                    .long("segments")
                    .value_name("FILE")
                    .conflicts_with("url")
                    .help(
                        "The segments with their constraints, as GET /api/admin/segments answers, \
                         which an export file does not hold",
                    ),
            )
            .arg(
                Arg::new("firmware-version-field")
                    .long("firmware-version-field")
                    .value_name("NAME")
                    .help(
                        "The context field that holds the device's firmware version, such as \
                         appVersion, written as IoF's firmware.version",
                    ),
            )
            .arg(TOKEN.arg().requires("url"))
    }

    fn read<'a>(&'a self, given: &'a Given) -> Reading<'a> {
        Box::pin(async move {
            let environment = given.text("environment").expect("required").to_owned();
            let (export, segments) = match given.text("url") {
                Some(url) => from_api(given, url, &environment).await?,
                None => {
                    let export = parse::<Export>("the export", &given.read_file("file")?)?;
                    let segments = match given.path("segments") {
                        Some(_) => Some(
                            parse::<SegmentList>("the segments", &given.read_file("segments")?)?
                                .segments,
                        ),
                        None => None,
                    };
                    (export, segments)
                }
            };
            let reader = Reader {
                environment,
                firmware_version: given.text("firmware-version-field").map(str::to_owned),
                segments: segments.map(|list| {
                    list.into_iter()
                        .map(|segment| (segment.id, segment))
                        .collect()
                }),
            };
            reader.holdings(export)
        })
    }
}

/// The export and the segments, from the Admin API.
async fn from_api(
    given: &Given,
    url: &str,
    environment: &str,
) -> Result<(Export, Option<Vec<Segment>>), Error> {
    let token = given.credential(&TOKEN)?;
    let api = given.api(url)?.secret_header("authorization", &token)?;
    let mut query = json!({"environment": environment, "downloadFile": false});
    match given.text("project") {
        Some(project) => query["project"] = json!(project),
        None => query["features"] = json!([]),
    }
    let export = api.post("api/admin/features-batch/export", &query).await?;
    let export = serde_json::from_value::<Export>(export).map_err(|error| {
        Error::CannotRun(format!("the export Unleash answered is not one: {error}"))
    })?;
    let segments = api.get("api/admin/segments").await?;
    let segments = serde_json::from_value::<SegmentList>(segments).map_err(|error| {
        Error::CannotRun(format!("the segments Unleash answered are not a list: {error}"))
    })?;
    Ok((export, Some(segments.segments)))
}

fn parse<T: for<'de> Deserialize<'de>>(what: &str, text: &str) -> Result<T, Error> {
    serde_json::from_str(text)
        .map_err(|error| Error::CannotRun(format!("{what} is not Unleash's: {error}")))
}

/// Unleash's feature export, of the members read here. Unleash adds members over time, so
/// one this does not know is passed over.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Export {
    features: Vec<Feature>,
    feature_strategies: Vec<Strategy>,
    #[serde(default)]
    feature_environments: Vec<FeatureEnvironment>,
    #[serde(default)]
    dependencies: Vec<Dependencies>,
}

#[derive(Deserialize)]
struct Feature {
    name: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    archived: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Strategy {
    name: String,
    feature_name: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    disabled: Option<bool>,
    #[serde(default)]
    sort_order: Option<f64>,
    #[serde(default)]
    parameters: BTreeMap<String, Value>,
    #[serde(default)]
    constraints: Vec<Constraint>,
    #[serde(default)]
    segments: Vec<u64>,
    #[serde(default)]
    variants: Vec<Variant>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FeatureEnvironment {
    enabled: bool,
    feature_name: String,
    #[serde(default)]
    environment: Option<String>,
    #[serde(default)]
    variants: Vec<Variant>,
}

#[derive(Deserialize)]
struct Variant {
    name: String,
}

#[derive(Deserialize)]
struct Dependencies {
    feature: String,
    dependencies: Vec<Parent>,
}

#[derive(Deserialize)]
struct Parent {
    feature: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Constraint {
    context_name: String,
    operator: String,
    #[serde(default)]
    values: Vec<String>,
    #[serde(default)]
    value: Option<String>,
    #[serde(default)]
    inverted: bool,
    #[serde(default)]
    case_insensitive: bool,
}

#[derive(Deserialize)]
struct SegmentList {
    segments: Vec<Segment>,
}

#[derive(Deserialize)]
struct Segment {
    id: u64,
    #[serde(default)]
    constraints: Vec<Constraint>,
}

struct Reader {
    environment: String,
    /// The context field read as `firmware.version`.
    firmware_version: Option<String>,
    /// The segments by ID, when known: an export file holds only their names.
    segments: Option<BTreeMap<u64, Segment>>,
}

/// What one strategy turns on.
enum Reach {
    /// On, or a share, for every device.
    All(Serve),
    /// A rule for the devices it selects.
    Some(Rule),
    /// Nothing, as a rollout of 0% turns on no device.
    None,
}

impl Reader {
    fn holdings(&self, export: Export) -> Result<Holdings, Error> {
        if let Some(other) = export
            .feature_environments
            .iter()
            .filter_map(|state| state.environment.as_deref())
            .find(|name| *name != self.environment)
        {
            return Err(Error::CannotRun(format!(
                "the export is of the environment \"{other}\", not \"{}\": export that one",
                self.environment
            )));
        }
        let mut holdings = Holdings::default();
        for feature in export.features.iter().filter(|feature| !feature.archived) {
            let state = export
                .feature_environments
                .iter()
                .find(|state| state.feature_name == feature.name);
            let mut strategies: Vec<&Strategy> = export
                .feature_strategies
                .iter()
                .filter(|strategy| strategy.feature_name == feature.name)
                .filter(|strategy| strategy.disabled != Some(true))
                .collect();
            strategies.sort_by(|a, b| {
                a.sort_order
                    .unwrap_or(0.0)
                    .total_cmp(&b.sort_order.unwrap_or(0.0))
            });
            let parents: Vec<&str> = export
                .dependencies
                .iter()
                .filter(|child| child.feature == feature.name)
                .flat_map(|child| child.dependencies.iter().map(|parent| parent.feature.as_str()))
                .collect();
            let flag = self.flag(feature, state, &strategies, &parents, &mut holdings);
            holdings.flags.push(flag);
        }
        Ok(holdings)
    }

    fn flag(
        &self,
        feature: &Feature,
        state: Option<&FeatureEnvironment>,
        strategies: &[&Strategy],
        parents: &[&str],
        holdings: &mut Holdings,
    ) -> Flag {
        let mut flag = Flag {
            name: feature.name.clone(),
            description: feature.description.clone().filter(|text| !text.is_empty()),
            kind: Kind::OnOff,
            rules: Vec::new(),
            default: Some(Serve::Off),
            devices: Vec::new(),
        };
        let Some(state) = state.filter(|state| state.enabled) else {
            return flag;
        };
        let variants: Vec<&str> = state
            .variants
            .iter()
            .chain(strategies.iter().flat_map(|strategy| &strategy.variants))
            .map(|variant| variant.name.as_str())
            .collect();
        if !variants.is_empty() {
            flag.kind = Kind::Other(format!(
                "it has the variants {}, whose values are not on and off",
                quoted(&variants)
            ));
            return flag;
        }
        if strategies.is_empty() {
            holdings.gaps.push(Note {
                flag: Some(feature.name.clone()),
                detail: format!(
                    "it is enabled in \"{}\" with no strategy, which Unleash's SDKs do not all \
                     read alike, so it is written as off",
                    self.environment
                ),
            });
            return flag;
        }
        // Where a parent is off, the flag is off before any strategy is asked.
        for parent in parents {
            flag.rules.push(Rule {
                name: format!("its dependency on {parent}"),
                selects: Selects::NoEqual(format!(
                    "a dependency on the flag \"{parent}\""
                )),
                serves: Serve::Off,
            });
        }
        let mut on = Vec::new();
        let mut shares = Vec::new();
        let mut no_equal = Vec::new();
        let mut all: Option<Serve> = None;
        for (index, strategy) in strategies.iter().enumerate() {
            match self.strategy(&feature.name, index + 1, strategy, &mut holdings.warnings) {
                Reach::None => {}
                Reach::All(serve) => {
                    all = Some(match (all, serve) {
                        (Some(Serve::On), _) | (_, Serve::On) => Serve::On,
                        (Some(Serve::Percent(a)), Serve::Percent(b)) => Serve::Percent(a.max(b)),
                        _ => serve,
                    });
                }
                Reach::Some(rule) => match (&rule.selects, rule.serves) {
                    (Selects::NoEqual(_), _) => no_equal.push(rule),
                    (_, Serve::On) => on.push(rule),
                    _ => shares.push(rule),
                },
            }
        }
        if all == Some(Serve::On) {
            // Every device is on, whatever the other strategies say.
            flag.default = Some(Serve::On);
            return flag;
        }
        flag.rules.extend(on);
        flag.rules.extend(shares);
        flag.rules.extend(no_equal);
        flag.default = Some(all.unwrap_or(Serve::Off));
        flag
    }

    /// What the strategy at `position` of the flag `feature` turns on.
    fn strategy(
        &self,
        feature: &str,
        position: usize,
        strategy: &Strategy,
        warnings: &mut Vec<Note>,
    ) -> Reach {
        let mut name = format!("strategy {position}, {}", strategy.name);
        if let Some(title) = strategy.title.as_deref().filter(|title| !title.is_empty()) {
            name.push_str(&format!(" ({title})"));
        }
        let parameter = |key: &str| match strategy.parameters.get(key) {
            Some(Value::String(text)) => Some(text.trim().to_owned()),
            Some(Value::Number(number)) => Some(number.to_string()),
            _ => None,
        };
        // What it serves, and what in it IoF has no equal for, besides its constraints.
        let (serves, no_equal) = match strategy.name.as_str() {
            "default" => (Serve::On, None),
            "userWithId" => (Serve::On, None),
            "flexibleRollout" => {
                let rollout = parameter("rollout").unwrap_or_default();
                match rollout.parse::<u8>().ok().filter(|share| *share <= 100) {
                    None => (
                        Serve::On,
                        Some(format!(
                            "a rollout of \"{rollout}\", which is not a whole percentage"
                        )),
                    ),
                    Some(0) => return Reach::None,
                    Some(100) => (Serve::On, None),
                    Some(share) => {
                        let group = parameter("groupId")
                            .filter(|group| !group.is_empty() && group != feature);
                        let stickiness =
                            parameter("stickiness").unwrap_or_else(|| "default".to_owned());
                        if stickiness != "default" && stickiness != USER_ID {
                            warnings.push(Note {
                                flag: Some(feature.to_owned()),
                                detail: format!(
                                    "{name} sticks to \"{stickiness}\", where IoF's percentage \
                                     sticks to the device"
                                ),
                            });
                        }
                        (
                            Serve::Percent(share),
                            group.map(|group| {
                                format!(
                                    "the rollout's group ID \"{group}\", which other flags' \
                                     rollouts may share to pick the same devices"
                                )
                            }),
                        )
                    }
                }
            }
            other => (
                Serve::On,
                Some(format!(
                    "the custom strategy \"{other}\""
                )),
            ),
        };
        let rule = |selects| {
            Reach::Some(Rule {
                name: name.clone(),
                selects,
                serves,
            })
        };
        if let Some(what) = no_equal {
            return rule(Selects::NoEqual(what));
        }
        let selects = match self.conditions(strategy) {
            Err(what) => return rule(Selects::NoEqual(what)),
            Ok(selects) => selects,
        };
        if strategy.name != "userWithId" {
            return match selects {
                None => Reach::All(serves),
                Some(selects) => rule(selects),
            };
        }
        let devices: Vec<String> = parameter("userIds")
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
            .collect();
        match (devices.is_empty(), selects) {
            (true, _) => Reach::None,
            (false, None) => rule(Selects::Devices(devices)),
            (false, Some(_)) => rule(Selects::NoEqual(
                "a list of users that has constraints too, which one group can't hold".to_owned(),
            )),
        }
    }

    /// The devices the strategy's constraints and segments select, `None` for all of them,
    /// or why IoF has no equal for them.
    fn conditions(&self, strategy: &Strategy) -> Result<Option<Selects>, String> {
        let mut constraints: Vec<&Constraint> = strategy.constraints.iter().collect();
        for id in &strategy.segments {
            let segment = self
                .segments
                .as_ref()
                .ok_or_else(|| {
                    format!(
                        "the segment {id}, whose constraints an export file does not hold: \
                         give them with --segments"
                    )
                })?
                .get(id)
                .ok_or_else(|| format!("the segment {id}, which the segments lack"))?;
            constraints.extend(&segment.constraints);
        }
        if constraints.is_empty() {
            return Ok(None);
        }
        // A list of user IDs alone is a list of devices.
        if let [only] = constraints.as_slice()
            && only.context_name == USER_ID
            && only.operator == "IN"
            && !only.inverted
        {
            return Ok(Some(Selects::Devices(only.values.clone())));
        }
        let mut conditions = Vec::new();
        for constraint in constraints {
            conditions.extend(self.condition(constraint)?);
        }
        Ok(Some(Selects::Conditions {
            any: false,
            conditions,
        }))
    }

    /// The conditions that say what the constraint says, or why IoF has none.
    fn condition(&self, constraint: &Constraint) -> Result<Vec<Condition>, String> {
        let context = constraint.context_name.as_str();
        let operator = constraint.operator.as_str();
        let shown = format!(
            "the constraint {context} {}{operator}",
            if constraint.inverted { "NOT " } else { "" }
        );
        let field = match &self.firmware_version {
            Some(name) if name == context => "firmware.version".to_owned(),
            _ => context.to_owned(),
        };
        let value = || constraint.value.clone().unwrap_or_default();
        let one = |test| Ok(vec![Condition {
            field: field.clone(),
            test,
        }]);
        let list = |values: &[String], negated: bool| match (values, negated) {
            ([one], false) => Test::Equals(one.clone()),
            ([one], true) => Test::NotEquals(one.clone()),
            (_, false) => Test::In(values.to_vec()),
            (_, true) => Test::NotIn(values.to_vec()),
        };
        let conditions = match (operator, constraint.inverted) {
            ("IN", inverted) => one(list(&constraint.values, inverted)),
            ("NOT_IN", inverted) => one(list(&constraint.values, !inverted)),
            // IoF compares a prefix with its case.
            ("STR_STARTS_WITH", false) if constraint.case_insensitive => {
                Err(format!("{shown}, which ignores case"))
            }
            ("STR_STARTS_WITH", false) => one(Test::StartsWith(constraint.values.clone())),
            ("SEMVER_EQ", false) => one(Test::Equals(value())),
            ("SEMVER_EQ", true) => one(Test::NotEquals(value())),
            ("SEMVER_LT", false) | ("SEMVER_GTE", true) => one(Test::Below(value())),
            ("SEMVER_GTE", false) | ("SEMVER_LT", true) => one(Test::AtLeast(value())),
            // Greater than: at least, and not the version itself.
            ("SEMVER_GT", false) | ("SEMVER_LTE", true) => Ok(vec![
                Condition {
                    field: field.clone(),
                    test: Test::AtLeast(value()),
                },
                Condition {
                    field: field.clone(),
                    test: Test::NotEquals(value()),
                },
            ]),
            _ => Err(shown.clone()),
        };
        if conditions.is_ok()
            && matches!(context, USER_ID | "sessionId" | "remoteAddress" | "currentTime")
        {
            return Err(format!("{shown}, on a context field no device property holds"));
        }
        conditions
    }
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
