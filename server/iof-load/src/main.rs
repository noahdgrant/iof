//! `iof-load`, the load harness (IOF-248, IOF-249): a fake connector that checks a simulated
//! fleet, of the size and check-in pattern a scenario file gives, in with running `iof-server`
//! copies, and writes what it measured to a results file. scripts/load.sh starts the servers
//! and runs it.

mod machine;
mod receivers;
mod report;
mod results;
mod run;
mod scenario;
mod set;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};

use crate::machine::{Cgroup, Database, Process};
use crate::scenario::Scenario;

#[derive(Parser)]
#[command(name = "iof-load", version, about = "The IoF load harness")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Runs a scenario against running servers, on this machine, and writes the results.
    Run(Run),
}

#[derive(Args)]
struct Run {
    /// The scenario file: the fleet and its check-in pattern.
    #[arg(long)]
    scenario: PathBuf,
    /// A file holding an operator key that may create keys, flags and groups.
    #[arg(long)]
    operator_key_file: PathBuf,
    /// A server copy's URL; give one for each copy. Devices are spread over them.
    #[arg(long = "server", required = true)]
    servers: Vec<String>,
    /// The process ID of each copy, in the order of --server, for its CPU and memory.
    #[arg(long = "server-pid", required = true)]
    server_pids: Vec<u32>,
    /// The cgroup folder of each copy, in the order of --server, when each runs in one
    /// of its own under a CPU quota, for how the quota held it back. Give one for each
    /// copy, or none.
    #[arg(long = "server-cgroup")]
    server_cgroups: Vec<PathBuf>,
    /// The servers' SQLite file.
    #[arg(
        long,
        conflicts_with = "postgres_url_file",
        required_unless_present = "postgres_url_file"
    )]
    sqlite: Option<PathBuf>,
    /// A file holding the connection URL of the servers' PostgreSQL database.
    #[arg(long)]
    postgres_url_file: Option<PathBuf>,
    /// Where to write the results, as JSON.
    #[arg(long)]
    results: PathBuf,
    /// The name of an installed plugin, on, that the harness grants the fleet's check-in
    /// events, for a scenario with `receivers`.
    #[arg(long)]
    plugin: Option<String>,
}

fn main() -> ExitCode {
    let Command::Run(arguments) = Cli::parse().command;
    match run(arguments) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("iof-load: {error}");
            ExitCode::FAILURE
        }
    }
}

fn read(path: &PathBuf) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
}

fn run(
    Run {
        scenario,
        operator_key_file,
        servers,
        server_pids,
        server_cgroups,
        sqlite,
        postgres_url_file,
        results,
        plugin,
    }: Run,
) -> Result<ExitCode, String> {
    let parsed = Scenario::parse(&read(&scenario)?)
        .map_err(|error| format!("{}: {error}", scenario.display()))?;
    if servers.len() != server_pids.len() {
        return Err("give one --server-pid for each --server".into());
    }
    if !server_cgroups.is_empty() && server_cgroups.len() != servers.len() {
        return Err("give one --server-cgroup for each --server, or none".into());
    }
    if parsed.receivers && plugin.is_none() {
        return Err("the scenario has receivers: give --plugin".into());
    }
    let database = match (sqlite, postgres_url_file) {
        (Some(path), _) => Database::Sqlite(path),
        (None, Some(file)) => Database::Postgres(read(&file)?.trim().to_owned()),
        (None, None) => return Err("give --sqlite or --postgres-url-file".into()),
    };
    let target = run::Target {
        servers,
        processes: server_pids.into_iter().map(Process).collect(),
        cgroups: server_cgroups.into_iter().map(Cgroup).collect(),
        database,
        operator_key: read(&operator_key_file)?.trim().to_owned(),
        plugin,
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;
    let measured = runtime.block_on(run::run(parsed, target))?;
    let text = serde_json::to_string_pretty(&measured).map_err(|error| error.to_string())?;
    std::fs::write(&results, text + "\n")
        .map_err(|error| format!("{}: {error}", results.display()))?;
    let check_ins = &measured.check_ins;
    eprintln!(
        "iof-load: {} check-ins, {:.1} a second, {} failed, {} refused, {} late; median {:?} ms, 99th {:?} ms, 99.9th {:?} ms; disable {:?} s",
        check_ins.count,
        check_ins.per_second,
        check_ins.failed,
        check_ins.refused,
        check_ins.late,
        check_ins.latency_ms.median,
        check_ins.latency_ms.p99,
        check_ins.latency_ms.p99_9,
        measured.disable.seconds,
    );
    if check_ins.failed > 0 {
        eprintln!("iof-load: {} check-ins failed", check_ins.failed);
        return Ok(ExitCode::FAILURE);
    }
    if measured.scenario.overload {
        return Ok(ExitCode::SUCCESS);
    }
    if check_ins.refused > 0 {
        eprintln!(
            "iof-load: {} check-ins were refused with 503: the servers did not serve what the scenario offers",
            check_ins.refused
        );
        return Ok(ExitCode::FAILURE);
    }
    if measured.disable.seconds.is_none() {
        eprintln!(
            "iof-load: only {} of {} devices got the set that disables the flag before the run ended",
            measured.disable.devices, measured.scenario.devices
        );
        return Ok(ExitCode::FAILURE);
    }
    Ok(ExitCode::SUCCESS)
}
