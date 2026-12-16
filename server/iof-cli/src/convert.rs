//! `iof convert <source>`: what another flag tool holds, as an import file and a report
//! (IOF-378 to IOF-384). It calls no IoF server. See design/converters.md.

pub mod api;
pub mod csv;
pub mod model;
pub mod report;
pub mod rules;
pub mod source;
#[cfg(test)]
pub mod testing;

use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use clap::{Arg, ArgAction, ArgMatches, Command, FromArgMatches, Subcommand};

use crate::Error;
use report::Report;
use rules::DeviceMap;
pub use source::{Credential, Given, Reading, Secret, Source};

/// Every source: the folders of `convert/sources/`, which `build.rs` lists.
mod sources {
    include!(concat!(env!("OUT_DIR"), "/sources.rs"));
}

/// Every source, by name.
pub fn all() -> &'static [&'static dyn Source] {
    sources::ALL
}

/// The wait before an API call is first repeated.
const FIRST_WAIT: Duration = Duration::from_secs(1);

/// The options every source has, which no source may name.
const OUT: &str = "out";
const REPORT: &str = "report";
const DEVICE_MAP: &str = "device-map";
const ACCEPT_GAPS: &str = "accept-gaps";

/// `iof convert` with the source named and what was given it.
pub struct Invocation {
    source: &'static dyn Source,
    matches: ArgMatches,
}

/// A source's command, with its name and the options every source shares.
pub fn command(source: &dyn Source) -> Command {
    source
        .command()
        .name(source.name())
        .arg(
            Arg::new(OUT)
                .long(OUT)
                .value_name("FILE")
                .help("Write the import file here, not to standard output"),
        )
        .arg(
            Arg::new(REPORT)
                .long(REPORT)
                .value_name("FILE")
                .help("Also write the report as JSON here"),
        )
        .arg(
            Arg::new(DEVICE_MAP)
                .long(DEVICE_MAP)
                .value_name("FILE")
                .help(
                    "A CSV file, with the header source_id,device_id, that gives each \
                     device's ID in IoF",
                ),
        )
        .arg(
            Arg::new(ACCEPT_GAPS)
                .long(ACCEPT_GAPS)
                .action(ArgAction::SetTrue)
                .help("Exit 0 even when something was left out"),
        )
}

impl FromArgMatches for Invocation {
    fn from_arg_matches(matches: &ArgMatches) -> Result<Self, clap::Error> {
        let (name, matches) = matches.subcommand().ok_or_else(|| {
            clap::Error::raw(clap::error::ErrorKind::MissingSubcommand, "name a source")
        })?;
        let source = all()
            .iter()
            .find(|source| source.name() == name)
            .ok_or_else(|| {
                clap::Error::raw(
                    clap::error::ErrorKind::InvalidSubcommand,
                    format!("no source is named \"{name}\""),
                )
            })?;
        Ok(Self {
            source: *source,
            matches: matches.clone(),
        })
    }

    fn update_from_arg_matches(&mut self, matches: &ArgMatches) -> Result<(), clap::Error> {
        *self = Self::from_arg_matches(matches)?;
        Ok(())
    }
}

impl Subcommand for Invocation {
    fn augment_subcommands(command: Command) -> Command {
        all()
            .iter()
            .fold(command, |command, source| {
                command.subcommand(self::command(*source))
            })
            .subcommand_required(true)
    }

    fn augment_subcommands_for_update(command: Command) -> Command {
        Self::augment_subcommands(command)
    }

    fn has_subcommand(name: &str) -> bool {
        all().iter().any(|source| source.name() == name)
    }
}

