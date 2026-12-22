//! The command tree: every command explains itself, and no flag is required.

use clap::{CommandFactory, Parser};

use iof_cli::Cli;

/// Every leaf command, with its path from `iof`.
fn leaves(command: &clap::Command, path: String, found: &mut Vec<(String, clap::Command)>) {
    if command.get_subcommands().next().is_none() {
        found.push((path.clone(), command.clone()));
    }
    for sub in command.get_subcommands() {
        leaves(sub, format!("{path} {}", sub.get_name()), found);
    }
}

#[test]
fn every_command_has_a_summary_and_an_example_and_no_required_flag() {
    let mut found = Vec::new();
    leaves(&Cli::command(), "iof".to_owned(), &mut found);
    // Each source of `iof convert` is a folder the build finds, listed by its own test.
    let sources: Vec<String> = iof_cli::convert::all()
        .iter()
        .map(|source| format!("iof convert {}", source.name()))
        .collect();
    let names: Vec<&str> = found
        .iter()
        .map(|(path, _)| path.as_str())
        .filter(|path| !sources.iter().any(|source| source == path))
        .collect();
    assert!(
        sources
            .iter()
            .all(|source| found.iter().any(|(path, _)| path == source)),
        "{sources:?}"
    );
    assert_eq!(
        names,
        [
            "iof flag list",
            "iof flag show",
            "iof flag status",
            "iof flag reverts",
            "iof flag create",
            "iof flag delete",
            "iof flag limit",
            "iof flag set",
            "iof flag disable",
            "iof flag freeze",
            "iof flag unfreeze",
            "iof flag enable",
            "iof flag retry",
            "iof flag close",
            "iof flag reopen",
            "iof flag stale",
            "iof flag check",
            "iof flag sync",
            "iof flag own",
            "iof flag disown",
            "iof flag attachments",
            "iof flag attach",
            "iof flag detach",
            "iof flag fields",
            "iof template list",
            "iof template show",
            "iof template create",
            "iof template edit",
            "iof template delete",
            "iof template attach",
            "iof template detach",
            "iof template requirement",
            "iof template require",
            "iof template unrequire",
            "iof group list",
            "iof group create",
            "iof group set",
            "iof group add",
            "iof group remove",
            "iof group delete",
            "iof group devices",
            "iof group match",
            "iof standing-exclusion list",
            "iof standing-exclusion add",
            "iof standing-exclusion remove",
            "iof device list",
            "iof device show",
            "iof device delete",
            "iof device report",
            "iof device fields",
            "iof field list",
            "iof field create",
            "iof field edit",
            "iof field delete",
            "iof key create",
            "iof key list",
            "iof key set",
            "iof key revoke",
            "iof person list",
            "iof person set",
            "iof team list",
            "iof team create",
            "iof team edit",
            "iof team set",
            "iof team delete",
            "iof webhook list",
            "iof webhook create",
            "iof webhook edit",
            "iof webhook delete",
            "iof delivery list",
            "iof decision-hook list",
            "iof decision-hook create",
            "iof decision-hook edit",
            "iof decision-hook delete",
            "iof plugin list",
            "iof plugin show",
            "iof plugin install",
            "iof plugin upgrade",
            "iof plugin delete",
            "iof plugin enable",
            "iof plugin disable",
            "iof plugin grant",
            "iof plugin limit",
            "iof plugin set",
            "iof plugin actions",
            "iof plugin act",
            "iof publisher list",
            "iof publisher add",
            "iof publisher remove",
            "iof schedule list",
            "iof schedule create",
            "iof schedule edit",
            "iof schedule pause",
            "iof schedule resume",
            "iof schedule stop",
            "iof schedule template list",
            "iof schedule template create",
            "iof schedule template edit",
            "iof schedule template delete",
            "iof schedule template for",
            "iof change-log show",
            "iof import",
            "iof export",
            "iof docs search",
            "iof project list",
            "iof project create",
            "iof project rename",
            "iof system-admin add",
            "iof system-admin remove",
            "iof install-log show",
            "iof api show",
            "iof mcp",
        ]
    );
    for (path, command) in &found {
        assert!(command.get_about().is_some(), "{path} has no summary");
        let after = command.get_after_help().map(|text| text.to_string());
        assert!(
            after.is_some_and(|text| text.starts_with(&format!("Example:\n  {path}"))),
            "{path} has no example"
        );
        for argument in command.get_arguments() {
            assert!(
                argument.is_positional() || !argument.is_required_set(),
                "{path} requires --{}",
                argument.get_id()
            );
        }
    }
}

#[test]
fn the_tree_is_well_formed() {
    Cli::command().debug_assert();
}

