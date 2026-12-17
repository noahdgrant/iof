//! ConfigCat: one config's config JSON, `config_v6.json`, from a file or downloaded from
//! ConfigCat's CDN with the config's SDK key (IOF-378, IOF-384).
//! docs/migrate-from-configcat.md says what it carries.
//!
//! ConfigCat's targeting rules are first-match, as the shared rules read them: each rule
//! becomes a rule here in its order, its percentage options a percentage, and the setting's
//! own percentage options or default value the default. A segment's conditions join the
//! rule's, and a prerequisite flag whose value is the same for every device is reduced.

use std::collections::BTreeMap;

use clap::{Arg, ArgAction, ArgGroup, Command};
use serde::Deserialize;
use serde_json::Value;

use crate::Error;
use crate::convert::model::{
    Condition, DeviceState, Flag, Holdings, Kind, Note, Rule, Selects, Serve, Test,
};
use crate::convert::{Credential, Given, Reading, Source};

pub(super) static SOURCE: &dyn Source = &ConfigCat;

/// The SDK key of the config and environment to convert.
const SDK_KEY: Credential = Credential {
    option: "sdk-key-file",
    variable: "CONFIGCAT_SDK_KEY",
    what: "ConfigCat SDK key",
};

/// ConfigCat's global CDN, where its SDKs download a config JSON from first.
const CDN: &str = "https://cdn-global.configcat.com";

/// The user attribute ConfigCat's SDKs fill with the user's ID: here, the device's.
const IDENTIFIER: &str = "Identifier";

/// How many times a download follows the config JSON to another CDN, as ConfigCat's SDKs
/// do for data governance.
const REDIRECTS: usize = 2;

struct ConfigCat;

impl Source for ConfigCat {
    fn name(&self) -> &'static str {
        "configcat"
    }

    fn command(&self) -> Command {
        Command::new("configcat")
            .about(
                "Convert a ConfigCat config's config JSON, from a file or downloaded with its \
                 SDK key",
            )
            .after_help(
                "Example:\n  iof convert configcat config_v6.json > fleet.json\n  \
                 CONFIGCAT_SDK_KEY=... iof convert configcat --download > fleet.json\n\n\
                 docs/migrate-from-configcat.md in IoF's repository says what it carries.",
            )
            .arg(
                Arg::new("file")
                    .value_name("FILE")
                    .help("The config JSON, config_v6.json, or - to read standard input"),
            )
            .arg(
                Arg::new("download")
                    .long("download")
                    .action(ArgAction::SetTrue)
                    .help(
                        "Download the config JSON of the SDK key's config and environment, \
                         not read a file",
                    ),
            )
            .group(
                ArgGroup::new("from")
                    .args(["file", "download"])
                    .required(true),
            )
            .arg(
                Arg::new("url")
                    .long("url")
                    .value_name("URL")
                    .requires("download")
                    .help(
                        "Download from this base URL, such as a ConfigCat Proxy's or \
                         https://cdn-eu.configcat.com. Without it, ConfigCat's global CDN",
                    ),
            )
            .arg(
                Arg::new("firmware-version-attribute")
                    .long("firmware-version-attribute")
                    .value_name("NAME")
                    .help(
                        "The user attribute that holds the device's firmware version, such as \
                         AppVersion, written as IoF's firmware.version",
                    ),
            )
            .arg(SDK_KEY.arg().requires("download"))
    }

    fn read<'a>(&'a self, given: &'a Given) -> Reading<'a> {
        Box::pin(async move {
            let config = if given.matches.get_flag("download") {
                download(given).await?
            } else {
                parse(&given.read_file("file")?)?
            };
            let firmware = given.text("firmware-version-attribute");
            Ok(read(&config, firmware))
        })
    }
}