/// Converts as the operator asked: the file to `--out` or stdout, the report to stderr and
/// to `--report`, and an error when something was left out without `--accept-gaps`.
pub fn run(invocation: &Invocation) -> Result<(), Error> {
    let base = std::env::current_dir()
        .map_err(|error| Error::CannotRun(format!("cannot find this directory: {error}")))?;
    let given = Given::new(
        invocation.matches.clone(),
        base,
        Box::new(|name| std::env::var(name).ok()),
        FIRST_WAIT,
    );
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| Error::CannotRun(format!("cannot set up calls: {error}")))?;
    let (file, report) = runtime.block_on(convert(invocation.source, &given))?;
    let write = |path: PathBuf, text: &str| {
        std::fs::write(&path, text)
            .map_err(|error| Error::CannotRun(format!("cannot write {}: {error}", path.display())))
    };
    match given.path(OUT) {
        Some(path) if path.as_os_str() != "-" => write(path, &file)?,
        _ => {
            let mut out = std::io::stdout();
            out.write_all(file.as_bytes())
                .and_then(|()| out.flush())
                .map_err(|error| Error::CannotRun(format!("cannot print the file: {error}")))?;
        }
    }
    if let Some(path) = given.path(REPORT) {
        write(path, &report.json())?;
    }
    eprint!("{}", report.text());
    let gaps = report.left_out.len();
    if gaps > 0 && !given.matches.get_flag(ACCEPT_GAPS) {
        return Err(Error::Gaps(format!(
            "{gaps} {} left out, as the report says; pass --accept-gaps to import without {}",
            if gaps == 1 {
                "thing was"
            } else {
                "things were"
            },
            if gaps == 1 { "it" } else { "them" },
        )));
    }
    Ok(())
}

/// What `source` holds, as the import file's text and the report.
pub async fn convert(source: &dyn Source, given: &Given) -> Result<(String, Report), Error> {
    let map = match given.path(DEVICE_MAP) {
        Some(path) => Some(device_map(&source::read(&path)?)?),
        None => None,
    };
    let holdings = source.read(given).await?;
    let (file, report) = rules::convert(source.name(), &holdings, map.as_ref());
    Ok((file.json(), report))
}

/// The device map: the source's ID of each device, and its ID in IoF.
fn device_map(text: &str) -> Result<DeviceMap, Error> {
    let what = "the device map";
    let table = csv::Table::parse(what, text)?;
    if table.header != ["source_id", "device_id"] {
        return Err(Error::CannotRun(format!(
            "{what}'s header must be source_id,device_id"
        )));
    }
    let mut map = DeviceMap::new();
    for row in table.rows {
        let [from, to] = [row.cells[0].trim(), row.cells[1].trim()];
        let line = row.line;
        if from.is_empty() || to.is_empty() {
            return Err(Error::CannotRun(format!(
                "{what}, line {line}: an empty ID"
            )));
        }
        if map.insert(from.to_owned(), to.to_owned()).is_some() {
            return Err(Error::CannotRun(format!(
                "{what}, line {line}: \"{from}\" is mapped twice"
            )));
        }
    }
    Ok(map)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{all, testing};

    /// The shared rules, each through a test source and a dry run on a test server.
    #[test]
    fn the_shared_rules_keep_to_their_samples() {
        testing::check_samples(
            &testing::HOLDINGS,
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("src/convert/samples"),
        );
    }

    #[test]
    fn a_device_map_is_refused_naming_its_line() {
        let error = super::device_map("source_id,device_id\na,b\na,c\n").unwrap_err();
        assert_eq!(
            error.to_string(),
            "the device map, line 3: \"a\" is mapped twice"
        );
        let error = super::device_map("from,to\n").unwrap_err();
        assert_eq!(
            error.to_string(),
            "the device map's header must be source_id,device_id"
        );
    }

    /// Each source has its guide, with the sections design/converters.md asks of one.
    #[test]
    fn every_source_has_its_guide() {
        let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs");
        for source in all() {
            let name = source.name();
            let path = docs.join(format!("migrate-from-{name}.md"));
            let guide = std::fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            for section in [
                "## Convert",
                "## What it can't carry",
                "## Replace its calls in firmware",
                "## Import",
            ] {
                assert!(
                    guide.lines().any(|line| line == section),
                    "{} has no \"{section}\"",
                    path.display()
                );
            }
        }
    }

    /// A source is named by its folder, with each `_` as `-`.
    #[test]
    fn every_source_is_named_by_its_folder() {
        let names: Vec<String> = all()
            .iter()
            .map(|source| source.name().to_owned())
            .collect();
        let folders: Vec<String> = super::sources::FOLDERS
            .iter()
            .map(|folder| folder.replace('_', "-"))
            .collect();
        assert_eq!(names, folders);
    }

    /// The options every source shares are none of a source's own.
    #[test]
    fn every_source_has_the_shared_options_once() {
        for source in all() {
            super::command(*source).debug_assert();
        }
    }
}
