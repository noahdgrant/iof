//! `iof`, the operator's command-line tool. The commands are in the library; this reads the
//! settings, runs one and prints its answer.

use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use iof_cli::{Cli, Error, Noun};
use iof_client::{ATTEMPTS, Client};

/// The wait before the first retry of a call that failed for a reason that can pass.
const FIRST_WAIT: Duration = Duration::from_secs(1);

/// How long one attempt waits for the server's whole answer.
const TIMEOUT: Duration = Duration::from_secs(30);

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(&cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("iof: {error}");
            ExitCode::from(error.exit_code())
        }
    }
}

fn run(cli: &Cli) -> Result<(), Error> {
    // It calls no server, so it needs neither the server nor a key.
    if let Noun::Convert(invocation) = &cli.command {
        return iof_cli::convert::run(invocation);
    }
    // IoF's guides need neither; the plugins' are read when both are given.
    if let Noun::Docs(docs) = &cli.command {
        let reach = iof_cli::docs::Reach {
            server: cli.server.as_deref().filter(|server| !server.is_empty()),
            key: std::env::var("IOF_KEY").ok().filter(|key| !key.is_empty()),
            project: cli.project.as_deref().filter(|project| !project.is_empty()),
        };
        print!("{}", iof_cli::docs::run(docs, &reach)?);
        return Ok(());
    }
    if let Some(help) = iof_cli::own_help(&cli.command) {
        print!("{help}");
        return Ok(());
    }
    let server = cli
        .server
        .as_deref()
        .ok_or_else(|| Error::CannotRun("no server: set IOF_SERVER or pass --server".to_owned()))?;
    let key = std::env::var("IOF_KEY")
        .ok()
        .filter(|key| !key.is_empty())
        .ok_or_else(|| Error::CannotRun("no operator key: set IOF_KEY".to_owned()))?;
    let mut client = Client::new(server, &key, FIRST_WAIT, TIMEOUT)?.on_retry(|error, attempt| {
        eprintln!("iof: {error}; retrying ({attempt} of {ATTEMPTS})");
    });
    if let Some(project) = cli.project.as_deref().filter(|project| !project.is_empty()) {
        client = client.in_project(project)?;
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| Error::CannotRun(format!("cannot set up calls: {error}")))?;
    if let Some(text) = runtime.block_on(iof_cli::run(client, &cli.command))? {
        print!("{text}");
    }
    Ok(())
}
