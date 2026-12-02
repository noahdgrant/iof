//! `iof-server`, the IoF server program.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use iof_server::{config::Config, database, keys, server};

/// The IoF server.
///
/// Example: iof-server serve /etc/iof/iof.toml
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
    /// Serve the APIs, over HTTPS or, when the configuration says so, plain HTTP.
    ///
    /// Applies any migrations the database lacks first. It refuses to start while another
    /// iof-server holds the lock next to the database. Once listening it prints
    /// "iof-server: serving <scheme>://<address>" on stderr.
    ///
    /// Example: iof-server serve /etc/iof/iof.toml
    Serve {
        /// The configuration file, in TOML.
        config: PathBuf,
    },
    /// Write a consistent copy of the database to a new file, while the server runs or not.
    ///
    /// It refuses a file that already holds data. To restore it, use iof-server restore.
    ///
    /// Example: iof-server backup /etc/iof/iof.toml /var/backups/iof.db
    Backup {
        /// The configuration file, in TOML.
        config: PathBuf,
        /// The file to write the copy to.
        path: PathBuf,
    },
    /// Put a backup in place of the database. Stop the server first.
    ///
    /// It brings back the state at the time of the backup and loses every later action,
    /// kills included. It refuses a file that is not a whole backup of an IoF database,
    /// while another iof-server holds the lock, and while a journal is left beside the
    /// database by a server that stopped during a write.
    ///
    /// Example: iof-server restore /etc/iof/iof.toml /var/backups/iof.db
    Restore {
        /// The configuration file, in TOML.
        config: PathBuf,
        /// The backup to put in place of the database.
        path: PathBuf,
    },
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
        Command::Serve { config } => serve(&config),
        Command::Backup { config, path } => backup(&config, &path),
        Command::Restore { config, path } => restore(&config, &path),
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

fn serve(config: &Path) -> Result<(), String> {
    let config = Config::load(config)?;
    let _lock = database::lock(&config.database)?;
    runtime()?.block_on(async {
        database::migrate(&config.database).await?;
        server::serve(&config, |scheme, address| {
            eprintln!("iof-server: serving {scheme}://{address}");
        })
        .await
    })
}

fn migrate(config: &Path) -> Result<(), String> {
    let config = Config::load(config)?;
    let _lock = database::lock(&config.database)?;
    runtime()?.block_on(database::migrate(&config.database))
}

fn backup(config: &Path, path: &Path) -> Result<(), String> {
    let config = Config::load(config)?;
    runtime()?.block_on(database::backup(&config.database, path))
}

fn restore(config: &Path, path: &Path) -> Result<(), String> {
    let config = Config::load(config)?;
    let _lock = database::lock(&config.database)?;
    runtime()?.block_on(database::restore(&config.database, path))
}

fn runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("cannot start the runtime: {error}"))
}

fn init(config: &Path, name: &str) -> Result<(), String> {
    let config = Config::load(config)?;
    let _lock = database::lock(&config.database)?;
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
