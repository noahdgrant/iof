//! Firebase Remote Config: a client template, from its file or from its REST API with a
//! service account (IOF-378, IOF-384). docs/migrate-from-firebase-remote-config.md says what
//! it carries.
//!
//! Only BOOLEAN parameters are flags. Remote Config lists a template's conditions by
//! priority and gives a parameter the value of the first true condition it has a value
//! for, so a parameter's conditional values are its rules in the order of the conditions.

mod expression;

use std::collections::{BTreeMap, BTreeSet};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use clap::{Arg, ArgGroup, Command};
use reqwest::Url;
use serde::Deserialize;
use serde_json::json;

use self::expression::Shape;
use crate::Error;
use crate::convert::model::{Flag, Holdings, Kind, Note, Rule, Selects, Serve};
use crate::convert::source::Secret;
use crate::convert::{Credential, Given, Reading, Source};

pub(super) static SOURCE: &dyn Source = &FirebaseRemoteConfig;

/// The service account's key file, which Google names with this variable.
const SERVICE_ACCOUNT: Credential = Credential {
    option: "service-account-file",
    variable: "GOOGLE_APPLICATION_CREDENTIALS",
    what: "service account's key",
};

/// Remote Config's REST API.
const API: &str = "https://firebaseremoteconfig.googleapis.com";

/// The scope that reads a template.
const SCOPE: &str = "https://www.googleapis.com/auth/firebase.remoteconfig";

/// Google's token endpoint, for a key file that names none.
const TOKEN_URI: &str = "https://oauth2.googleapis.com/token";

/// How long the token the key signs for lasts, in seconds: Google's longest.
const LIFETIME: u64 = 3600;

struct FirebaseRemoteConfig;

impl Source for FirebaseRemoteConfig {
    fn name(&self) -> &'static str {
        "firebase-remote-config"
    }

    fn command(&self) -> Command {
        Command::new("firebase-remote-config")
            .about("Convert a Firebase Remote Config template, from its file or its REST API")
            .after_help(
                "Example:\n  iof convert firebase-remote-config remote-config.json > fleet.json\n  \
                 GOOGLE_APPLICATION_CREDENTIALS=key.json iof convert firebase-remote-config \
                 --project my-fleet > fleet.json\n\n\
                 docs/migrate-from-firebase-remote-config.md in IoF's repository says what it \
                 carries.",
            )
            .arg(Arg::new("file").value_name("FILE").help(
                "The template, as the console's \"Download current config file\" or \
                 firebase remoteconfig:get writes it, or - to read standard input",
            ))
            .arg(
                Arg::new("project")
                    .long("project")
                    .value_name("ID")
                    .help("Read the client template of this Firebase project from the REST API, not a file"),
            )
            .group(ArgGroup::new("from").args(["file", "project"]).required(true))
            .arg(
                Arg::new("url")
                    .long("url")
                    .value_name("URL")
                    .requires("project")
                    .help(format!("The REST API's address, {API} unless given")),
            )
            .arg(
                Arg::new("firmware-version-field")
                    .long("firmware-version-field")
                    .value_name("ELEMENT")
                    .value_parser(["app.version", "app.build"])
                    .help(
                        "The element that holds the device's firmware version, written as IoF's \
                         firmware.version. Without it, both are fields you supply",
                    ),
            )
            .arg(SERVICE_ACCOUNT.file_arg().requires("project"))
    }

    fn read<'a>(&'a self, given: &'a Given) -> Reading<'a> {
        Box::pin(async move {
            let template = match given.text("project") {
                Some(project) => from_api(given, project).await?,
                None => serde_json::from_str(&given.read_file("file")?).map_err(|error| {
                    Error::CannotRun(format!(
                        "the file is not a Remote Config template: {error}"
                    ))
                })?,
            };
            Ok(holdings(&template, given.text("firmware-version-field")))
        })
    }
}

