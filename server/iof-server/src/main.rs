//! `iof-server`, the IoF server program.

use std::fs::File;
use std::net::SocketAddr;
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use iof_server::config::Transport;
use iof_server::database::Location;
use iof_server::install::{self, Database, Settings};
use iof_server::{api, config::Config, database, keys, open_files, server};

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
    /// SIGTERM or SIGINT stops it once the requests under way are answered, within
    /// stop_timeout_seconds. A second one stops it at once.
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
    /// Write the configuration file and a new signing key for a new install, then stop.
    ///
    /// Every value is a flag, and none has a default: a missing one stops it, names the
    /// flag and writes nothing. The key file is readable only by its owner. The key's
    /// public half is printed on stdout as C source, a struct iof_key with --key-id, for
    /// the firmware. Keep an offline copy of the key: if it is lost, no device accepts a
    /// new flag set until it runs firmware that holds another key. It overwrites nothing:
    /// run again with the same values, it changes nothing and says so. Run init next.
    ///
    /// Example: iof-server configure /etc/iof/iof.toml --listen 0.0.0.0:8443 --database /var/lib/iof/iof.db --tls-cert /etc/iof/tls-cert.pem --tls-key /etc/iof/tls-key.pem --max-body-bytes 65536 --request-timeout-seconds 30 --rate-limit-requests 600 --rate-limit-window-seconds 60 --key-id 1
    Configure {
        /// The configuration file to write, in TOML.
        config: PathBuf,
        #[command(flatten)]
        flags: Box<ConfigureFlags>,
    },
    /// Create the database if needed and the first admin key, and print the key.
    ///
    /// The key is a system admin's. It is printed once on stdout and only its fingerprint is
    /// stored. Init refuses while a system admin key that is not revoked exists, so running it again creates no second key; once none is left it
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

/// The values `configure` writes. Each is optional to clap so that `configure` itself
/// names the one that is missing.
#[derive(Args)]
struct ConfigureFlags {
    /// The address and port the server listens on (listen).
    #[arg(long)]
    listen: Option<SocketAddr>,
    /// The SQLite file of the install (database).
    #[arg(long, conflicts_with = "postgres_url_file")]
    database: Option<PathBuf>,
    /// A file only its owner can read, holding the postgres:// URL, to use PostgreSQL in
    /// place of SQLite ([postgres] url_file).
    #[arg(long, requires_all = ["postgres_connections", "stop_notice_seconds"])]
    postgres_url_file: Option<PathBuf>,
    /// How many connections each copy holds for requests on PostgreSQL, at least 2, and as
    /// many again for authentication and for plugins' turns ([postgres] connections).
    #[arg(long, requires = "postgres_url_file")]
    postgres_connections: Option<std::num::NonZeroU32>,
    /// How long a copy on PostgreSQL that is told to stop goes on accepting requests after
    /// it says it cannot serve, for the load balancer to notice; 0 with none ([postgres]
    /// stop_notice_seconds).
    #[arg(long, requires = "postgres_url_file")]
    stop_notice_seconds: Option<u64>,
    /// The TLS certificate chain, in PEM (tls_cert).
    #[arg(long, requires = "tls_key", conflicts_with = "insecure_http")]
    tls_cert: Option<PathBuf>,
    /// The TLS certificate's private key, in PEM (tls_key).
    #[arg(long, requires = "tls_cert")]
    tls_key: Option<PathBuf>,
    /// Serve plain HTTP, behind a proxy that adds TLS, in place of HTTPS (insecure_http).
    #[arg(long)]
    insecure_http: bool,
    /// The largest request body the server accepts.
    #[arg(long)]
    max_body_bytes: Option<u64>,
    /// How long the server waits for a request, from the TLS handshake to its answer.
    #[arg(long)]
    request_timeout_seconds: Option<NonZeroU64>,
    /// How long a request may wait for the database in all, under
    /// --request-timeout-seconds (database_wait_ms).
    #[arg(long)]
    database_wait_ms: Option<NonZeroU64>,
    /// How many requests each peer may make in each window.
    #[arg(long)]
    rate_limit_requests: Option<NonZeroU64>,
    /// The window of --rate-limit-requests.
    #[arg(long)]
    rate_limit_window_seconds: Option<NonZeroU64>,
    /// The file to write the signing key to. signing-key.pem beside the configuration
    /// when left out.
    #[arg(long)]
    signing_key: Option<PathBuf>,
    /// The ID the firmware knows the signing key by ([signer] key_id).
    #[arg(long)]
    key_id: Option<u64>,
}