/// The config JSON from the CDN, following it to another as ConfigCat's SDKs do: always
/// when the CDN is ConfigCat's, and only when the config JSON forces it otherwise.
async fn download(given: &Given) -> Result<Config, Error> {
    let key = given.credential(&SDK_KEY)?;
    let chosen = given.text("url");
    let mut base = chosen.unwrap_or(CDN).trim_end_matches('/').to_owned();
    let path = format!("configuration-files/{}/config_v6.json", key.expose());
    let mut redirects = 0;
    loop {
        let api = given.api(&base)?.hiding(&key);
        let config: Config = serde_json::from_value(api.get(&path).await?).map_err(|error| {
            Error::CannotRun(format!(
                "the config JSON {base} answered is not ConfigCat's: {error}"
            ))
        })?;
        let Some(preferences) = &config.p else {
            return Ok(config);
        };
        let next = preferences.u.trim_end_matches('/');
        let follow = match preferences.r {
            1 => chosen.is_none(),
            2 => true,
            _ => false,
        };
        if next.is_empty() || next == base || !follow {
            return Ok(config);
        }
        if redirects == REDIRECTS {
            return Err(Error::CannotRun(format!(
                "the config JSON sent the download on to {next} after {REDIRECTS} other CDNs: \
                 give the CDN its data governance names with --url"
            )));
        }
        redirects += 1;
        base = next.to_owned();
    }
}

fn parse(text: &str) -> Result<Config, Error> {
    serde_json::from_str(text)
        .map_err(|error| Error::CannotRun(format!("the config JSON is not ConfigCat's: {error}")))
}

/// A config JSON, `config_v6.json`, of the members read here. The salt is passed over:
/// the hashed comparators' values can't be read back with it.
#[derive(Deserialize)]
struct Config {
    #[serde(default)]
    p: Option<Preferences>,
    /// The segments, which a segment condition names by their index.
    #[serde(default)]
    s: Vec<Segment>,
    /// The settings by their keys.
    #[serde(default)]
    f: BTreeMap<String, Setting>,
}

#[derive(Deserialize)]
struct Preferences {
    /// The redirect mode: 0 none, 1 should, 2 force.
    #[serde(default)]
    r: u8,
    /// The base URL to download from.
    #[serde(default)]
    u: String,
}

#[derive(Deserialize)]
struct Segment {
    n: String,
    #[serde(default)]
    r: Vec<UserCondition>,
}

#[derive(Deserialize)]
struct Setting {
    /// Its type: 0 boolean, 1 text, 2 whole number, 3 decimal number.
    t: u8,
    /// The attribute its percentage options go by, `Identifier` when absent.
    #[serde(default)]
    a: Option<String>,
    #[serde(default)]
    r: Vec<TargetingRule>,
    #[serde(default)]
    p: Vec<PercentageOption>,
    /// Its default value.
    v: Value,
}

#[derive(Deserialize)]
struct TargetingRule {
    #[serde(default)]
    c: Vec<ConditionUnion>,
    /// The value it serves, or else
    #[serde(default)]
    s: Option<Served>,
    /// its percentage options.
    #[serde(default)]
    p: Option<Vec<PercentageOption>>,
}

#[derive(Deserialize)]
struct Served {
    v: Value,
}

#[derive(Deserialize)]
struct PercentageOption {
    p: f64,
    v: Value,
}

#[derive(Deserialize)]
struct ConditionUnion {
    #[serde(default)]
    u: Option<UserCondition>,
    #[serde(default)]
    s: Option<SegmentCondition>,
    #[serde(default)]
    p: Option<Prerequisite>,
}

#[derive(Deserialize)]
struct UserCondition {
    a: String,
    c: u8,
    #[serde(default)]
    s: Option<String>,
    #[serde(default)]
    l: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct SegmentCondition {
    /// The segment's index.
    s: usize,
    /// 0 is in the segment, 1 not in it.
    c: u8,
}

#[derive(Deserialize)]
struct Prerequisite {
    /// The other setting's key.
    f: String,
    /// 0 equals, 1 not equals.
    c: u8,
    v: Value,
}

/// What `config` holds, with the user attribute `firmware` read as `firmware.version`.
fn read(config: &Config, firmware: Option<&str>) -> Holdings {
    let reader = Reader { config, firmware };
    let mut holdings = Holdings::default();
    for (key, setting) in &config.f {
        let flag = reader.flag(key, setting, &mut holdings.warnings);
        holdings.flags.push(flag);
    }
    holdings
}

struct Reader<'a> {
    config: &'a Config,
    /// The user attribute read as `firmware.version`.
    firmware: Option<&'a str>,
}

/// One part a rule's match is the AND of.
#[derive(Debug, Clone, PartialEq)]
enum Part {
    Field(Condition),
    /// The device's ID is one of these.
    Devices(Vec<String>),
}

/// What a rule's conditions select.
enum Match {
    /// The devices that meet any of these, each the AND of its parts. A branch with no
    /// parts is every device.
    Branches(Vec<Vec<Part>>),
    /// No device: a prerequisite that is never met.
    Never,
}