#[test]
fn the_help_states_each_exit_code() {
    let help = Cli::command().render_long_help().to_string();
    let codes = help
        .split("Exit codes:\n")
        .nth(1)
        .and_then(|rest| rest.split("\n\n").next());
    assert_eq!(
        codes,
        Some(
            "  0  done\n\
             \x20 1  the server refused the request, `flag check` found a flag the server does not\n\
             \x20    have or, with --strict, a closed one, `flag sync` needs a template, or `convert`\n\
             \x20    left something out without --accept-gaps\n\
             \x20 2  iof could not run: a usage mistake, a missing setting, no answer from the\n\
             \x20    server, or a change the server may have applied before its answer failed"
        )
    );
}

/// The verbs of the web UI design's "One set of verbs" (IOF-406): no command is named with a
/// verb the list replaces, and the old names are unknown commands, with no alias.
#[test]
fn no_command_has_a_replaced_verb() {
    let mut found = Vec::new();
    leaves(&Cli::command(), "iof".to_owned(), &mut found);
    for (path, command) in &found {
        for word in path.split(' ') {
            assert!(
                !["new", "update", "change", "start"].contains(&word),
                "{path} is named with a verb the list replaces"
            );
        }
        assert!(
            command.get_all_aliases().next().is_none(),
            "{path} has an alias"
        );
    }
    let created = Cli::try_parse_from(["iof", "flag", "create", "dark-mode"]);
    assert!(created.is_ok(), "{:?}", created.err());
    for old in [
        "flag new",
        "template remove",
        "template set",
        "webhook remove",
        "plugin update",
        "device remove",
        "project new",
    ] {
        let words = ["iof"].into_iter().chain(old.split(' ')).chain(["x"]);
        let error = Cli::try_parse_from(words)
            .err()
            .unwrap_or_else(|| panic!("iof {old} still parses"));
        assert_eq!(
            error.kind(),
            clap::error::ErrorKind::InvalidSubcommand,
            "iof {old}"
        );
    }
    let help = Cli::command().render_long_help().to_string().to_lowercase();
    for word in help.split(|c: char| !c.is_ascii_alphabetic()) {
        assert!(
            !["new", "update", "start"].contains(&word),
            "iof --help says {word}"
        );
    }
    for (path, command) in &found {
        let about = command
            .get_about()
            .map(ToString::to_string)
            .unwrap_or_default();
        let verb = about.split(' ').next().unwrap_or_default();
        assert!(
            !["New", "Update", "Change", "Start"].contains(&verb),
            "{path}: {about}"
        );
    }
}

/// Four fixed roles replace custom roles, and a system admin an install admin, with no
/// alias for the old commands or their flags.
#[test]
fn roles_and_install_admins_are_gone() {
    for old in [["iof", "role", "list"], ["iof", "install-admin", "add"]] {
        let error = Cli::try_parse_from(old)
            .err()
            .unwrap_or_else(|| panic!("{old:?} still parses"));
        assert_eq!(
            error.kind(),
            clap::error::ErrorKind::InvalidSubcommand,
            "{old:?}"
        );
    }
    for old in [
        &["iof", "key", "create", "bob", "operator"][..],
        &["iof", "key", "create", "bob", "member"],
        &["iof", "key", "set", "3", "member"],
        &["iof", "person", "set", "2", "member"],
        &["iof", "plugin", "grant", "watch", "--role", "member"],
        &["iof", "key", "create", "bob", "install-admin"],
        &["iof", "key", "create", "bob", "system-admin"],
        &["iof", "key", "set", "3", "admin"],
        &["iof", "person", "set", "2", "operator"],
        &["iof", "key", "create", "bob", "editor", "--group", "beta"],
        &["iof", "key", "set", "3", "editor", "--own-flags"],
        &["iof", "person", "set", "2", "editor", "--group", "beta"],
        &["iof", "plugin", "grant", "watch", "--role", "operator"],
        &["iof", "plugin", "grant", "watch", "--level", "viewer"],
        &["iof", "plugin", "grant", "watch", "--own-flags"],
        &["iof", "plugin", "grant", "watch", "--group", "beta"],
    ] {
        assert!(Cli::try_parse_from(old).is_err(), "{old:?} still parses");
    }
    for role in ["viewer", "editor", "project-admin", "connector"] {
        let parsed = Cli::try_parse_from(["iof", "key", "create", "bob", role]);
        assert!(parsed.is_ok(), "{role}: {:?}", parsed.err());
    }
    for role in ["viewer", "editor", "project-admin"] {
        for noun in ["key", "person"] {
            let parsed = Cli::try_parse_from(["iof", noun, "set", "3", role]);
            assert!(parsed.is_ok(), "{noun} {role}: {:?}", parsed.err());
        }
        let parsed = Cli::try_parse_from(["iof", "plugin", "grant", "watch", "--role", role]);
        assert!(parsed.is_ok(), "grant {role}: {:?}", parsed.err());
    }
    for noun in ["key", "person"] {
        let parsed = Cli::try_parse_from(["iof", noun, "set", "3", "system-admin"]);
        assert!(parsed.is_err(), "{noun} set system-admin parses");
    }
}
