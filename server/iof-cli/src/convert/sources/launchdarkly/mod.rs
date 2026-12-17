//! LaunchDarkly: the flags of one project and environment, from its REST API or from saved
//! answers of it (IOF-378, IOF-384). docs/migrate-from-launchdarkly.md says what it
//! carries.
//!
//! LaunchDarkly evaluates a flag that is on in this order: its prerequisites, its targets,
//! its rules with the first match winning, then its fallthrough. Targets become each
//! device's own setting, which IoF takes before every group, so they keep their place; the
//! rules become first-match rules and the fallthrough the default.

use std::collections::{BTreeMap, BTreeSet};

use clap::{Arg, ArgAction, ArgGroup, Command};
use iof_protocol::condition_version::{is_version, version_order};
use serde::Deserialize;
use serde_json::Value;

use crate::Error;
use crate::convert::api::Api;
use crate::convert::model::{
    Condition, DeviceState, Flag, Holdings, Kind, Note, Rule, Selects, Serve, Test,
};
use crate::convert::{Credential, Given, Reading, Source};

pub(super) static SOURCE: &dyn Source = &LaunchDarkly;

/// An access token that can read the project's flags and segments. An SDK key can't call
/// the REST API.
const TOKEN: Credential = Credential {
    option: "token-file",
    variable: "LD_ACCESS_TOKEN",
    what: "LaunchDarkly access token",
};

/// The version of the REST API whose answers this reads.
const API_VERSION: &str = "20240415";

/// The most items the API answers in one page.
const PAGE: usize = 100;

/// The context kind a clause or target names when it names none.
const USER: &str = "user";

/// A rollout's weights are thousandths of a percent.
const WEIGHT_PER_PERCENT: u32 = 1000;

struct LaunchDarkly;

impl Source for LaunchDarkly {
    fn name(&self) -> &'static str {
        "launchdarkly"
    }

    fn command(&self) -> Command {
        Command::new("launchdarkly")
            .about(
                "Convert LaunchDarkly's flags for one environment, from its REST API or saved \
                 answers of it",
            )
            .after_help(
                "Example:\n  iof convert launchdarkly production device --url \
                 https://app.launchdarkly.com --project firmware > fleet.json\n  \
                 iof convert launchdarkly production device flags.json --segments \
                 segments.json > fleet.json\n\n\
                 With --url, LD_ACCESS_TOKEN holds the access token.\n\n\
                 docs/migrate-from-launchdarkly.md in IoF's repository says what it carries.",
            )
            .arg(
                Arg::new("environment")
                    .value_name("ENVIRONMENT")
                    .required(true)
                    .help("The key of the environment whose state to convert, such as production"),
            )
            .arg(
                Arg::new("context-kind")
                    .value_name("CONTEXT_KIND")
                    .required(true)
                    .help(
                        "The context kind your firmware evaluates flags as, whose key is the \
                         device's ID, such as device; user for SDKs older than contexts",
                    ),
            )
            .arg(
                Arg::new("file")
                    .value_name("FILE")
                    .num_args(1..)
                    .help(
                        "The flags, as GET /api/v2/flags answers them, one file to a page, or - \
                         to read standard input",
                    ),
            )
            .arg(
                Arg::new("url")
                    .long("url")
                    .value_name("URL")
                    .requires("project")
                    .help(
                        "Read from the REST API at this URL, such as \
                         https://app.launchdarkly.com, not from files",
                    ),
            )
            .group(ArgGroup::new("from").args(["file", "url"]).required(true))
            .arg(
                Arg::new("project")
                    .long("project")
                    .value_name("KEY")
                    .requires("url")
                    .help("With --url, the key of the project whose flags to convert"),
            )
            .arg(
                Arg::new("segments")
                    .long("segments")
                    .value_name("FILE")
                    .num_args(1..)
                    .action(ArgAction::Append)
                    .conflicts_with("url")
                    .help(
                        "The environment's segments, as GET /api/v2/segments answers them, one \
                         file to a page",
                    ),
            )
            .arg(
                Arg::new("firmware-version-attribute")
                    .long("firmware-version-attribute")
                    .value_name("NAME")
                    .help(
                        "The context attribute that holds the device's firmware version, \
                         written as IoF's firmware.version",
                    ),
            )
            .arg(TOKEN.arg().requires("url"))
    }

    fn read<'a>(&'a self, given: &'a Given) -> Reading<'a> {
        Box::pin(async move {
            let environment = given.text("environment").expect("required").to_owned();
            let context_kind = given.text("context-kind").expect("required").to_owned();
            let (flags, segments) = match given.text("url") {
                Some(url) => {
                    let project = given.text("project").expect("--url requires it");
                    from_api(given, url, project, &environment).await?
                }
                None => {
                    let flags = pages::<LdFlag>("flags", &given.paths("file"))?;
                    let segment_files = given.paths("segments");
                    let segments = if segment_files.is_empty() {
                        None
                    } else {
                        Some(pages::<Segment>("segments", &segment_files)?)
                    };
                    (flags, segments)
                }
            };
            let reader = Reader {
                environment,
                context_kind,
                firmware_version: given
                    .text("firmware-version-attribute")
                    .map(str::to_owned),
                segments: segments.map(|list| {
                    list.into_iter()
                        .map(|segment| (segment.key.clone(), segment))
                        .collect()
                }),
            };
            reader.holdings(flags)
        })
    }
}