impl Reader<'_> {
    fn flag(&self, key: &str, setting: &Setting, warnings: &mut Vec<Note>) -> Flag {
        let mut flag = Flag {
            name: key.to_owned(),
            description: None,
            kind: Kind::OnOff,
            rules: Vec::new(),
            default: None,
            devices: Vec::new(),
        };
        if setting.t != 0 {
            flag.kind = Kind::Other(match setting.t {
                1 => "it is a text setting, whose values are text".to_owned(),
                2 => "it is a whole number setting, whose values are numbers".to_owned(),
                3 => "it is a decimal number setting, whose values are numbers".to_owned(),
                other => format!("it is of the setting type {other}, which is not on and off"),
            });
            return flag;
        }
        let mut percentages = false;
        let mut everyone = None;
        for (index, rule) in setting.r.iter().enumerate() {
            let name = format!("targeting rule {}", index + 1);
            let serves = match (&rule.s, &rule.p) {
                (Some(served), _) => serve(&served.v),
                (None, Some(options)) => {
                    percentages = true;
                    share(key, &format!("{name}'s percentage options"), options, warnings)
                }
                (None, None) => Serve::Off,
            };
            match self.conditions(key, &rule.c) {
                Err(what) => flag.rules.push(Rule {
                    name,
                    selects: Selects::NoEqual(what),
                    serves,
                }),
                Ok(Match::Never) => {}
                Ok(Match::Branches(branches)) => {
                    if branches.iter().any(Vec::is_empty) {
                        // Every device meets it, so no later rule and no default is reached.
                        everyone = Some(serves);
                        break;
                    }
                    let count = branches.len();
                    for (n, branch) in branches.into_iter().enumerate() {
                        let name = if count == 1 {
                            name.clone()
                        } else {
                            format!("{name}, branch {} of {count}", n + 1)
                        };
                        flag.rules.push(Rule {
                            name,
                            selects: selects(branch),
                            serves,
                        });
                    }
                }
            }
        }
        flag.default = Some(match everyone {
            Some(serves) => serves,
            None if !setting.p.is_empty() => {
                percentages = true;
                share(key, "its percentage options", &setting.p, warnings)
            }
            None => serve(&setting.v),
        });
        // The device ID lists ahead of every other rule are each device's own setting, which
        // takes precedence over every group as the first rule did.
        while let Some(Rule {
            selects: Selects::Devices(ids),
            serves: Serve::On | Serve::Off,
            ..
        }) = flag.rules.first()
        {
            let on = flag.rules[0].serves == Serve::On;
            flag.devices
                .extend(ids.iter().map(|id| DeviceState { id: id.clone(), on }));
            flag.rules.remove(0);
        }
        let attribute = setting.a.as_deref().unwrap_or(IDENTIFIER);
        if percentages && attribute != IDENTIFIER {
            warnings.push(Note {
                flag: Some(key.to_owned()),
                detail: format!(
                    "its percentage options go by the attribute \"{attribute}\", which keeps \
                     devices with the same value together and passes over a device without \
                     it, where IoF's percentage places each device alone"
                ),
            });
        }
        flag
    }

    /// What the rule's conditions, joined by AND, select, or why IoF has no equal for them.
    fn conditions(&self, key: &str, conditions: &[ConditionUnion]) -> Result<Match, String> {
        let mut branches: Vec<Vec<Part>> = vec![Vec::new()];
        for condition in conditions {
            match (&condition.u, &condition.s, &condition.p) {
                (Some(user), None, None) => {
                    let part = self.user(user)?;
                    branches.iter_mut().for_each(|branch| branch.push(part.clone()));
                }
                (None, Some(segment), None) => {
                    let found = self
                        .config
                        .s
                        .get(segment.s)
                        .ok_or_else(|| format!("the segment {}, which the config lacks", segment.s))?;
                    match segment.c {
                        0 => {
                            for user in &found.r {
                                let part = self.user(user).map_err(|what| {
                                    format!("the segment \"{}\": {what}", found.n)
                                })?;
                                branches.iter_mut().for_each(|branch| branch.push(part.clone()));
                            }
                        }
                        1 => {
                            // Not all of them is any one of them not met: a branch for each.
                            let negated = found
                                .r
                                .iter()
                                .map(|user| self.negated(user))
                                .collect::<Result<Vec<_>, _>>()
                                .map_err(|what| {
                                    format!("IS NOT IN SEGMENT \"{}\": {what}", found.n)
                                })?;
                            if negated.is_empty() {
                                return Err(format!(
                                    "IS NOT IN SEGMENT \"{}\", which has no conditions",
                                    found.n
                                ));
                            }
                            branches = branches
                                .iter()
                                .flat_map(|branch| {
                                    negated.iter().map(move |part| {
                                        let mut branch = branch.clone();
                                        branch.push(part.clone());
                                        branch
                                    })
                                })
                                .collect();
                        }
                        other => return Err(format!("the segment comparator {other}")),
                    }
                }
                (None, None, Some(prerequisite)) => {
                    if !self.prerequisite(key, prerequisite)? {
                        return Ok(Match::Never);
                    }
                }
                _ => return Err("a condition ConfigCat's config JSON does not define".to_owned()),
            }
        }
        Ok(Match::Branches(branches.into_iter().map(ranges).collect()))
    }

    /// The part the user condition says, or why IoF has none.
    fn user(&self, user: &UserCondition) -> Result<Part, String> {
        let attribute = user.a.as_str();
        let shown = format!("{attribute} {}", comparator(user.c));
        if (16..=27).contains(&user.c) {
            return Err(format!(
                "{shown}, whose values the config JSON holds only as salted hashes"
            ));
        }
        let list = || user.l.clone().unwrap_or_default();
        let text = || user.s.clone().unwrap_or_default();
        if attribute == IDENTIFIER {
            return match user.c {
                0 => Ok(Part::Devices(list())),
                28 => Ok(Part::Devices(vec![text()])),
                _ => Err(format!("{shown}, on the device's ID, which no field holds")),
            };
        }
        let test = match user.c {
            0 => one_of(list(), false),
            1 => one_of(list(), true),
            28 => Test::Equals(text()),
            29 => Test::NotEquals(text()),
            30 => Test::StartsWith(list()),
            // ConfigCat trims a version before it compares it.
            6 => Test::Below(text().trim().to_owned()),
            9 => Test::AtLeast(text().trim().to_owned()),
            _ => return Err(shown),
        };
        Ok(Part::Field(Condition {
            field: self.field(attribute),
            test,
        }))
    }

    /// The part a device meets where it does not meet the user condition, for IS NOT IN
    /// SEGMENT, or why IoF has none.
    fn negated(&self, user: &UserCondition) -> Result<Part, String> {
        let flipped = match user.c {
            0 => 1,
            1 => 0,
            28 => 29,
            29 => 28,
            _ => {
                return Err(format!(
                    "{} {}, which has no opposite IoF can test",
                    user.a,
                    comparator(user.c)
                ));
            }
        };
        self.user(&UserCondition {
            a: user.a.clone(),
            c: flipped,
            s: user.s.clone(),
            l: user.l.clone(),
        })
    }

    /// Whether the prerequisite is met, when it is the same for every device: when the
    /// other setting has no targeting rule and no percentage option.
    fn prerequisite(&self, key: &str, prerequisite: &Prerequisite) -> Result<bool, String> {
        let other = &prerequisite.f;
        let found = self
            .config
            .f
            .get(other)
            .filter(|_| other != key)
            .ok_or_else(|| format!("the prerequisite flag \"{other}\", which the config lacks"))?;
        if !found.r.is_empty() || !found.p.is_empty() {
            return Err(format!(
                "the prerequisite flag \"{other}\", whose value is not the same for every device"
            ));
        }
        let equal = found.v == prerequisite.v;
        match prerequisite.c {
            0 => Ok(equal),
            1 => Ok(!equal),
            other => Err(format!("the prerequisite comparator {other}")),
        }
    }

    /// The field an attribute is written as.
    fn field(&self, attribute: &str) -> String {
        if self.firmware == Some(attribute) {
            "firmware.version".to_owned()
        } else {
            attribute.to_owned()
        }
    }
}

