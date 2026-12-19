//! The evals of the agent skills under skills/ that use `iof`: every command a skill gives
//! runs with this `iof`, and every field of the operator API the operator skill tells an
//! agent to read is in the OpenAPI document. The commands of the MCP guide, which the
//! operator skill sends an agent to, run too. A change to the command or the API that
//! breaks any of them fails here.

use std::path::{Path, PathBuf};

use clap::Parser;
use clap::error::ErrorKind;
use serde_json::Value;

use iof_cli::Cli;

fn skills() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills")
}

/// Each skill's SKILL.md, by its folder's name.
fn skill_files() -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = std::fs::read_dir(skills())
        .unwrap()
        .filter_map(|entry| {
            let path = entry.unwrap().path().join("SKILL.md");
            let name = path.parent()?.file_name()?.to_str()?.to_owned();
            Some((name, std::fs::read_to_string(&path).ok()?))
        })
        .collect();
    found.sort();
    found
}

/// The lines of the text's fenced code blocks.
fn fenced_lines(text: &str) -> Vec<&str> {
    let mut inside = false;
    let mut lines = Vec::new();
    for line in text.lines() {
        if line.starts_with("```") {
            inside = !inside;
        } else if inside {
            lines.push(line.trim());
        }
    }
    lines
}

/// The text's inline code spans, outside fenced blocks.
fn inline_spans(text: &str) -> Vec<&str> {
    let mut inside = false;
    let mut spans = Vec::new();
    for line in text.lines() {
        if line.starts_with("```") {
            inside = !inside;
        } else if !inside {
            spans.extend(line.split('`').skip(1).step_by(2));
        }
    }
    spans
}

/// The words of a command line as a shell splits it, with double quotes.
fn words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quoted = false;
    for c in line.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                word.get_or_insert_with(String::new);
            }
            c if c.is_whitespace() && !quoted => words.extend(word.take()),
            c => word.get_or_insert_with(String::new).push(c),
        }
    }
    assert!(!quoted, "unbalanced quote in {line}");
    words.extend(word);
    words
}

/// Why `iof` would not run the words, or `None` when it would.
fn refused(words: &[String]) -> Option<String> {
    match Cli::try_parse_from(words) {
        Ok(_) => None,
        Err(error) if error.kind() == ErrorKind::DisplayHelp => None,
        Err(error) => Some(error.to_string()),
    }
}

/// Every `iof` command in a skill's code blocks runs as written, and every one named in its
/// text is a command whose help `iof` prints.
fn commands_refused(name: &str, text: &str) -> Vec<String> {
    let mut problems = Vec::new();
    for line in fenced_lines(text) {
        if line.starts_with("iof ") {
            let mut words = words(line);
            // What the shell does with the output is not `iof`'s to read.
            let end = words.iter().position(|word| word == "|" || word == ">");
            words.truncate(end.unwrap_or(words.len()));
            if let Some(why) = refused(&words) {
                problems.push(format!("{name}: `{line}`: {why}"));
            }
        }
    }
    for span in inline_spans(text) {
        if span == "iof" || span.starts_with("iof ") {
            let mut words = words(span);
            if words.last().map(String::as_str) != Some("--help") {
                words.push("--help".to_owned());
            }
            if let Some(why) = refused(&words) {
                problems.push(format!("{name}: `{span}`: {why}"));
            }
        }
    }
    problems
}

/// Every property name, enum value and `operationId` in the OpenAPI document. An operation's
/// `operationId` is the name of its MCP tool.
fn api_words() -> Vec<String> {
    fn walk(value: &Value, found: &mut Vec<String>) {
        match value {
            Value::Object(map) => {
                if let Some(Value::Object(properties)) = map.get("properties") {
                    found.extend(properties.keys().cloned());
                }
                if let Some(Value::String(name)) = map.get("operationId") {
                    found.push(name.clone());
                }
                if let Some(Value::Array(values)) = map.get("enum") {
                    found.extend(values.iter().filter_map(|v| v.as_str().map(str::to_owned)));
                }
                map.values().for_each(|v| walk(v, found));
            }
            Value::Array(values) => values.iter().for_each(|v| walk(v, found)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    walk(
        &serde_json::from_str(iof_server::api::OPENAPI).unwrap(),
        &mut found,
    );
    found
}

/// Every lowercase word the text shows as code, such as `revert_reason`, is a field or value
/// of the operator API.
fn fields_unknown(name: &str, text: &str, api: &[String]) -> Vec<String> {
    inline_spans(text)
        .into_iter()
        .filter(|span| span.chars().all(|c| c.is_ascii_lowercase() || c == '_') && *span != "iof")
        .filter(|span| !api.iter().any(|word| word == span))
        .map(|span| format!("{name}: `{span}` is no field or value of the operator API"))
        .collect()
}

#[test]
fn every_iof_command_in_a_skill_runs() {
    let found = skill_files();
    assert!(
        found.iter().any(|(name, _)| name == "iof-operator"),
        "no operator skill in {}",
        skills().display()
    );
    let problems: Vec<String> = found
        .iter()
        .flat_map(|(name, text)| commands_refused(name, text))
        .collect();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn every_iof_command_in_the_mcp_and_import_guides_runs() {
    for guide in ["docs/mcp.md", "docs/import.md"] {
        let text = std::fs::read_to_string(skills().join("..").join(guide)).unwrap();
        let problems = commands_refused(guide, &text);
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }
}

#[test]
fn every_field_the_operator_skill_reads_is_in_the_api() {
    let (name, text) = skill_files()
        .into_iter()
        .find(|(name, _)| name == "iof-operator")
        .unwrap();
    let problems = fields_unknown(&name, &text, &api_words());
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn a_command_iof_does_not_have_is_found() {
    let text = "```sh\niof flag toggle dark-mode\niof flag set dark-mode maybe\n```\n\
                Run `iof flag frobnicate`.\n";
    let problems = commands_refused("t", text);
    assert_eq!(problems.len(), 3, "{problems:?}");
    assert!(problems[0].starts_with("t: `iof flag toggle dark-mode`"));
    assert!(problems[1].starts_with("t: `iof flag set dark-mode maybe`"));
    assert!(problems[2].starts_with("t: `iof flag frobnicate`"));
}

#[test]
fn a_command_with_quotes_and_a_named_command_run() {
    let text = "```sh\niof flag create dark-mode --description \"A darker screen\"\n```\n\
                Then `iof flag enable` and `iof --help`.\n";
    assert_eq!(commands_refused("t", text), Vec::<String>::new());
}

#[test]
fn a_field_the_api_does_not_have_is_found() {
    let api = vec!["revert_reason".to_owned(), "on_trial".to_owned()];
    let text = "Read `revert_reason`, `on_trial`, `why_reverted`, `IOF_KEY` and `--yes`.";
    assert_eq!(
        fields_unknown("t", text, &api),
        ["t: `why_reverted` is no field or value of the operator API"]
    );
}
