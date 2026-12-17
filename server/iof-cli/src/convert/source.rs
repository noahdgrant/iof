//! What a source is, and what it is given: its arguments, the files they name, its
//! credentials and a client for its API. See "What a source is" and "Credentials" in
//! design/converters.md.

use std::fmt;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::time::Duration;

use clap::{Arg, ArgMatches, Command};

use super::api::Api;
use super::model::Holdings;
use crate::Error;

/// Looks up an environment variable.
pub type Environment = Box<dyn Fn(&str) -> Option<String>>;

/// What `read` answers: what the source holds, once it has read it.
pub type Reading<'a> = Pin<Box<dyn Future<Output = Result<Holdings, Error>> + 'a>>;

/// A tool or service that holds a consumer's flags today. Each is a folder of
/// `convert/sources/`, whose `mod.rs` declares `pub(super) static SOURCE: &dyn Source`; the
/// build finds it, so adding one edits no list.
pub trait Source: Sync {
    /// The name after `iof convert`, which is the folder's.
    fn name(&self) -> &'static str;

    /// The command's summary, an example starting `iof convert <name>`, and the source's
    /// own arguments, such as a file, `--url` and a credential's option. The name is set,
    /// and the options every source shares are added, for it.
    fn command(&self) -> Command;

    /// Reads the source's export or calls its API, and says what it holds. It decides
    /// nothing of what the import file carries.
    fn read<'a>(&'a self, given: &'a Given) -> Reading<'a>;
}

/// What the operator gave a source, and where it may read from.
pub struct Given {
    pub matches: ArgMatches,
    /// Where a relative path is read from: the working directory, or a test case's folder.
    base: PathBuf,
    /// The environment, the only place besides a file a credential comes from.
    environment: Environment,
    /// The wait before an API call is first repeated.
    first_wait: Duration,
}

impl Given {
    pub fn new(
        matches: ArgMatches,
        base: PathBuf,
        environment: Environment,
        first_wait: Duration,
    ) -> Self {
        Self {
            matches,
            base,
            environment,
            first_wait,
        }
    }

    /// The text of the argument `id`, if given.
    pub fn text(&self, id: &str) -> Option<&str> {
        self.matches.get_one::<String>(id).map(String::as_str)
    }

    /// The path the argument `id` names, read from the base when relative; `-` stays `-`.
    pub fn path(&self, id: &str) -> Option<PathBuf> {
        let given = self.text(id)?;
        Some(if given == "-" {
            PathBuf::from("-")
        } else {
            self.base.join(given)
        })
    }

    /// The paths an argument that takes several names, each read from the base when
    /// relative, in the order given.
    pub fn paths(&self, id: &str) -> Vec<PathBuf> {
        self.matches
            .get_many::<String>(id)
            .into_iter()
            .flatten()
            .map(|given| {
                if given == "-" {
                    PathBuf::from("-")
                } else {
                    self.base.join(given)
                }
            })
            .collect()
    }

    /// The text of the file the argument `id` names, or of standard input for `-`.
    pub fn read_file(&self, id: &str) -> Result<String, Error> {
        let path = self
            .path(id)
            .ok_or_else(|| Error::CannotRun(format!("give the {id}")))?;
        read(&path)
    }

    /// The credential, from the file its option names or else from its environment
    /// variable. Never from an argument, so it is in no process list (IOF-378).
    pub fn credential(&self, credential: &Credential) -> Result<Secret, Error> {
        if let Some(path) = self.path(credential.option) {
            let text = read(&path)?;
            let value = text.trim_end_matches(['\r', '\n']);
            if value.is_empty() {
                return Err(Error::CannotRun(format!(
                    "{} is empty: it should hold {}",
                    path.display(),
                    credential.what
                )));
            }
            return Ok(Secret(value.to_owned()));
        }
        (self.environment)(credential.variable)
            .filter(|value| !value.is_empty())
            .map(Secret)
            .ok_or_else(|| {
                Error::CannotRun(format!(
                    "no {}: set {} or pass --{} FILE",
                    credential.what, credential.variable, credential.option
                ))
            })
    }

    /// A credential kept in a file, such as a service account's key: the file its option
    /// names, or else the file its environment variable names, as Google's
    /// `GOOGLE_APPLICATION_CREDENTIALS` does. A relative path is read from the base.
    pub fn credential_file(&self, credential: &Credential) -> Result<Secret, Error> {
        let path = match self.path(credential.option) {
            Some(path) => path,
            None => (self.environment)(credential.variable)
                .filter(|value| !value.is_empty())
                .map(|value| self.base.join(value))
                .ok_or_else(|| {
                    Error::CannotRun(format!(
                        "no {}: set {} to its file or pass --{} FILE",
                        credential.what, credential.variable, credential.option
                    ))
                })?,
        };
        let text = read(&path)?;
        if text.trim().is_empty() {
            return Err(Error::CannotRun(format!(
                "{} is empty: it should hold {}",
                path.display(),
                credential.what
            )));
        }
        Ok(Secret(text))
    }