/// One value as equals, more as in; or their opposites.
fn one_of(mut values: Vec<String>, negated: bool) -> Test {
    match (values.len(), negated) {
        (1, false) => Test::Equals(values.remove(0)),
        (1, true) => Test::NotEquals(values.remove(0)),
        (_, false) => Test::In(values),
        (_, true) => Test::NotIn(values),
    }
}

/// The branch with `>=` and `<` on one attribute joined into a range.
fn ranges(branch: Vec<Part>) -> Vec<Part> {
    let mut joined: Vec<Part> = Vec::new();
    for part in branch {
        let Part::Field(Condition { field, test }) = &part else {
            joined.push(part);
            continue;
        };
        let range = joined.iter().enumerate().find_map(|(index, earlier)| match earlier {
            Part::Field(Condition {
                field: other,
                test: earlier,
            }) if other == field => match (earlier, test) {
                (Test::AtLeast(min), Test::Below(max)) | (Test::Below(max), Test::AtLeast(min)) => {
                    Some((index, Test::Range(min.clone(), max.clone())))
                }
                _ => None,
            },
            _ => None,
        });
        match range {
            Some((index, range)) => {
                joined[index] = Part::Field(Condition {
                    field: field.clone(),
                    test: range,
                });
            }
            None => joined.push(part),
        }
    }
    joined
}