impl ConfigureFlags {
    /// The settings, or the sentence that names every flag that is missing.
    fn settings(self, config: &Path) -> Result<Settings, String> {
        let mut missing = Vec::new();
        let mut need = |value: bool, flag: &str| {
            if !value {
                missing.push(flag.to_owned());
            }
        };
        need(self.listen.is_some(), "--listen");
        let database = match (self.database, self.postgres_url_file) {
            (Some(path), _) => Some(Database::Sqlite(path)),
            (None, Some(url_file)) => Some(Database::Postgres {
                url_file,
                connections: self
                    .postgres_connections
                    .map_or(0, std::num::NonZeroU32::get),
                stop_notice_seconds: self.stop_notice_seconds.unwrap_or_default(),
            }),
            (None, None) => None,
        };
        need(database.is_some(), "--database (or --postgres-url-file)");
        need(
            self.tls_cert.is_some() || self.insecure_http,
            "--tls-cert and --tls-key (or --insecure-http)",
        );
        need(self.max_body_bytes.is_some(), "--max-body-bytes");
        need(
            self.request_timeout_seconds.is_some(),
            "--request-timeout-seconds",
        );
        need(self.database_wait_ms.is_some(), "--database-wait-ms");
        need(self.rate_limit_requests.is_some(), "--rate-limit-requests");
        need(
            self.rate_limit_window_seconds.is_some(),
            "--rate-limit-window-seconds",
        );
        need(self.key_id.is_some(), "--key-id");
        let (
            Some(listen),
            Some(database),
            Some(max_body_bytes),
            Some(request_timeout_seconds),
            Some(database_wait_ms),
            Some(rate_limit_requests),
            Some(rate_limit_window_seconds),
            Some(key_id),
            true,
        ) = (
            self.listen,
            database,
            self.max_body_bytes,
            self.request_timeout_seconds,
            self.database_wait_ms,
            self.rate_limit_requests,
            self.rate_limit_window_seconds,
            self.key_id,
            missing.is_empty(),
        )
        else {
            return Err(format!(
                "wrote nothing: each of these needs a value, and none has a default: {}",
                missing.join(", ")
            ));
        };
        let transport = match (self.tls_cert, self.tls_key) {
            (Some(cert), Some(key)) => Transport::Https { cert, key },
            _ => Transport::Http,
        };
        let signing_key = self.signing_key.unwrap_or_else(|| {
            config
                .parent()
                .unwrap_or(Path::new("."))
                .join("signing-key.pem")
        });
        Ok(Settings {
            listen,
            database,
            transport,
            max_body_bytes,
            request_timeout_seconds,
            database_wait_ms,
            rate_limit_requests,
            rate_limit_window_seconds,
            signing_key,
            key_id,
        })
    }
}

fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::Serve { config } => serve(&config),
        Command::Backup { config, path } => backup(&config, &path),
        Command::Restore { config, path } => restore(&config, &path),
        Command::Move { config, path } => move_install(&config, &path),
        Command::ApplyPluginSettings { config, dry_run } => apply_plugin_settings(&config, dry_run),
        Command::Migrate { config } => migrate(&config),
        Command::Configure { config, flags } => configure(&config, *flags),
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
    open_files::raise();
    let _lock = lock(&config.database)?;
    let runtime = runtime()?;
    let served = runtime.block_on(async {
        // On PostgreSQL the server migrates as it joins the install.
        if matches!(config.database, Location::Sqlite(_)) {
            database::migrate(&config.database).await?;
        }
        server::serve(&config, |scheme, address| {
            eprintln!("iof-server: serving {scheme}://{address}");
            if config.not_for_production {
                eprintln!(
                    "iof-server: this install is for trying IoF and not for production: \
                     not_for_production = true"
                );
            }
        })
        .await
    });
    // A stop does not wait for a count of the fleet still running for a caller that is gone.
    runtime.shutdown_background();
    served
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

fn configure(config: &Path, flags: ConfigureFlags) -> Result<(), String> {
    let settings = flags.settings(config)?;
    let written = install::write(config, &settings)?;
    print!("{}", install::c_source(settings.key_id, &written.point));
    let key = std::path::absolute(&settings.signing_key).unwrap_or(settings.signing_key);
    if written.changed {
        eprintln!(
            "iof-server: wrote {} and the signing key {}, which only its owner can read.",
            config.display(),
            key.display()
        );
    } else {
        eprintln!(
            "iof-server: {} and {} are already as these flags would write them: changed nothing.",
            config.display(),
            key.display()
        );
    }
    eprintln!(
        "iof-server: keep an offline copy of {}. Anyone who holds it can sign flag sets your \
         devices accept, and if it is lost no device accepts a new set until it runs firmware \
         that holds another key. Give the public key above, with its key ID, to the firmware \
         developer. Next, run iof-server init {} <name>.",
        key.display(),
        config.display()
    );
    Ok(())
}

fn init(config: &Path, name: &str) -> Result<(), String> {
    let config = Config::load(config)?;
    let _lock = lock(&config.database)?;
    let now = api::system_time();
    let token = runtime()?.block_on(async {
        database::migrate(&config.database).await?;
        let pool = database::pool(&config.database).await?;
        keys::create_first_admin(&pool, name, now).await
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
