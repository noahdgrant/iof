//! `iof-conformance`, the connector conformance suite.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use clap::{Parser, Subcommand};
use iof_conformance::{Options, run};

/// The tests a connector must pass, run against an unchanged iof-server.
///
/// Example: iof-conformance connector check ./iof-server -- ./my-adapter
///
/// Exit codes: 0 the connector passed every check, 1 it failed one, 2 the suite could not
/// run (the reason is on stderr).
#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    noun: Noun,
}

#[derive(Subcommand)]
enum Noun {
    /// Check a connector.
    ///
    /// Example: iof-conformance connector check ./iof-server -- ./my-adapter
    #[command(subcommand)]
    Connector(Verb),
}

#[derive(Subcommand)]
enum Verb {
    /// Run every check against a connector through its adapter.
    ///
    /// Each check starts the iof-server program with a throwaway database and keys, a
    /// proxy in front of it, and the adapter, which speaks JSON lines on stdin and stdout
    /// (see the suite's README). It prints one line per check on stdout, in a fixed
    /// order: "pass <check>" or "fail <check>: <reason>".
    ///
    /// Example: iof-conformance connector check ./iof-server -- ./my-adapter --verbose
    Check {
        /// The iof-server program to run.
        server: PathBuf,
        /// The adapter program and its arguments, after `--`.
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        adapter: Vec<String>,
        /// How long a simulated device waits for what its device server sends it,
        /// including any retries the connector makes.
        #[arg(long, default_value_t = 10_000)]
        time_limit_ms: u64,
        /// Run the checks one after another, not at the same time, for a service that
        /// takes one connection for each device: the checks share their devices' IDs. Each
        /// adapter must exit within the time limit of its reply to stop.
        #[arg(long)]
        one_at_a_time: bool,
    },
}

#[tokio::main]
async fn main() -> ExitCode {
    let Noun::Connector(Verb::Check {
        server,
        adapter,
        time_limit_ms,
        one_at_a_time,
    }) = Cli::parse().noun;
    let options = Options {
        server,
        adapter,
        time_limit: Duration::from_millis(time_limit_ms),
        one_at_a_time,
    };
    match run(&options).await {
        Ok(outcomes) => {
            let mut passed = true;
            for outcome in outcomes {
                match outcome.result {
                    Ok(()) => println!("pass {}", outcome.check),
                    Err(reason) => {
                        passed = false;
                        println!("fail {}: {reason}", outcome.check);
                    }
                }
            }
            if passed {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        Err(reason) => {
            eprintln!("iof-conformance: {reason}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Cli;
    use clap::CommandFactory;

    /// Every command has help with an example, and no command needs a `--flag` to run.
    #[test]
    fn command_tree() {
        let root = Cli::command();
        root.clone().debug_assert();
        let mut stack = vec![root];
        while let Some(command) = stack.pop() {
            let name = command.get_name().to_string();
            assert!(command.get_about().is_some(), "{name} has no help");
            let long = command.get_long_about().map(|text| text.to_string());
            assert!(
                long.is_some_and(|text| text.contains("Example: iof-conformance ")),
                "{name} has no example"
            );
            for argument in command.get_arguments() {
                assert!(
                    !(argument.is_required_set() && argument.get_long().is_some()),
                    "{name} requires --{}",
                    argument.get_long().unwrap_or_default()
                );
            }
            stack.extend(command.get_subcommands().cloned());
        }
    }
}