/// The project's client template, from the REST API.
async fn from_api(given: &Given, project: &str) -> Result<Template, Error> {
    let token = access_token(given).await?;
    let api = given
        .api(given.text("url").unwrap_or(API))?
        .secret_header("authorization", &token)?;
    let project: String = project
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    let template = api.get(&format!("v1/projects/{project}/remoteConfig")).await?;
    serde_json::from_value(template).map_err(|error| {
        Error::CannotRun(format!(
            "what Remote Config answered is not a template: {error}"
        ))
    })
}

/// A service account's key file, of the members read here.
#[derive(Deserialize)]
struct ServiceAccount {
    client_email: String,
    private_key: String,
    #[serde(default)]
    private_key_id: Option<String>,
    #[serde(default)]
    token_uri: Option<String>,
}

/// `Bearer` and an access token, which the service account's key signs for.
async fn access_token(given: &Given) -> Result<Secret, Error> {
    let key = given.credential_file(&SERVICE_ACCOUNT)?;
    // serde's message can quote a value, so it is not shown.
    let account: ServiceAccount = serde_json::from_str(key.expose()).map_err(|_| {
        Error::CannotRun(
            "the service account's key is not a key file: it needs client_email and \
             private_key"
                .to_owned(),
        )
    })?;
    let token_uri = account.token_uri.as_deref().unwrap_or(TOKEN_URI);
    let url = Url::parse(token_uri)
        .map_err(|_| Error::CannotRun(format!("the key's token_uri \"{token_uri}\" is not a URL")))?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let assertion = assertion(&account, token_uri, now)?;
    let answer = given
        .api(&url.origin().ascii_serialization())?
        .post_form(
            url.path(),
            &[
                ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
                ("assertion", &assertion),
            ],
        )
        .await?;
    let token = answer["access_token"].as_str().ok_or_else(|| {
        Error::CannotRun(format!("{token_uri} answered no access_token"))
    })?;
    Ok(Secret::new(format!("Bearer {token}")))
}

/// The JSON Web Token, signed with the account's key, that Google's token endpoint takes
/// for an access token.
fn assertion(account: &ServiceAccount, token_uri: &str, now: u64) -> Result<String, Error> {
    let mut header = json!({"alg": "RS256", "typ": "JWT"});
    if let Some(id) = &account.private_key_id {
        header["kid"] = json!(id);
    }
    let claims = json!({
        "iss": account.client_email,
        "scope": SCOPE,
        "aud": token_uri,
        "iat": now,
        "exp": now + LIFETIME,
    });
    let signed = format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(header.to_string()),
        URL_SAFE_NO_PAD.encode(claims.to_string())
    );
    let not_a_key = || {
        Error::CannotRun(
            "the service account's private_key is not an RSA key in PEM".to_owned(),
        )
    };
    let pem: String = account
        .private_key
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("-----"))
        .collect();
    let der = STANDARD.decode(pem).map_err(|_| not_a_key())?;
    let key = ring::signature::RsaKeyPair::from_pkcs8(&der).map_err(|_| not_a_key())?;
    let mut signature = vec![0; key.public().modulus_len()];
    key.sign(
        &ring::signature::RSA_PKCS1_SHA256,
        &ring::rand::SystemRandom::new(),
        signed.as_bytes(),
        &mut signature,
    )
    .map_err(|_| Error::CannotRun("cannot sign with the service account's key".to_owned()))?;
    Ok(format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature)))
}

/// A client template, of the members read here. Remote Config adds members over time, so
/// one this does not know is passed over.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Template {
    /// By priority, the first first.
    #[serde(default)]
    conditions: Vec<Condition>,
    #[serde(default)]
    parameters: BTreeMap<String, Parameter>,
    #[serde(default)]
    parameter_groups: BTreeMap<String, ParameterGroup>,
}

#[derive(Deserialize)]
struct Condition {
    name: String,
    expression: String,
}