/// The project's flags in the environment, and its segments, from the REST API.
async fn from_api(
    given: &Given,
    url: &str,
    project: &str,
    environment: &str,
) -> Result<(Vec<LdFlag>, Option<Vec<Segment>>), Error> {
    for (what, key) in [("project", project), ("environment", environment)] {
        if key.is_empty()
            || !key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        {
            return Err(Error::CannotRun(format!(
                "\"{key}\" is not a LaunchDarkly {what} key"
            )));
        }
    }
    let token = given.credential(&TOKEN)?;
    let api = given
        .api(url)?
        .secret_header("authorization", &token)?
        .header("ld-api-version", API_VERSION)?;
    // Without summary=0 the answer leaves out targets, rules and prerequisites, and without
    // filterEnv it leaves out the environments.
    let flags = every_page(
        &api,
        "flags",
        format!(
            "api/v2/flags/{project}?env={environment}&summary=0\
             &filter=filterEnv:{environment}&limit={PAGE}&offset=0"
        ),
    )
    .await?;
    let segments = every_page(
        &api,
        "segments",
        format!("api/v2/segments/{project}/{environment}?limit={PAGE}&offset=0"),
    )
    .await?;
    Ok((flags, Some(segments)))
}

/// Every item of a list, following each page's link to the next.
async fn every_page<T: for<'de> Deserialize<'de>>(
    api: &Api,
    what: &str,
    first: String,
) -> Result<Vec<T>, Error> {
    let mut items = Vec::new();
    let mut seen = BTreeSet::new();
    let mut next = Some(first);
    while let Some(path) = next {
        if !seen.insert(path.clone()) {
            return Err(Error::CannotRun(format!(
                "LaunchDarkly's {what} link to a page they gave before, {path}"
            )));
        }
        let page: Page<T> = serde_json::from_value(api.get(&path).await?).map_err(|error| {
            Error::CannotRun(format!("the {what} LaunchDarkly answered are not a list: {error}"))
        })?;
        items.extend(page.items);
        next = page.links.next.map(|link| link.href);
    }
    Ok(items)
}

/// Every item of the pages in `files`, which must hold the whole list.
fn pages<T: for<'de> Deserialize<'de>>(
    what: &str,
    files: &[std::path::PathBuf],
) -> Result<Vec<T>, Error> {
    let mut items = Vec::new();
    let mut total = None;
    for path in files {
        let text = crate::convert::source::read(path)?;
        let page: Page<T> = serde_json::from_str(&text).map_err(|error| {
            Error::CannotRun(format!(
                "{} is not LaunchDarkly's {what}: {error}",
                path.display()
            ))
        })?;
        total = total.max(page.total_count);
        items.extend(page.items);
    }
    if let Some(total) = total.filter(|total| *total > items.len()) {
        return Err(Error::CannotRun(format!(
            "the {what} files hold {} of {total} {what}: give a file for each page",
            items.len()
        )));
    }
    Ok(items)
}

/// A page of a list the REST API answers.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page<T> {
    items: Vec<T>,
    #[serde(default)]
    total_count: Option<usize>,
    #[serde(default, rename = "_links")]
    links: Links,
}