    /// A client for the API at `url`, which repeats a call that can pass.
    pub fn api(&self, url: &str) -> Result<Api, Error> {
        Api::new(url, self.first_wait)
    }
}

/// The text of `path`, or of standard input for `-`.
pub fn read(path: &std::path::Path) -> Result<String, Error> {
    let unreadable = |error: std::io::Error| {
        Error::CannotRun(format!("cannot read {}: {error}", path.display()))
    };
    if path.as_os_str() == "-" {
        std::io::read_to_string(std::io::stdin()).map_err(unreadable)
    } else {
        std::fs::read_to_string(path).map_err(unreadable)
    }
}

/// A credential a source reads: an environment variable, or a file an option names.
pub struct Credential {
    /// The option that names a file holding it, without `--`, such as `token-file`.
    pub option: &'static str,
    /// The environment variable that holds it, such as `UNLEASH_TOKEN`.
    pub variable: &'static str,
    /// What it is, for the help and the errors, such as "Unleash API token".
    pub what: &'static str,
}

impl Credential {
    /// The option that names a file holding it, for the source's command.
    pub fn arg(&self) -> Arg {
        Arg::new(self.option)
            .long(self.option)
            .value_name("FILE")
            .help(format!(
                "A file holding the {}. Without it, {} holds it",
                self.what, self.variable
            ))
    }

    /// The option that names the file holding it, for a credential read with
    /// `Given::credential_file`, whose variable names the file too.
    pub fn file_arg(&self) -> Arg {
        Arg::new(self.option)
            .long(self.option)
            .value_name("FILE")
            .help(format!(
                "A file holding the {}. Without it, the file {} names",
                self.what, self.variable
            ))
    }
}

/// A credential's value. It prints as `[hidden]` and is never serialised, so neither the
/// file nor the report can hold it.
#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    /// A credential the source made itself, such as a token a sign-in gave it.
    pub fn new(value: String) -> Self {
        Self(value)
    }

    /// The value, for the one place that sends it.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("[hidden]")
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("[hidden]")
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Duration;

    use clap::Command;

    use super::{Credential, Given};

    const TOKEN: Credential = Credential {
        option: "token-file",
        variable: "TOOL_TOKEN",
        what: "API token",
    };

    fn given(args: &[&str], base: PathBuf, variable: Option<&'static str>) -> Given {
        let matches = Command::new("tool")
            .no_binary_name(true)
            .arg(TOKEN.arg())
            .try_get_matches_from(args)
            .unwrap();
        Given::new(
            matches,
            base,
            Box::new(move |name| {
                assert_eq!(name, "TOOL_TOKEN");
                variable.map(str::to_owned)
            }),
            Duration::ZERO,
        )
    }

    #[test]
    fn a_credential_comes_from_its_file_before_its_variable() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("token"), "from-file\n").unwrap();
        let read = |args: &[&str], variable| {
            given(args, dir.path().to_path_buf(), variable)
                .credential(&TOKEN)
                .map(|secret| secret.expose().to_owned())
        };
        assert_eq!(
            read(&["--token-file", "token"], Some("from-env")).unwrap(),
            "from-file"
        );
        assert_eq!(read(&[], Some("from-env")).unwrap(), "from-env");
        assert_eq!(
            read(&[], None).unwrap_err().to_string(),
            "no API token: set TOOL_TOKEN or pass --token-file FILE"
        );
    }

    #[test]
    fn a_credential_file_comes_from_its_option_before_the_file_its_variable_names() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("given"), "from-option").unwrap();
        std::fs::write(dir.path().join("named"), "from-variable").unwrap();
        let read = |args: &[&str], variable| {
            given(args, dir.path().to_path_buf(), variable)
                .credential_file(&TOKEN)
                .map(|secret| secret.expose().to_owned())
        };
        assert_eq!(
            read(&["--token-file", "given"], Some("named")).unwrap(),
            "from-option"
        );
        assert_eq!(read(&[], Some("named")).unwrap(), "from-variable");
        assert_eq!(
            read(&[], None).unwrap_err().to_string(),
            "no API token: set TOOL_TOKEN to its file or pass --token-file FILE"
        );
    }

    #[test]
    fn a_secret_never_prints() {
        let secret = super::Secret::new("t0ken".to_owned());
        assert_eq!(format!("{secret} {secret:?}"), "[hidden] [hidden]");
    }
}