#[derive(Deserialize)]
struct ParameterGroup {
    #[serde(default)]
    parameters: BTreeMap<String, Parameter>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Parameter {
    #[serde(default)]
    default_value: Option<Value>,
    #[serde(default)]
    conditional_values: BTreeMap<String, Value>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    value_type: Option<String>,
}

/// One of a parameter's values: one of its members is set.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Value {
    #[serde(default)]
    value: Option<String>,
    #[serde(default)]
    use_in_app_default: Option<bool>,
    #[serde(default)]
    rollout_value: Option<RolloutValue>,
    #[serde(default)]
    experiment_value: Option<serde_json::Value>,
    #[serde(default)]
    personalization_value: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct RolloutValue {
    #[serde(default)]
    value: String,
    #[serde(default)]
    percent: f64,
}

/// What the template holds. `firmware` is the element read as `firmware.version`.
fn holdings(template: &Template, firmware: Option<&str>) -> Holdings {
    let seeds = shared_seeds(template);
    let conditions: Vec<(&str, Result<Shape, String>)> = template
        .conditions
        .iter()
        .map(|condition| {
            let shape = expression::shape(&condition.expression, firmware, &seeds);
            (condition.name.as_str(), shape)
        })
        .collect();
    let mut parameters: BTreeMap<&str, &Parameter> = BTreeMap::new();
    for group in template.parameter_groups.values() {
        parameters.extend(group.parameters.iter().map(|(k, v)| (k.as_str(), v)));
    }
    parameters.extend(template.parameters.iter().map(|(k, v)| (k.as_str(), v)));
    let mut holdings = Holdings::default();
    for (name, parameter) in parameters {
        let flag = flag(name, parameter, &conditions, &mut holdings);
        holdings.flags.push(flag);
    }
    holdings
}

/// The seeds of `percent('seed')` that more than one condition names: such conditions split
/// devices together, which IoF can't.
fn shared_seeds(template: &Template) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    let mut shared = BTreeSet::new();
    for condition in &template.conditions {
        for seed in expression::seeds(&condition.expression) {
            if !seen.insert(seed.clone()) {
                shared.insert(seed);
            }
        }
    }
    shared
}

fn flag(
    name: &str,
    parameter: &Parameter,
    conditions: &[(&str, Result<Shape, String>)],
    holdings: &mut Holdings,
) -> Flag {
    let mut flag = Flag {
        name: name.to_owned(),
        description: parameter
            .description
            .clone()
            .filter(|text| !text.is_empty()),
        kind: Kind::OnOff,
        rules: Vec::new(),
        default: Some(Serve::Off),
        devices: Vec::new(),
    };
    let value_type = parameter.value_type.as_deref().unwrap_or("STRING");
    if value_type != "BOOLEAN" {
        flag.kind = Kind::Other(format!(
            "its value type is {value_type}, whose values are not on and off"
        ));
        return flag;
    }
    let default = match &parameter.default_value {
        None => {
            holdings.gaps.push(Note {
                flag: Some(name.to_owned()),
                detail: "it has no default value, so an app gets the default built into it, \
                         which the template does not hold: it is written as off"
                    .to_owned(),
            });
            Serve::Off
        }
        Some(value) => match serve(value, name, &mut holdings.warnings) {
            Ok(serve) => serve,
            Err(what) => {
                holdings.gaps.push(Note {
                    flag: Some(name.to_owned()),
                    detail: format!("its default value is {what}, so it is written as off"),
                });
                Serve::Off
            }
        },
    };
    flag.default = Some(default);
    // A condition that is only a percentage, serving true where the default is false, is
    // that share of every device.
    let mut share_taken = false;
    for (condition, shape) in conditions {
        let Some(value) = parameter.conditional_values.get(*condition) else {
            continue;
        };
        let name = (*condition).to_owned();
        let served = serve(value, &flag.name, &mut holdings.warnings);
        let (selects, serves) = match (shape, served) {
            (Err(what), served) => (
                Selects::NoEqual(what.clone()),
                served.unwrap_or(Serve::Off),
            ),
            (Ok(_), Err(what)) => (Selects::NoEqual(what), Serve::Off),
            (Ok(shape), Ok(served)) => match shape.percent {
                None => (shape.selects(), served),
                Some(_) if served != Serve::On => (
                    Selects::NoEqual(format!(
                        "a percent condition that serves {}",
                        if served == Serve::Off {
                            "false"
                        } else {
                            "a rollout"
                        }
                    )),
                    served,
                ),
                Some(share) if shape.is_share() => {
                    let share = whole(share, &flag.name, &mut holdings.warnings);
                    if default == Serve::Off && !share_taken {
                        share_taken = true;
                        flag.default = Some(Serve::Percent(share));
                        continue;
                    }
                    (
                        Selects::NoEqual(
                            "a percent condition alone, which IoF carries only as the share \
                             of every device on a parameter whose default is false, once"
                                .to_owned(),
                        ),
                        Serve::On,
                    )
                }
                Some(share) => (
                    shape.selects(),
                    Serve::Percent(whole(share, &flag.name, &mut holdings.warnings)),
                ),
            },
        };
        flag.rules.push(Rule {
            name,
            selects,
            serves,
        });
    }
    for condition in parameter.conditional_values.keys() {
        if conditions.iter().all(|(name, _)| name != condition) {
            flag.rules.push(Rule {
                name: condition.clone(),
                selects: Selects::NoEqual("a condition the template does not define".to_owned()),
                serves: Serve::Off,
            });
        }
    }
    let mut served: Vec<Serve> = flag
        .rules
        .iter()
        .filter(|rule| !matches!(rule.selects, Selects::NoEqual(_)))
        .map(|rule| rule.serves)
        .collect();
    served.dedup();
    if served.len() > 1 {
        holdings.warnings.push(Note {
            flag: Some(flag.name.clone()),
            detail: "its conditions set it differently: a device in groups that disagree gets \
                     off in IoF, where Remote Config gave it the first true condition's value"
                .to_owned(),
        });
    }
    flag
}