#[derive(Default, Deserialize)]
struct Links {
    #[serde(default)]
    next: Option<Link>,
}

#[derive(Deserialize)]
struct Link {
    href: String,
}

/// A flag, of the members read here. LaunchDarkly adds members over time, so one this does
/// not know is passed over.
#[derive(Deserialize)]
struct LdFlag {
    key: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    variations: Vec<Variation>,
    #[serde(default)]
    archived: bool,
    #[serde(default)]
    environments: BTreeMap<String, Environment>,
}

#[derive(Deserialize)]
struct Variation {
    #[serde(default)]
    value: Value,
}

/// A flag's state in one environment.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Environment {
    on: bool,
    #[serde(default)]
    off_variation: Option<usize>,
    #[serde(default)]
    fallthrough: Option<Serving>,
    #[serde(default)]
    targets: Vec<Target>,
    #[serde(default)]
    context_targets: Vec<Target>,
    #[serde(default)]
    rules: Vec<LdRule>,
    #[serde(default)]
    prerequisites: Vec<Prerequisite>,
    #[serde(flatten)]
    rest: BTreeMap<String, Value>,
}

/// What the fallthrough serves: a variation or a rollout.
#[derive(Deserialize)]
struct Serving {
    #[serde(default)]
    variation: Option<usize>,
    #[serde(default)]
    rollout: Option<Rollout>,
    #[serde(flatten)]
    rest: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Rollout {
    #[serde(default)]
    variations: Vec<Weighted>,
    #[serde(default)]
    bucket_by: Option<String>,
    #[serde(default)]
    context_kind: Option<String>,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    experiment_allocation: Option<Value>,
    #[serde(flatten)]
    rest: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
struct Weighted {
    variation: usize,
    weight: u32,
    #[serde(default, rename = "_untracked")]
    untracked: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Target {
    #[serde(default)]
    values: Vec<String>,
    #[serde(default)]
    variation: usize,
    #[serde(default)]
    context_kind: Option<String>,
}

#[derive(Deserialize)]
struct LdRule {
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    variation: Option<usize>,
    #[serde(default)]
    rollout: Option<Rollout>,
    #[serde(default)]
    clauses: Vec<Clause>,
    #[serde(flatten)]
    rest: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Clause {
    #[serde(default)]
    attribute: String,
    op: String,
    #[serde(default)]
    values: Vec<Value>,
    #[serde(default)]
    negate: bool,
    #[serde(default)]
    context_kind: Option<String>,
}

#[derive(Deserialize)]
struct Prerequisite {
    key: String,
    variation: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Segment {
    key: String,
    #[serde(default)]
    included: Vec<String>,
    #[serde(default)]
    excluded: Vec<String>,
    #[serde(default)]
    included_contexts: Vec<Target>,
    #[serde(default)]
    excluded_contexts: Vec<Target>,
    #[serde(default)]
    rules: Vec<SegmentRule>,
    #[serde(default)]
    unbounded: bool,
}

#[derive(Deserialize)]
struct SegmentRule {
    #[serde(default)]
    clauses: Vec<Clause>,
    #[serde(default)]
    weight: Option<u32>,
}

struct Reader {
    environment: String,
    /// The context kind the firmware evaluates as: its key is the device's ID.
    context_kind: String,
    /// The attribute read as `firmware.version`.
    firmware_version: Option<String>,
    /// The segments by key, when known.
    segments: Option<BTreeMap<String, Segment>>,
}

/// What a prerequisite comes to for every device.
enum Prerequisites {
    /// Every device passes them.
    Pass,
    /// Every device fails one, and gets the off variation.
    Fail,
    /// Some may pass and some fail, for this reason.
    Varies(String),
}

impl Reader {
    fn holdings(&self, flags: Vec<LdFlag>) -> Result<Holdings, Error> {
        let mut holdings = Holdings::default();
        let by_key: BTreeMap<&str, &LdFlag> =
            flags.iter().map(|flag| (flag.key.as_str(), flag)).collect();
        for flag in &flags {
            if flag.archived {
                holdings.warnings.push(Note {
                    flag: Some(flag.key.clone()),
                    detail: "it is archived, so it is not converted".to_owned(),
                });
                continue;
            }
            let Some(state) = flag.environments.get(&self.environment) else {
                return Err(Error::CannotRun(format!(
                    "the flag \"{}\" has no state in the environment \"{}\": save the flags \
                     with filter=filterEnv:{} and summary=0",
                    flag.key, self.environment, self.environment
                )));
            };
            let converted = self.flag(flag, state, &by_key, &mut holdings.warnings);
            holdings.flags.push(converted);
        }
        Ok(holdings)
    }

    fn flag(
        &self,
        flag: &LdFlag,
        state: &Environment,
        flags: &BTreeMap<&str, &LdFlag>,
        warnings: &mut Vec<Note>,
    ) -> Flag {
        let mut converted = Flag {
            name: flag.key.clone(),
            description: flag.description.clone().filter(|text| !text.is_empty()),
            kind: Kind::OnOff,
            rules: Vec::new(),
            default: Some(Serve::Off),
            devices: Vec::new(),
        };
        if flag.kind != "boolean" || flag.variations.iter().any(|v| !v.value.is_boolean()) {
            let values: Vec<String> = flag.variations.iter().map(|v| v.value.to_string()).collect();
            converted.kind = Kind::Other(format!(
                "it is a {} flag whose variations are {}, which are not on and off",
                if flag.kind.is_empty() { "kindless" } else { &flag.kind },
                values.join(", ")
            ));
            return converted;
        }
        let serve_of = |index: Option<usize>| -> Serve {
            match index.and_then(|index| flag.variations.get(index)) {
                Some(variation) if variation.value == Value::Bool(true) => Serve::On,
                _ => Serve::Off,
            }
        };
        let off = serve_of(state.off_variation);
        if !state.on {
            converted.default = Some(off);
            return converted;
        }
        let mut note = |detail: String| {
            warnings.push(Note {
                flag: Some(flag.key.clone()),
                detail,
            });
        };
        let fallthrough = state.fallthrough.as_ref();
        let mut parts = vec![&state.rest];
        parts.extend(fallthrough.map(|serving| &serving.rest));
        parts.extend(fallthrough.and_then(|serving| serving.rollout.as_ref()).map(|r| &r.rest));
        for rule in &state.rules {
            parts.push(&rule.rest);
            parts.extend(rule.rollout.as_ref().map(|rollout| &rollout.rest));
        }
        let kinds: BTreeSet<&str> = parts.into_iter().flat_map(staged).collect();
        for what in kinds {
            note(format!(
                "it has a {what} rollout, whose current weights are carried and whose stages \
                 are not"
            ));
        }
        let varies = match self.prerequisites(state, flags) {
            Prerequisites::Fail => {
                converted.default = Some(off);
                return converted;
            }
            Prerequisites::Pass => false,
            Prerequisites::Varies(why) => {
                converted.rules.push(Rule {
                    name: "its prerequisites".to_owned(),
                    selects: Selects::NoEqual(why),
                    serves: off,
                });
                true
            }
        };
        // The device's own targets, with a device in both lists off.
        let mut targets: BTreeMap<String, bool> = BTreeMap::new();
        let mut other_kinds = BTreeSet::new();
        for target in state.targets.iter().chain(&state.context_targets) {
            let kind = target.context_kind.as_deref().unwrap_or(USER);
            if target.values.is_empty() {
                continue;
            }
            if kind != self.context_kind {
                other_kinds.insert(kind.to_owned());
                continue;
            }
            let on = serve_of(Some(target.variation)) == Serve::On;
            for id in &target.values {
                let entry = targets.entry(id.clone()).or_insert(on);
                *entry &= on;
            }
        }
        for kind in other_kinds {
            note(format!(
                "its targets of the context kind \"{kind}\" are left out: they never match a \
                 context of the kind \"{}\"",
                self.context_kind
            ));
        }
        if varies {
            // After a prerequisite that may fail, the targets are rules that keep their place.
            for on in [false, true] {
                let devices: Vec<String> = targets
                    .iter()
                    .filter(|(_, target)| **target == on)
                    .map(|(id, _)| id.clone())
                    .collect();
                if !devices.is_empty() {
                    converted.rules.push(Rule {
                        name: format!("its targets served {}", if on { "true" } else { "false" }),
                        selects: Selects::Devices(devices),
                        serves: if on { Serve::On } else { Serve::Off },
                    });
                }
            }
        } else {
            converted.devices = targets
                .into_iter()
                .map(|(id, on)| DeviceState { id, on })
                .collect();
        }
        for (index, rule) in state.rules.iter().enumerate() {
            let mut name = format!("rule {}", index + 1);
            if let Some(description) = rule.description.as_deref().filter(|d| !d.is_empty()) {
                name.push_str(&format!(" ({description})"));
            }
            let serves = self.serves(&name, rule.variation, rule.rollout.as_ref(), &serve_of, &mut note);
            let serves = match serves {
                Ok(serves) => serves,
                Err((serves, why)) => {
                    converted.rules.push(Rule {
                        name,
                        selects: Selects::NoEqual(why),
                        serves,
                    });
                    continue;
                }
            };
            for (branch, selects) in self.selects(&rule.clauses) {
                converted.rules.push(Rule {
                    name: match branch {
                        None => name.clone(),
                        Some(branch) => format!("{name}, {branch}"),
                    },
                    selects,
                    serves,
                });
            }
        }
        match self.serves(
            "the fallthrough",
            fallthrough.and_then(|serving| serving.variation),
            fallthrough.and_then(|serving| serving.rollout.as_ref()),
            &serve_of,
            &mut note,
        ) {
            Ok(serves) => converted.default = Some(serves),
            Err((serves, why)) => {
                // What every other device gets has no equal: what it held back stays off.
                converted.rules.push(Rule {
                    name: "the fallthrough".to_owned(),
                    selects: Selects::NoEqual(why),
                    serves,
                });
                converted.default = Some(Serve::Off);
            }
        }
        converted
    }

    /// What the flag's prerequisites come to. A prerequisite passes where its flag is on
    /// and serves the variation it names, so it comes to the same for every device when
    /// that flag is off, or on with nothing but a fallthrough of one variation.
    fn prerequisites(&self, state: &Environment, flags: &BTreeMap<&str, &LdFlag>) -> Prerequisites {
        let mut varies = Vec::new();
        for prerequisite in &state.prerequisites {
            let key = &prerequisite.key;
            let Some(parent) = flags
                .get(key.as_str())
                .filter(|parent| !parent.archived)
                .and_then(|parent| parent.environments.get(&self.environment))
            else {
                varies.push(format!("the prerequisite flag \"{key}\", which the flags lack"));
                continue;
            };
            if !parent.on {
                return Prerequisites::Fail;
            }
            let constant = parent.prerequisites.is_empty()
                && parent.rules.is_empty()
                && parent
                    .targets
                    .iter()
                    .chain(&parent.context_targets)
                    .all(|target| target.values.is_empty());
            match parent.fallthrough.as_ref() {
                Some(Serving {
                    variation: Some(variation),
                    rollout: None,
                    ..
                }) if constant => {
                    if *variation != prerequisite.variation {
                        return Prerequisites::Fail;
                    }
                }
                _ => varies.push(format!(
                    "the prerequisite flag \"{key}\", which serves devices differently"
                )),
            }
        }
        if varies.is_empty() {
            Prerequisites::Pass
        } else {
            Prerequisites::Varies(varies.join(" and "))
        }
    }

    /// What a rule or the fallthrough serves, or what it serves and why IoF has no equal
    /// for how it picks the devices.
    fn serves(
        &self,
        name: &str,
        variation: Option<usize>,
        rollout: Option<&Rollout>,
        serve_of: &dyn Fn(Option<usize>) -> Serve,
        note: &mut dyn FnMut(String),
    ) -> Result<Serve, (Serve, String)> {
        let Some(rollout) = rollout else {
            return match variation {
                Some(_) => Ok(serve_of(variation)),
                None => Err((Serve::Off, "a rule that serves no variation".to_owned())),
            };
        };
        let weight: u32 = rollout
            .variations
            .iter()
            .filter(|weighted| serve_of(Some(weighted.variation)) == Serve::On)
            .map(|weighted| weighted.weight)
            .sum();
        let share = u8::try_from((weight / WEIGHT_PER_PERCENT).min(100)).expect("at most 100");
        let serves = Serve::Percent(share);
        if rollout.kind.as_deref() == Some("experiment")
            || rollout.experiment_allocation.is_some()
            || rollout.variations.iter().any(|weighted| weighted.untracked)
        {
            return Err((serves, "an experiment's allocation of devices".to_owned()));
        }
        let kind = rollout.context_kind.as_deref().unwrap_or(USER);
        if rollout.context_kind.is_some() && kind != self.context_kind {
            return Err((
                serves,
                format!("a rollout by the context kind \"{kind}\""),
            ));
        }
        if !weight.is_multiple_of(WEIGHT_PER_PERCENT) {
            note(format!(
                "{name} serves true to {}.{:03}%, rounded down to {share}%",
                weight / WEIGHT_PER_PERCENT,
                weight % WEIGHT_PER_PERCENT
            ));
        }
        if let Some(attribute) = rollout.bucket_by.as_deref().filter(|by| *by != "key") {
            note(format!(
                "{name} buckets by \"{attribute}\", where IoF's percentage sticks to the device"
            ));
        }
        Ok(serves)
    }

    /// The devices a rule's clauses select, as one choice or, through segments, several,
    /// each with what of the rule it is for the report.
    fn selects(&self, clauses: &[Clause]) -> Vec<(Option<String>, Selects)> {
        let (segments, others): (Vec<&Clause>, Vec<&Clause>) =
            clauses.iter().partition(|clause| clause.op == "segmentMatch");
        let no_equal = |what: String| vec![(None, Selects::NoEqual(what))];
        // The device's ID, alone, is a list of devices.
        if let ([only], []) = (others.as_slice(), segments.as_slice())
            && self.is_key(only)
            && only.op == "in"
            && !only.negate
        {
            return match strings(&only.values) {
                Ok(ids) => vec![(None, Selects::Devices(ids))],
                Err(what) => no_equal(format!("the clause on key with {what}")),
            };
        }
        let mut conditions = Vec::new();
        for clause in &others {
            match self.condition(clause) {
                Ok(more) => conditions.extend(more),
                Err(what) => return no_equal(what),
            }
        }
        let segment = match segments.as_slice() {
            [] => {
                return vec![(
                    None,
                    Selects::Conditions {
                        any: false,
                        conditions,
                    },
                )];
            }
            [one] if !one.negate => *one,
            [_] => return no_equal("a negated segmentMatch clause".to_owned()),
            _ => return no_equal("more than one segmentMatch clause".to_owned()),
        };
        let keys = match strings(&segment.values) {
            Ok(keys) => keys,
            Err(what) => return no_equal(format!("a segmentMatch clause with {what}")),
        };
        let mut branches = Vec::new();
        for key in keys {
            branches.extend(self.segment(&key, &conditions));
        }
        branches
    }

    /// The choices of devices a segment gives, each joined to the rule's other conditions.
    fn segment(&self, key: &str, conditions: &[Condition]) -> Vec<(Option<String>, Selects)> {
        let named = format!("segment {key}");
        let Some(segments) = &self.segments else {
            return vec![(
                Some(named),
                Selects::NoEqual(format!(
                    "the segment \"{key}\", whose rules and keys the flags do not hold: give \
                     them with --segments"
                )),
            )];
        };
        let Some(segment) = segments.get(key) else {
            return vec![(
                Some(named),
                Selects::NoEqual(format!("the segment \"{key}\", which the segments lack")),
            )];
        };
        let whole = |what: &str| {
            vec![(
                Some(named.clone()),
                Selects::NoEqual(format!("the segment \"{key}\", {what}")),
            )]
        };
        if segment.unbounded {
            return whole("a big segment, whose members the API does not answer");
        }
        let excluded = !segment.excluded.is_empty()
            || segment.excluded_contexts.iter().any(|target| !target.values.is_empty());
        if excluded {
            return whole("which excludes keys");
        }
        let mut branches = Vec::new();
        let included: Vec<String> = segment
            .included
            .iter()
            .filter(|_| self.context_kind == USER)
            .chain(
                segment
                    .included_contexts
                    .iter()
                    .filter(|target| target.context_kind.as_deref().unwrap_or(USER) == self.context_kind)
                    .flat_map(|target| &target.values),
            )
            .cloned()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if !included.is_empty() {
            let branch = Some(format!("{named}, its included keys"));
            branches.push(if conditions.is_empty() {
                (branch, Selects::Devices(included))
            } else {
                (
                    branch,
                    Selects::NoEqual(format!(
                        "the included keys of the segment \"{key}\" beside other clauses"
                    )),
                )
            });
        }
        for (index, rule) in segment.rules.iter().enumerate() {
            let branch = Some(format!("{named}, rule {}", index + 1));
            if rule.weight.is_some() {
                branches.push((
                    branch,
                    Selects::NoEqual(format!(
                        "a rule of the segment \"{key}\" that takes a share of its contexts"
                    )),
                ));
                continue;
            }
            let mut all = conditions.to_vec();
            let mut why = None;
            for clause in &rule.clauses {
                if clause.op == "segmentMatch" {
                    why = Some(format!("a segment in the segment \"{key}\""));
                    break;
                }
                if self.is_key(clause) {
                    why = Some(format!("a clause on key in the segment \"{key}\""));
                    break;
                }
                match self.condition(clause) {
                    Ok(more) => all.extend(more),
                    Err(what) => {
                        why = Some(what);
                        break;
                    }
                }
            }
            branches.push((
                branch,
                match why {
                    Some(why) => Selects::NoEqual(why),
                    None => Selects::Conditions {
                        any: false,
                        conditions: all,
                    },
                },
            ));
        }
        branches
    }

    /// Whether the clause tests the key of the device's context kind.
    fn is_key(&self, clause: &Clause) -> bool {
        clause.attribute == "key"
            && clause.context_kind.as_deref().unwrap_or(USER) == self.context_kind
    }

    /// The conditions that say what the clause says, or why IoF has none.
    fn condition(&self, clause: &Clause) -> Result<Vec<Condition>, String> {
        let attribute = clause.attribute.as_str();
        let op = clause.op.as_str();
        let shown = format!(
            "the clause {attribute} {}{op}",
            if clause.negate { "not " } else { "" }
        );
        let kind = clause.context_kind.as_deref().unwrap_or(USER);
        if kind != self.context_kind {
            return Err(format!("{shown}, on the context kind \"{kind}\""));
        }
        match attribute {
            "key" => return Err(format!("{shown}, beside other clauses")),
            "kind" => return Err(shown),
            _ => {}
        }
        let values = strings(&clause.values).map_err(|what| format!("{shown}, with {what}"))?;
        let field = match &self.firmware_version {
            Some(name) if name == attribute => "firmware.version".to_owned(),
            _ => attribute.to_owned(),
        };
        let test = match (op, clause.negate) {
            ("in", negate) => match (values.as_slice(), negate) {
                ([one], false) => Test::Equals(one.clone()),
                ([one], true) => Test::NotEquals(one.clone()),
                (_, false) => Test::In(values),
                (_, true) => Test::NotIn(values),
            },
            ("startsWith", false) => Test::StartsWith(values),
            ("semVerLessThan", negate) => {
                if values.iter().any(|value| !is_version(value)) {
                    return Err(format!("{shown}, with a value that is not a version"));
                }
                // Below any of them is below the highest; at least each is at least it.
                let Some(highest) = values
                    .iter()
                    .max_by(|a, b| version_order(a, b))
                    .cloned()
                else {
                    return Err(format!("{shown}, with no value"));
                };
                if negate {
                    Test::AtLeast(highest)
                } else {
                    Test::Below(highest)
                }
            }
            _ => return Err(shown),
        };
        Ok(vec![Condition { field, test }])
    }
}

/// The kinds of staged rollout a part of a flag configures, by the member that does.
fn staged(rest: &BTreeMap<String, Value>) -> Vec<&'static str> {
    [
        ("progressiveRolloutConfig", "progressive"),
        ("guardedRolloutConfig", "guarded"),
    ]
    .into_iter()
    .filter(|(member, _)| rest.get(*member).is_some_and(|value| !value.is_null()))
    .map(|(_, what)| what)
    .collect()
}

/// The values as text, or what of them is not.
fn strings(values: &[Value]) -> Result<Vec<String>, String> {
    if values.is_empty() {
        return Err("no value".to_owned());
    }
    values
        .iter()
        .map(|value| match value {
            Value::String(text) => Ok(text.clone()),
            other => Err(format!("the value {other}, which is not text")),
        })
        .collect()
}

#[cfg(test)]
mod tests;
