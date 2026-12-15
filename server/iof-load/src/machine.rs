//! What the harness reads of the machine and of each server copy's process, from Linux's
//! `/proc`, and the size of the servers' database.

use std::path::{Path, PathBuf};

use crate::results::Machine;

/// Clock ticks a second in `/proc/<pid>/stat`: Linux gives user space `USER_HZ`, which is
/// 100 on every architecture it runs on.
const TICKS: f64 = 100.0;

/// A server copy's process.
#[derive(Debug, Clone, Copy)]
pub struct Process(pub u32);

impl Process {
    /// The CPU time it has used, user and system, in seconds.
    pub fn cpu_seconds(self) -> Result<f64, String> {
        cpu_seconds(&read(&self.path("stat"))?)
    }

    /// The most memory it has held at once.
    pub fn peak_memory_bytes(self) -> Result<u64, String> {
        let status = read(&self.path("status"))?;
        kib(&status, "VmHWM:").ok_or_else(|| format!("process {}: no VmHWM", self.0))
    }

    fn path(self, name: &str) -> PathBuf {
        Path::new("/proc").join(self.0.to_string()).join(name)
    }
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
}

/// The user and system time in a `/proc/<pid>/stat` line: its 14th and 15th fields. The
/// second field, the program's name, may hold spaces, so fields are counted after its `)`.
fn cpu_seconds(stat: &str) -> Result<f64, String> {
    let rest = stat
        .rsplit_once(')')
        .map(|(_, rest)| rest)
        .ok_or("no program name in /proc stat")?;
    let fields: Vec<&str> = rest.split_whitespace().collect();
    let ticks = |at: usize| -> Result<u64, String> {
        fields
            .get(at)
            .and_then(|field| field.parse().ok())
            .ok_or_else(|| format!("no CPU time in /proc stat: {stat}"))
    };
    // After the name come the state (field 3) and so on: utime is field 14, stime 15.
    Ok((ticks(11)? + ticks(12)?) as f64 / TICKS)
}

/// The value in bytes of a `<label> <n> kB` line.
fn kib(text: &str, label: &str) -> Option<u64> {
    let line = text.lines().find(|line| line.starts_with(label))?;
    let n: u64 = line[label.len()..]
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    Some(n * 1024)
}

/// The machine: its CPUs and memory.
pub fn machine() -> Machine {
    let cpuinfo = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let meminfo = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    Machine {
        cpus: std::thread::available_parallelism().map_or(1, |n| n.get()),
        cpu_model: cpu_model(&cpuinfo),
        memory_bytes: kib(&meminfo, "MemTotal:"),
    }
}

fn cpu_model(cpuinfo: &str) -> Option<String> {
    cpuinfo
        .lines()
        .find(|line| line.starts_with("model name"))
        .and_then(|line| line.split_once(':'))
        .map(|(_, model)| model.trim().to_owned())
}

/// Where the servers keep their data.
#[derive(Debug, Clone)]
pub enum Database {
    /// The SQLite file.
    Sqlite(PathBuf),
    /// The connection URL of the PostgreSQL database.
    Postgres(String),
}

impl Database {
    pub fn kind(&self) -> &'static str {
        match self {
            Database::Sqlite(_) => "sqlite",
            Database::Postgres(_) => "postgres",
        }
    }

    /// Its size on disk: the SQLite file with its journal files, or what PostgreSQL gives
    /// for the database.
    pub async fn bytes(&self) -> Result<u64, String> {
        match self {
            Database::Sqlite(path) => Ok(sqlite_bytes(path)),
            Database::Postgres(url) => {
                let mut connection = <sqlx::PgConnection as sqlx::Connection>::connect(url)
                    .await
                    .map_err(|error| format!("PostgreSQL: {error}"))?;
                let (bytes,): (i64,) =
                    sqlx::query_as("SELECT pg_database_size(current_database())")
                        .fetch_one(&mut connection)
                        .await
                        .map_err(|error| format!("PostgreSQL: {error}"))?;
                Ok(bytes.max(0) as u64)
            }
        }
    }
}

fn sqlite_bytes(path: &Path) -> u64 {
    ["", "-wal", "-shm"]
        .iter()
        .filter_map(|suffix| {
            let mut name = path.as_os_str().to_owned();
            name.push(suffix);
            std::fs::metadata(PathBuf::from(name)).ok()
        })
        .map(|metadata| metadata.len())
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_cpu_time_after_a_name_with_spaces() {
        let stat = "4242 (iof server) S 1 2 3 4 5 6 7 8 9 10 250 150 0 0 20 0 9 0 100 2000 300";
        assert_eq!(cpu_seconds(stat).unwrap(), 4.0);
        assert!(cpu_seconds("4242 (x) S 1").is_err());
    }

    #[test]
    fn reads_a_size_in_kib() {
        let status = "Name:\tiof-server\nVmHWM:\t   2048 kB\nVmRSS:\t 1024 kB\n";
        assert_eq!(kib(status, "VmHWM:"), Some(2 * 1024 * 1024));
        assert_eq!(kib(status, "VmSwap:"), None);
    }

    #[test]
    fn reads_this_process_and_machine() {
        let me = Process(std::process::id());
        assert!(me.cpu_seconds().unwrap() >= 0.0);
        assert!(me.peak_memory_bytes().unwrap() > 0);
        let machine = machine();
        assert!(machine.cpus > 0);
        assert!(machine.memory_bytes.unwrap() > 0);
    }

    #[test]
    fn names_the_cpu_model() {
        let cpuinfo = "processor\t: 0\nmodel name\t: Test CPU @ 2.0GHz\n";
        assert_eq!(cpu_model(cpuinfo).as_deref(), Some("Test CPU @ 2.0GHz"));
        assert_eq!(cpu_model(""), None);
    }

    #[tokio::test]
    async fn a_sqlite_database_counts_its_journal_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("iof.db");
        std::fs::write(&path, [0; 100]).unwrap();
        std::fs::write(dir.path().join("iof.db-wal"), [0; 20]).unwrap();
        let database = Database::Sqlite(path);
        assert_eq!(database.bytes().await.unwrap(), 120);
        assert_eq!(database.kind(), "sqlite");
    }
}