/// What `value` serves, or what it is when IoF has no equal for it.
fn serve(value: &Value, flag: &str, warnings: &mut Vec<Note>) -> Result<Serve, String> {
    if let Some(text) = &value.value {
        return boolean(text)
            .map(|on| if on { Serve::On } else { Serve::Off })
            .ok_or_else(|| {
                format!("the value \"{text}\", which an app reads as neither true nor false")
            });
    }
    if value.use_in_app_default == Some(true) {
        return Err("the app's own default, which the template does not hold".to_owned());
    }
    if let Some(rollout) = &value.rollout_value {
        return match boolean(&rollout.value) {
            Some(true) if (0.0..=100.0).contains(&rollout.percent) => {
                Ok(Serve::Percent(whole(rollout.percent, flag, warnings)))
            }
            Some(true) => Err(format!("a rollout to {}%", rollout.percent)),
            _ => Err(format!(
                "a rollout that serves \"{}\", not true",
                rollout.value
            )),
        };
    }
    if value.experiment_value.is_some() {
        return Err("an A/B test's variants, which serve some devices true and others false"
            .to_owned());
    }
    if value.personalization_value.is_some() {
        return Err("a personalization's values".to_owned());
    }
    Err("no value".to_owned())
}

/// Whether an app reads `text` as true or false, as Remote Config's Android SDK does, or
/// `None` when it reads it as neither.
fn boolean(text: &str) -> Option<bool> {
    match text.to_ascii_lowercase().as_str() {
        "true" | "t" | "yes" | "y" | "on" | "1" => Some(true),
        "false" | "f" | "no" | "n" | "off" | "0" | "" => Some(false),
        _ => None,
    }
}

/// The percentage `share`, from 0 to 100, as a whole one: rounded down, with a warning
/// when it was not one.
fn whole(share: f64, flag: &str, warnings: &mut Vec<Note>) -> u8 {
    let rounded = share.clamp(0.0, 100.0).floor();
    if rounded != share {
        warnings.push(Note {
            flag: Some(flag.to_owned()),
            detail: format!(
                "its percentage {share} is rounded down to {rounded}%, as IoF's are whole"
            ),
        });
    }
    rounded as u8
}

#[cfg(test)]
mod tests;