/// The rule's selection of one branch's parts, none of them empty.
fn selects(branch: Vec<Part>) -> Selects {
    match branch.as_slice() {
        [Part::Devices(ids)] => Selects::Devices(ids.clone()),
        _ if branch.iter().any(|part| matches!(part, Part::Devices(_))) => Selects::NoEqual(
            "the device's ID beside other conditions, which one group can't hold".to_owned(),
        ),
        _ => Selects::Conditions {
            any: false,
            conditions: branch
                .into_iter()
                .filter_map(|part| match part {
                    Part::Field(condition) => Some(condition),
                    Part::Devices(_) => None,
                })
                .collect(),
        },
    }
}

/// What a boolean value serves.
fn serve(value: &Value) -> Serve {
    if value.get("b") == Some(&Value::Bool(true)) {
        Serve::On
    } else {
        Serve::Off
    }
}

/// The share of devices the percentage options turn on, a fraction rounded down, which a
/// warning names with `whose`.
fn share(key: &str, whose: &str, options: &[PercentageOption], warnings: &mut Vec<Note>) -> Serve {
    let on: f64 = options
        .iter()
        .filter(|option| serve(&option.v) == Serve::On)
        .map(|option| option.p)
        .sum();
    let whole = on.clamp(0.0, 100.0).floor();
    if whole != on {
        warnings.push(Note {
            flag: Some(key.to_owned()),
            detail: format!("{whose} turn {on}% on, written as {whole}%"),
        });
    }
    // Whole and from 0 to 100, so it fits.
    Serve::Percent(whole as u8)
}

/// How ConfigCat's dashboard names a user comparator.
fn comparator(number: u8) -> String {
    let name = match number {
        0 => "IS ONE OF",
        1 => "IS NOT ONE OF",
        2 => "CONTAINS ANY OF",
        3 => "NOT CONTAINS ANY OF",
        4 => "IS ONE OF (semver)",
        5 => "IS NOT ONE OF (semver)",
        6 => "< (semver)",
        7 => "<= (semver)",
        8 => "> (semver)",
        9 => ">= (semver)",
        10 => "= (number)",
        11 => "!= (number)",
        12 => "< (number)",
        13 => "<= (number)",
        14 => "> (number)",
        15 => ">= (number)",
        16 => "IS ONE OF (hashed)",
        17 => "IS NOT ONE OF (hashed)",
        18 => "BEFORE (date)",
        19 => "AFTER (date)",
        20 => "EQUALS (hashed)",
        21 => "NOT EQUALS (hashed)",
        22 => "STARTS WITH ANY OF (hashed)",
        23 => "NOT STARTS WITH ANY OF (hashed)",
        24 => "ENDS WITH ANY OF (hashed)",
        25 => "NOT ENDS WITH ANY OF (hashed)",
        26 => "ARRAY CONTAINS ANY OF (hashed)",
        27 => "ARRAY NOT CONTAINS ANY OF (hashed)",
        28 => "EQUALS",
        29 => "NOT EQUALS",
        30 => "STARTS WITH ANY OF",
        31 => "NOT STARTS WITH ANY OF",
        32 => "ENDS WITH ANY OF",
        33 => "NOT ENDS WITH ANY OF",
        34 => "ARRAY CONTAINS ANY OF",
        35 => "ARRAY NOT CONTAINS ANY OF",
        other => return format!("comparator {other}"),
    };
    name.to_owned()
}

#[cfg(test)]
mod tests;
