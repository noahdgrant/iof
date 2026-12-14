//! `iof-server`, the IoF server program.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use iof_server::database::Location;
use iof_server::{api, config::Config, database, keys, server};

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
    /// The copy is a SQLite file, from SQLite or PostgreSQL. It refuses a file that
    /// already holds data. To restore it, use iof-server restore.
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
    /// disabling a flag included. It refuses a file that is not a whole backup of an IoF database,
    /// while another iof-server is serving the database, and, on SQLite, when what the
    /// stopped server left beside a damaged database cannot be rolled into it.
    ///
    /// Example: iof-server restore /etc/iof/iof.toml /var/backups/iof.db
    Restore {
        /// The configuration file, in TOML.
        config: PathBuf,
        /// The backup to put in place of the database.
        path: PathBuf,
    },
    /// Move an install from a SQLite file to the PostgreSQL database of the configuration.
    ///
    /// The configuration chooses [postgres]. Everything moves: flags, devices, groups,
    /// settings, people, keys, plugins and the change logs. Signing keys are not in the
    /// database, so keep the configuration's signers as they were. Stop every iof-server
    /// first. It refuses a PostgreSQL database that already holds an install, and leaves
    /// the SQLite file as it was.
    ///
    /// Example: iof-server move /etc/iof/iof.toml /var/lib/iof/iof.db
    Move {
        /// The configuration file, in TOML.
        config: PathBuf,
        /// The SQLite file of the install to move.
        path: PathBuf,
    },
    /// Change the plugin settings of the whole install to the configuration's.
    ///
    /// The settings are require_plugin_signatures and [plugin_maximum]. A copy on
    /// PostgreSQL refuses to start with other values than the install's, so this is how
    /// they change; serving copies follow at once, and every other copy's configuration
    /// needs the same values. On SQLite the server applies them as it starts, so stop it
    /// first. Each change is printed on stdout as "setting: before -> after".
    ///
    /// Example: iof-server apply-plugin-settings /etc/iof/iof.toml --dry-run
    ApplyPluginSettings {
        /// The configuration file, in TOML.
        config: PathBuf,
        /// Print what would change, and change nothing.
        #[arg(long)]
        dry_run: bool,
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
    /// Create the database if needed and the first admin key, and print the key.
    ///
    /// The key has the admin role for every device. It is printed once on stdout and only
    /// its fingerprint is stored. Init refuses while an admin key for every device that is
    /// not revoked exists, so running it again creates no second key; once none is left it
    /// works again.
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
        Command::Move { config, path } => move_install(&config, &path),
        Command::ApplyPluginSettings { config, dry_run } => apply_plugin_settings(&config, dry_run),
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

/// Takes the lock of a SQLite file, which one copy of the server uses at a time. Copies
/// share a PostgreSQL database.
fn lock(location: &Location) -> Result<Option<File>, String> {
    match location {
        Location::Sqlite(path) => database::lock(path).map(Some),
        Location::Postgres(_) => Ok(None),
    }
}

fn serve(config: &Path) -> Result<(), String> {
    let config = Config::load(config)?;
    let _lock = lock(&config.database)?;
    runtime()?.block_on(async {
        // On PostgreSQL the server migrates as it joins the install.
        if matches!(config.database, Location::Sqlite(_)) {
            database::migrate(&config.database).await?;
        }
        server::serve(&config, |scheme, address| {
            eprintln!("iof-server: serving {scheme}://{address}");
        })
        .await
    })
}

fn migrate(config: &Path) -> Result<(), String> {
    let config = Config::load(config)?;
    let _lock = lock(&config.database)?;
    runtime()?.block_on(database::migrate(&config.database))
}

fn apply_plugin_settings(config: &Path, dry_run: bool) -> Result<(), String> {
    let config = Config::load(config)?;
    let _lock = lock(&config.database)?;
    let changes = runtime()?.block_on(server::apply_plugin_settings(&config, dry_run))?;
    if changes.is_empty() {
        eprintln!("iof-server: the install already has these settings");
    }
    for change in changes {
        println!("{change}");
    }
    Ok(())
}

fn backup(config: &Path, path: &Path) -> Result<(), String> {
    let config = Config::load(config)?;
    runtime()?.block_on(database::backup(&config.database, path))
}

fn restore(config: &Path, path: &Path) -> Result<(), String> {
    let config = Config::load(config)?;
    let _lock = lock(&config.database)?;
    runtime()?.block_on(database::restore(&config.database, path))
}

fn move_install(config: &Path, path: &Path) -> Result<(), String> {
    let config = Config::load(config)?;
    // Taking the lock would create a file beside a path that names nothing.
    if !path.is_file() {
        return Err(format!("{} is not a file", path.display()));
    }
    let _lock = database::lock(path)?;
    runtime()?.block_on(database::move_to_postgres(&config.database, path))?;
    eprintln!("iof-server: moved {} to PostgreSQL", path.display());
    Ok(())
}

fn runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("cannot start the runtime: {error}"))
}

fn init(config: &Path, name: &str) -> Result<(), String> {
    let config = Config::load(config)?;
    let _lock = lock(&config.database)?;
    let now = api::system_time();
    let token = runtime()?.block_on(async {
        database::migrate(&config.database).await?;
        let pool = database::pool(&config.database).await?;
        let mut connection = pool.acquire().await.map_err(|error| error.to_string())?;
        keys::create_first_admin(&mut connection, name, now).await
    })?;
    println!("{token}");
    eprintln!("iof-server: created the admin key \"{name}\". It is shown once: store it now.");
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
