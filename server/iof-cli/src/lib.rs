//! `iof`, the operator's command-line tool (IOF-44). It has one command for each route of
//! the operator API and calls nothing else, so the two can't drift: see "Operator API" in
//! `design/server/v1.1.md`. What a command prints is the route's answer, described by the
//! server's OpenAPI document (`iof api show`).

use std::thread;
use std::time::Duration;

use clap::{Parser, Subcommand, ValueEnum};
use percent_encoding::percent_decode_str;
use reqwest::blocking::Client as Http;
use reqwest::{Method, StatusCode, Url};
use serde_json::{Value, json};

/// How many times a call that fails for a reason that can pass is made before giving up.
const ATTEMPTS: u32 = 3;

#[derive(Parser)]
#[command(
    name = "iof",
    version,
    about = "Turn flags on and off through an IoF server's operator API",
    after_help = "\
Settings:
  IOF_SERVER  The server's URL, such as https://iof.example.net (or --server)
  IOF_KEY     An operator key. It is read only from the environment, so it never shows in a
              process list

Output:
  A command prints the route's JSON answer on stdout, as the server's OpenAPI document
  (`iof api show`) describes it, and prints nothing when the route answers with no body.
  Errors go to stderr.

Exit codes:
  0  done
  1  the server refused the request
  2  iof could not run: a usage mistake, a missing setting, no answer from the
     server, or a change the server may have applied before its answer failed

Example:
  IOF_SERVER=https://iof.example.net IOF_KEY=... iof flag set dark-mode on --group beta"
)]
pub struct Cli {
    /// The server's URL
    #[arg(long, env = "IOF_SERVER", global = true, hide_env_values = true)]
    pub server: Option<String>,

    #[command(subcommand)]
    pub command: Noun,
}

#[derive(Subcommand)]
pub enum Noun {
    /// Create, set, kill and remove flags
    #[command(subcommand)]
    Flag(FlagVerb),
    /// Create groups and set their devices
    #[command(subcommand)]
    Group(GroupVerb),
    /// List, show and remove devices, and ask one for a full report
    #[command(subcommand)]
    Device(DeviceVerb),
    /// Create and revoke operator and connector keys
    #[command(subcommand)]
    Key(KeyVerb),
    /// Read the change log
    #[command(subcommand, name = "change-log")]
    ChangeLog(ChangeLogVerb),
    /// Read the operator API's OpenAPI document
    #[command(subcommand)]
    Api(ApiVerb),
}

