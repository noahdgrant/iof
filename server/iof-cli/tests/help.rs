//! The command tree: every command explains itself, and no flag is required.

use clap::CommandFactory;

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
            "iof flag new",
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
            "iof template new",
            "iof template set",
            "iof template remove",
            "iof template attach",
            "iof template detach",
            "iof template requirement",
            "iof template require",
            "iof template unrequire",
            "iof group list",
            "iof group new",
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
            "iof device remove",
            "iof device report",
            "iof device fields",
            "iof field list",
            "iof field new",
            "iof field choices",
            "iof field make-groups",
            "iof field remove",
            "iof key new",
            "iof key list",
            "iof key set",
            "iof key revoke",
            "iof person list",
            "iof person set",
            "iof role list",
            "iof role new",
            "iof role set",
            "iof role remove",
            "iof team list",
            "iof team new",
            "iof team edit",
            "iof team set",
            "iof team remove",
            "iof webhook list",
            "iof webhook new",
            "iof webhook set",
            "iof webhook remove",
            "iof delivery list",
            "iof decision-hook list",
            "iof decision-hook new",
            "iof decision-hook set",
            "iof decision-hook remove",
            "iof plugin list",
            "iof plugin show",
            "iof plugin install",
            "iof plugin update",
            "iof plugin remove",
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
            "iof schedule pause",
            "iof schedule resume",
            "iof schedule stop",
            "iof schedule template list",
            "iof schedule template create",
            "iof schedule template edit",
            "iof schedule template remove",
            "iof schedule template for",
            "iof change-log show",
            "iof import",
            "iof export",
            "iof docs search",
            "iof project list",
            "iof project new",
            "iof project rename",
            "iof install-admin add",
            "iof install-admin remove",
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
