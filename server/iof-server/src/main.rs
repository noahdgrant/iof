//! `iof-server`, the IoF server program.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use iof_server::{config::Config, database, keys};

/// The IoF server.
///
/// Example: iof-server init /etc/iof/iof.toml alice
///
/// Exit codes: 0 it did what was asked, 2 it could not (the reason is on stderr).
#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Create the database named in the configuration, apply its migrations and exit.
    ///
    /// Safe to run again: it applies only the migrations the database lacks.
    ///
    /// Example: iof-server migrate /etc/iof/iof.toml
    Migrate {
        /// The configuration file, in TOML.
        config: PathBuf,
    },
    /// Create the database if needed and the first operator key, and print the key.
    ///
    /// The key is printed once on stdout and only its fingerprint is stored. Init refuses
    /// while an operator key that is not revoked exists, so running it again creates no
    /// second key; once every operator key is revoked it works again.
    ///
    /// Example: iof-server init /etc/iof/iof.toml alice
    Init {
        /// The configuration file, in TOML.
        config: PathBuf,
        /// The operator's name. The change log names the operator by it.
        name: String,
    },
}

fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::Migrate { config } => migrate(&config),
        Command::Init { config, name } => init(&config, &name),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("iof-server: {message}");
            ExitCode::from(2)
        }
    }
}

fn runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("cannot start the runtime: {error}"))
}

fn migrate(config: &std::path::Path) -> Result<(), String> {
    let config = Config::load(config)?;
    runtime()?.block_on(database::migrate(&config.database))
}

fn init(config: &std::path::Path, name: &str) -> Result<(), String> {
    let config = Config::load(config)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|error| format!("the clock is before 1970: {error}"))?
        .as_millis();
    let now = i64::try_from(now).map_err(|_| "the clock is out of range".to_string())?;
    let token = runtime()?.block_on(async {
        database::migrate(&config.database).await?;
        let mut connection = database::open(&config.database).await?;
        keys::create_first_operator(&mut connection, name, now).await
    })?;
    println!("{token}");
    eprintln!("iof-server: created the operator key \"{name}\". It is shown once: store it now.");
    Ok(())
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
                long.is_some_and(|text| text.contains("Example: iof-server ")),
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
