//! `iof docs`: IoF's guides, as of this version, which it reads with no server and no key,
//! and with a server and a key the guides of the project's plugins too (IOF-397, IOF-399).
//! A guide prints as Markdown, with each link to another guide as the command that prints
//! it. See "Guides" in design/server.md.

use std::time::Duration;

use clap::{Args, Subcommand};
use iof_client::{Client, Guide, ListedGuide};
use iof_guides::Group;

use crate::Error;

/// How long the call for the plugins' guides waits, and how often it is made: a listing
/// should not wait long on a server that is down.
const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct Docs {
    #[command(subcommand)]
    pub search: Option<Search>,
    /// The guide to print, by its name in the list
    #[arg(value_name = "GUIDE")]
    pub guide: Option<String>,
}

#[derive(Subcommand)]
pub enum Search {
    /// Print each guide that holds every word, in any case, with the lines around each
    /// line that holds one
    #[command(after_help = "Example:\n  iof docs search percentage rollout")]
    Search {
        #[arg(required = true, value_name = "WORD")]
        words: Vec<String>,
    },
}

/// Where the project's plugins' guides are read: the server, the key and the project, any
/// of which may be missing.
pub struct Reach<'a> {
    pub server: Option<&'a str>,
    pub key: Option<String>,
    pub project: Option<&'a str>,
}

/// Runs `iof docs` and returns what it prints, after saying on stderr why the plugins'
/// guides are missing when they are. What a server sent has no control character but the
/// line break and the tab, so a plugin's guide sends no escape to the terminal.
pub fn run(docs: &Docs, reach: &Reach) -> Result<String, Error> {
    printed(docs, reach).map(|text| iof_guides::printable(&text))
}

fn printed(docs: &Docs, reach: &Reach) -> Result<String, Error> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| Error::CannotRun(format!("cannot set up calls: {error}")))?;
    match (&docs.search, &docs.guide) {
        (Some(Search::Search { words }), _) => {
            let words = words.join(" ");
            let plugins = runtime.block_on(plugins_guides(reach, Some(&words)));
            Ok(found(&words, plugins))
        }
        (None, Some(name)) => match iof_guides::find(name) {
            Some(guide) => Ok(for_terminal(&guide.markdown())),
            None => {
                let client = client(reach).map_err(|why| {
                    Error::CannotRun(format!(
                        "IoF has no guide named \"{name}\", and a plugin's can't be read: {why}"
                    ))
                })?;
                let guide: Guide = runtime.block_on(client.plugin_guide(name))?;
                Ok(for_terminal(&guide.markdown))
            }
        },
        (None, None) => {
            let plugins = runtime.block_on(plugins_guides(reach, None));
            Ok(listed(plugins))
        }
    }
}

/// A client of the server with the key, or why there is none.
fn client(reach: &Reach) -> Result<Client, String> {
    let server = reach
        .server
        .ok_or("no server is set (IOF_SERVER or --server)")?;
    let key = reach
        .key
        .as_deref()
        .ok_or("no operator key is set (IOF_KEY)")?;
    let client = Client::new(server, key, Duration::ZERO, TIMEOUT).map_err(|e| e.to_string())?;
    match reach.project {
        Some(project) => client.in_project(project).map_err(|e| e.to_string()),
        None => Ok(client),
    }
}

/// The project's plugins' guides from the server, or none after saying on stderr why.
async fn plugins_guides(reach: &Reach<'_>, search: Option<&str>) -> Vec<ListedGuide> {
    let missing = |why: &str| {
        eprintln!("iof: the project's plugins' guides are not listed: {why}");
        Vec::new()
    };
    let client = match client(reach) {
        Ok(client) => client,
        Err(why) => return missing(&why),
    };
    match client.guides(search).await {
        Ok(guides) => guides
            .guides
            .into_iter()
            .filter(|guide| guide.plugin.is_some())
            .collect(),
        Err(error) if error.status().is_none() => missing(&format!(
            "could not reach the server at {}: {error}",
            reach.server.unwrap_or_default()
        )),
        Err(error) => missing(&error.to_string()),
    }
}

/// One line for each guide: its name, title and what it is about, IoF's under a heading for
/// each group, in the groups' order, and then the plugins'.
fn listed(plugins: Vec<ListedGuide>) -> String {
    let ours: Vec<(Group, String, String)> = iof_guides::all()
        .iter()
        .map(|guide| {
            (
                guide.group(),
                guide.name.to_owned(),
                line(&guide.title(), &iof_guides::summary(guide.source)),
            )
        })
        .collect();
    let theirs: Vec<(String, String)> = plugins
        .into_iter()
        .map(|guide| (guide.name, line(&guide.title, &guide.summary)))
        .collect();
    let width = ours
        .iter()
        .map(|(_, name, _)| name)
        .chain(theirs.iter().map(|(name, _)| name))
        .map(String::len)
        .max()
        .unwrap_or(0);
    let mut text = String::from("IoF's guides (iof docs GUIDE prints one):\n");
    for group in Group::ALL {
        text.push_str(&format!("\n{}: {}\n", group.name(), group.about()));
        for (_, name, about) in ours.iter().filter(|(of, _, _)| *of == group) {
            text.push_str(&format!("  {name:width$}  {about}\n"));
        }
    }
    if !theirs.is_empty() {
        text.push_str("\nThe project's plugins' guides:\n");
        for (name, about) in &theirs {
            text.push_str(&format!("  {name:width$}  {about}\n"));
        }
    }
    text
}

fn line(title: &str, summary: &str) -> String {
    if summary.is_empty() {
        title.to_owned()
    } else {
        format!("{title}: {summary}")
    }
}

/// Each guide that holds every word, IoF's and then the plugins', with where.
fn found(words: &str, plugins: Vec<ListedGuide>) -> String {
    let searched = iof_guides::words(words);
    let mut text = String::new();
    let mut add = |name: &str, title: &str, plugin: bool, excerpts: Vec<(u64, String)>| {
        let marked = if plugin { " (a plugin's)" } else { "" };
        text.push_str(&format!("{name}{marked}: {title}\n"));
        for (first, lines) in excerpts {
            for (at, line) in for_terminal(&lines).lines().enumerate() {
                text.push_str(&format!("  {:>5}  {line}\n", first + at as u64));
            }
            text.push_str("  -----\n");
        }
        text.push('\n');
    };
    for guide in iof_guides::all() {
        if let Some(excerpts) = iof_guides::search(&guide.markdown(), &searched) {
            let excerpts = excerpts
                .into_iter()
                .map(|e| (e.line as u64, e.text))
                .collect();
            add(guide.name, &guide.title(), false, excerpts);
        }
    }
    for guide in plugins {
        let excerpts = guide.matches.unwrap_or_default();
        let excerpts = excerpts.into_iter().map(|e| (e.line, e.text)).collect();
        add(&guide.name, &guide.title, true, excerpts);
    }
    if text.is_empty() {
        format!("No guide holds every one of: {words}\n")
    } else {
        text
    }
}

/// A guide's Markdown with each link to another of IoF's guides as the command that prints it.
fn for_terminal(markdown: &str) -> String {
    let mut text = iof_guides::links(markdown, |destination| {
        let (name, _) = iof_guides::linked_guide(destination)?;
        Some(format!("<iof docs {name}>"))
    });
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text
}