#[derive(Subcommand)]
pub enum FlagVerb {
    /// Create a flag. A name already used is refused
    #[command(after_help = "Example:\n  iof flag new dark-mode --description \"A darker screen\"")]
    New {
        name: String,
        /// What the flag turns on
        #[arg(long, default_value = "")]
        description: String,
    },
    /// Remove a flag with its settings, limits, kill and retries
    #[command(after_help = "Example:\n  iof flag remove dark-mode --yes")]
    Remove {
        name: String,
        /// Confirm the removal
        #[arg(long)]
        yes: bool,
    },
    /// Replace the flag's firmware and hardware limits. With none, the flag has no limits
    #[command(
        after_help = "Example:\n  iof flag limit dark-mode --firmware 2.0.0-rc1 --firmware-range 2.1.0.. --hardware B"
    )]
    Limit {
        name: String,
        /// A firmware version the flag may run on, exactly
        #[arg(long = "firmware", value_name = "VERSION")]
        firmware: Vec<String>,
        /// A range of major.minor.patch versions the flag may run on: MIN..MAX, MIN.. or ..MAX
        #[arg(long = "firmware-range", value_name = "RANGE")]
        firmware_range: Vec<String>,
        /// A hardware revision the flag may run on
        #[arg(long = "hardware", value_name = "REVISION")]
        hardware: Vec<String>,
    },
    /// Set the flag on, off or unset, for all devices, a group or one device
    #[command(after_help = "Example:\n  iof flag set dark-mode on --group beta")]
    Set {
        name: String,
        value: Setting,
        /// Set it for this group instead of all devices
        #[arg(long, conflicts_with = "device")]
        group: Option<String>,
        /// Set it for this device instead of all devices
        #[arg(long)]
        device: Option<String>,
    },
    /// Kill the flag: off on every device, whatever its settings say
    #[command(after_help = "Example:\n  iof flag kill dark-mode")]
    Kill { name: String },
    /// Lift the kill. Unless the server keeps settings on lift, this clears the flag's settings
    #[command(after_help = "Example:\n  iof flag lift dark-mode --yes")]
    Lift {
        name: String,
        /// Confirm the lift
        #[arg(long)]
        yes: bool,
    },
    /// Retry the flag on one device, or on every device that reverted it
    #[command(after_help = "Example:\n  iof flag retry dark-mode --device sensor-17")]
    Retry {
        name: String,
        /// Retry on this device only
        #[arg(long)]
        device: Option<String>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Setting {
    On,
    Off,
    Unset,
}

#[derive(Subcommand)]
pub enum GroupVerb {
    /// Create a group
    #[command(after_help = "Example:\n  iof group new beta")]
    New { name: String },
    /// Replace the group's devices. With none, the group is emptied
    #[command(after_help = "Example:\n  iof group set beta sensor-17 sensor-18")]
    Set { name: String, devices: Vec<String> },
}

#[derive(Subcommand)]
pub enum DeviceVerb {
    /// List every device that has checked in
    #[command(after_help = "Example:\n  iof device list")]
    List,
    /// Show one device: versions, key IDs, each flag's state and pending changes
    #[command(after_help = "Example:\n  iof device show sensor-17")]
    Show { id: String },
    /// Remove a device with its settings and group membership
    #[command(after_help = "Example:\n  iof device remove sensor-17 --yes")]
    Remove {
        id: String,
        /// Confirm the removal
        #[arg(long)]
        yes: bool,
    },
    /// Ask the device for a full report at its next check-in
    #[command(after_help = "Example:\n  iof device report sensor-17")]
    Report { id: String },
}

#[derive(Clone, Copy, ValueEnum)]
pub enum KeyKind {
    Operator,
    Connector,
}

#[derive(Subcommand)]
pub enum KeyVerb {
    /// Create a key. The key is printed once and never again
    #[command(after_help = "Example:\n  iof key new bridge connector")]
    New { name: String, kind: KeyKind },
    /// Revoke a key, after which it is refused
    #[command(after_help = "Example:\n  iof key revoke 3 --yes")]
    Revoke {
        id: String,
        /// Confirm the revocation
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
pub enum ChangeLogVerb {
    /// Show every change, oldest first
    #[command(after_help = "Example:\n  iof change-log show")]
    Show,
}

#[derive(Subcommand)]
pub enum ApiVerb {
    /// Show the operator API's OpenAPI document
    #[command(after_help = "Example:\n  iof api show")]
    Show,
}

/// Why a command did not do what was asked.
#[derive(Debug, PartialEq)]
pub enum Error {
    /// The server answered with an error. Exit 1.
    Refused { status: u16, message: String },
    /// The command could not run, the server could not be reached, or a change may have
    /// been applied before its answer failed. Exit 2.
    CannotRun(String),
}

impl Error {
    pub fn exit_code(&self) -> u8 {
        match self {
            Error::Refused { .. } => 1,
            Error::CannotRun(_) => 2,
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Refused { status, message } => {
                write!(
                    formatter,
                    "the server refused the request ({status}): {message}"
                )
            }
            Error::CannotRun(message) => formatter.write_str(message),
        }
    }
}

/// A call to the operator API: the method, the path's segments after `/v1`, and the body.
struct Call {
    method: Method,
    path: Vec<String>,
    body: Option<Value>,
}

impl Call {
    fn new(method: Method, path: &[&str]) -> Self {
        Self {
            method,
            path: path.iter().map(|segment| (*segment).to_owned()).collect(),
            body: None,
        }
    }

    fn body(mut self, body: Value) -> Self {
        self.body = Some(body);
        self
    }

    /// The call's URL under `base`. A URL changes some names as it takes them: it drops a
    /// segment of `.`, climbs out of one of `..`, and strips a tab, line feed or carriage
    /// return. Such a name is refused, because the call would reach another name or route.
    /// Each segment is checked in the URL as built, so the check holds whatever the URL
    /// does to a name.
    fn url(&self, base: &Url) -> Result<Url, Error> {
        let pathless = || Error::CannotRun(format!("the server URL \"{base}\" cannot take a path"));
        let mut url = base.clone();
        url.path_segments_mut()
            .map_err(|()| pathless())?
            .pop_if_empty()
            .push("v1");
        for name in &self.path {
            let before = url.path_segments().ok_or_else(pathless)?.count();
            url.path_segments_mut().map_err(|()| pathless())?.push(name);
            let segments = url.path_segments().ok_or_else(pathless)?;
            let (count, last) = segments.fold((0, ""), |(count, _), segment| (count + 1, segment));
            let sent = percent_decode_str(last).decode_utf8();
            if count != before + 1 || sent.ok().as_deref() != Some(name.as_str()) {
                return Err(Error::CannotRun(format!(
                    "the name {name:?} cannot be sent in a URL path"
                )));
            }
        }
        Ok(url)
    }
}

/// Refuses a destructive command run without `--yes`, saying what it would destroy.
fn confirmed(yes: bool, what: String) -> Result<(), Error> {
    if yes {
        Ok(())
    } else {
        Err(Error::CannotRun(format!(
            "this {what}; run it again with --yes to do it"
        )))
    }
}

/// `MIN..MAX`, `MIN..` or `..MAX` as a firmware limit. The server checks the versions.
fn range(text: &str) -> Result<Value, Error> {
    let bad = || {
        Error::CannotRun(format!(
            "the firmware range \"{text}\" is not MIN..MAX, MIN.. or ..MAX"
        ))
    };
    let (min, max) = text.split_once("..").ok_or_else(bad)?;
    let mut limit = serde_json::Map::new();
    if !min.is_empty() {
        limit.insert("min".to_owned(), json!(min));
    }
    if !max.is_empty() {
        limit.insert("max".to_owned(), json!(max));
    }
    if limit.is_empty() {
        return Err(bad());
    }
    Ok(Value::Object(limit))
}

fn route(command: &Noun) -> Result<Call, Error> {
    Ok(match command {
        Noun::Flag(verb) => match verb {
            FlagVerb::New { name, description } => Call::new(Method::POST, &["flags"])
                .body(json!({"name": name, "description": description})),
            FlagVerb::Remove { name, yes } => {
                confirmed(
                    *yes,
                    format!("removes flag \"{name}\" with its settings, limits, kill and retries"),
                )?;
                Call::new(Method::DELETE, &["flags", name])
            }
            FlagVerb::Limit {
                name,
                firmware,
                firmware_range,
                hardware,
            } => {
                let mut limits: Vec<Value> = firmware
                    .iter()
                    .map(|version| json!({"exact": version}))
                    .collect();
                for text in firmware_range {
                    limits.push(range(text)?);
                }
                Call::new(Method::PUT, &["flags", name, "limits"])
                    .body(json!({"firmware": limits, "hardware": hardware}))
            }
            FlagVerb::Set {
                name,
                value,
                group,
                device,
            } => {
                let value = match value {
                    Setting::On => "on",
                    Setting::Off => "off",
                    Setting::Unset => "unset",
                };
                let path = match (group, device) {
                    (Some(group), _) => {
                        Call::new(Method::PUT, &["flags", name, "settings", "groups", group])
                    }
                    (None, Some(device)) => {
                        Call::new(Method::PUT, &["flags", name, "settings", "devices", device])
                    }
                    (None, None) => Call::new(Method::PUT, &["flags", name, "settings", "all"]),
                };
                path.body(json!({"value": value}))
            }
            FlagVerb::Kill { name } => Call::new(Method::PUT, &["flags", name, "kill"]),
            FlagVerb::Lift { name, yes } => {
                confirmed(
                    *yes,
                    format!(
                        "lifts the kill on flag \"{name}\" and, unless the server keeps \
                         settings on lift, clears its settings"
                    ),
                )?;
                Call::new(Method::DELETE, &["flags", name, "kill"])
            }
            FlagVerb::Retry { name, device } => {
                let body = match device {
                    Some(device) => json!({"device": device}),
                    None => json!({}),
                };
                Call::new(Method::POST, &["flags", name, "retries"]).body(body)
            }
        },
        Noun::Group(verb) => match verb {
            GroupVerb::New { name } => {
                Call::new(Method::POST, &["groups"]).body(json!({"name": name}))
            }
            GroupVerb::Set { name, devices } => {
                Call::new(Method::PUT, &["groups", name, "devices"])
                    .body(json!({"devices": devices}))
            }
        },
        Noun::Device(verb) => match verb {
            DeviceVerb::List => Call::new(Method::GET, &["devices"]),
            DeviceVerb::Show { id } => Call::new(Method::GET, &["devices", id]),
            DeviceVerb::Remove { id, yes } => {
                confirmed(
                    *yes,
                    format!("removes device \"{id}\" with its settings and group membership"),
                )?;
                Call::new(Method::DELETE, &["devices", id])
            }
            DeviceVerb::Report { id } => {
                Call::new(Method::POST, &["devices", id, "report-requests"])
            }
        },
        Noun::Key(verb) => match verb {
            KeyVerb::New { name, kind } => {
                let kind = match kind {
                    KeyKind::Operator => "operator",
                    KeyKind::Connector => "connector",
                };
                Call::new(Method::POST, &["keys"]).body(json!({"name": name, "kind": kind}))
            }
            KeyVerb::Revoke { id, yes } => {
                confirmed(*yes, format!("revokes key {id}, after which it is refused"))?;
                Call::new(Method::DELETE, &["keys", id])
            }
        },
        Noun::ChangeLog(ChangeLogVerb::Show) => Call::new(Method::GET, &["change-log"]),
        Noun::Api(ApiVerb::Show) => Call::new(Method::GET, &["openapi.json"]),
    })
}

/// The operator API of one server, called with one operator key.
pub struct Client {
    http: Http,
    base: Url,
    key: String,
    first_wait: Duration,
}

/// Why one attempt at a call failed, and whether making it again can pass.
struct Failure {
    error: Error,
    retry: Retry,
}

impl Failure {
    /// The error the operator sees. A call other than a GET that the server may have
    /// applied cannot be said to have failed, whatever the error, so it exits 2 and says so.
    fn into_error(self, method: &Method) -> Error {
        if self.retry == Retry::MaybeApplied && method != Method::GET {
            let what = match self.error {
                Error::Refused { status, message } => {
                    format!("the server answered {status}: {message}")
                }
                Error::CannotRun(message) => message,
            };
            Error::CannotRun(format!(
                "{what}; it may have been applied, so check before running it again"
            ))
        } else {
            self.error
        }
    }
}

/// Whether a failed call can pass when it is made again.
#[derive(Clone, Copy, PartialEq)]
enum Retry {
    /// It would fail the same way.
    Never,
    /// The server can't have applied it: no connection, a 429 or a 503.
    Unapplied,
    /// The server may have applied it before the answer was lost or a proxy gave up, so
    /// made again it can get another answer.
    MaybeApplied,
}

impl Client {
    /// `server` is the server's URL. `first_wait` is the wait before the first retry; each
    /// later wait doubles it. `timeout` is how long one attempt waits for the whole answer.
    pub fn new(
        server: &str,
        key: &str,
        first_wait: Duration,
        timeout: Duration,
    ) -> Result<Self, Error> {
        let base = Url::parse(server)
            .ok()
            .filter(|url| matches!(url.scheme(), "http" | "https") && url.has_host())
            .ok_or_else(|| {
                Error::CannotRun(format!(
                    "the server URL \"{server}\" is not an http or https URL"
                ))
            })?;
        let http = Http::builder()
            .timeout(timeout)
            .build()
            .map_err(|error| Error::CannotRun(format!("cannot set up calls: {error}")))?;
        Ok(Self {
            http,
            base,
            key: key.to_owned(),
            first_wait,
        })
    }

    /// Runs the command and returns the route's answer, or `None` when it has no body.
    pub fn run(&self, command: &Noun) -> Result<Option<Value>, Error> {
        let call = route(command)?;
        let url = call.url(&self.base)?;
        // A GET changes nothing, so it is made again after any failure that can pass. A PUT
        // or DELETE the server may have applied would get another answer made again (a
        // lifted kill is refused, a removed flag is not found), so it is made again only
        // when it can't have been applied. A POST creates or asks for something, so it is
        // made once.
        let retries = |retry: Retry| match call.method {
            Method::GET => retry != Retry::Never,
            Method::POST => false,
            _ => retry == Retry::Unapplied,
        };
        let mut wait = self.first_wait;
        let mut attempt = 1;
        loop {
            match self.attempt(&call, url.clone()) {
                Err(failure) if retries(failure.retry) && attempt < ATTEMPTS => {
                    eprintln!("iof: {}; retrying ({attempt} of {ATTEMPTS})", failure.error);
                    thread::sleep(wait);
                    wait *= 2;
                    attempt += 1;
                }
                result => return result.map_err(|failure| failure.into_error(&call.method)),
            }
        }
    }

    fn attempt(&self, call: &Call, url: Url) -> Result<Option<Value>, Failure> {
        let mut request = self
            .http
            .request(call.method.clone(), url)
            .bearer_auth(&self.key);
        if let Some(body) = &call.body {
            request = request.json(body);
        }
        let response = request.send().map_err(|error| Failure {
            retry: if error.is_connect() {
                Retry::Unapplied
            } else if error.is_timeout() {
                Retry::MaybeApplied
            } else {
                Retry::Never
            },
            error: Error::CannotRun(format!("no answer from the server: {error}")),
        })?;
        let status = response.status();
        let text = response.text().map_err(|error| Failure {
            retry: Retry::MaybeApplied,
            error: Error::CannotRun(format!("the server's answer broke off: {error}")),
        })?;
        let body = serde_json::from_str::<Value>(&text);
        if !status.is_success() {
            // A proxy in front of the server may answer with HTML or text, not JSON.
            let message = body
                .ok()
                .and_then(|body| body["error"].as_str().map(str::to_owned))
                .unwrap_or_else(|| "no reason given".to_owned());
            return Err(Failure {
                retry: if matches!(
                    status,
                    StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE
                ) {
                    Retry::Unapplied
                } else if status.is_server_error() {
                    Retry::MaybeApplied
                } else {
                    Retry::Never
                },
                error: Error::Refused {
                    status: status.as_u16(),
                    message,
                },
            });
        }
        if text.is_empty() {
            return Ok(None);
        }
        body.map(Some).map_err(|_| Failure {
            retry: Retry::Never,
            error: Error::CannotRun(format!(
                "the server's answer ({status}) is not JSON; is {} an IoF server?",
                self.base
            )),
        })
    }
}
