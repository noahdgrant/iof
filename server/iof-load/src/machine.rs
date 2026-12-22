//! What the harness reads of the machine and of each server copy's process, from Linux's
//! `/proc`, and the size of the servers' database.

use std::path::{Path, PathBuf};

use crate::results::{Machine, Throttling};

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

/// A server copy's cgroup, such as `/sys/fs/cgroup/system.slice/iof-copy-1.scope`, which a
/// CPU quota holds back.
#[derive(Debug, Clone)]
pub struct Cgroup(pub PathBuf);

impl Cgroup {
    /// What its `cpu.stat` has counted so far.
    pub fn cpu_stat(&self) -> Result<CpuStat, String> {
        let path = self.0.join("cpu.stat");
        cpu_stat(&read(&path)?).map_err(|error| format!("{}: {error}", path.display()))
    }
}

/// The throttling counts of a cgroup's `cpu.stat`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CpuStat {
    pub nr_periods: u64,
    pub nr_throttled: u64,
    pub throttled_usec: u64,
}

impl CpuStat {
    /// What was counted from `before` to this.
    pub fn since(self, before: CpuStat) -> Throttling {
        Throttling {
            periods: self.nr_periods.saturating_sub(before.nr_periods),
            throttled_periods: self.nr_throttled.saturating_sub(before.nr_throttled),
            throttled_usec: self.throttled_usec.saturating_sub(before.throttled_usec),
        }
    }
}

/// The counts of a `cpu.stat`, whose lines are each `<name> <n>`. A cgroup with no CPU
/// quota's controller has no `nr_periods`, which is an error: it cannot say it was held
/// back.
fn cpu_stat(text: &str) -> Result<CpuStat, String> {
    let count = |name: &str| -> Result<u64, String> {
        text.lines()
            .filter_map(|line| line.split_once(' '))
            .find(|(key, _)| *key == name)
            .and_then(|(_, value)| value.trim().parse().ok())
            .ok_or_else(|| format!("no {name}: is the cpu controller on for the cgroup?"))
    };
    Ok(CpuStat {
        nr_periods: count("nr_periods")?,
        nr_throttled: count("nr_throttled")?,
        throttled_usec: count("throttled_usec")?,
    })
}

/// The CPU time this process, the harness, has used, in seconds.
pub fn harness_cpu_seconds() -> Result<f64, String> {
    cpu_seconds(&read(Path::new("/proc/self/stat"))?)
}

/// The CPU time every CPU of the machine has spent busy, in seconds: all of `/proc/stat`'s
/// first line but idle and waiting on I/O.
pub fn busy_seconds() -> Result<f64, String> {
    busy(&read(Path::new("/proc/stat"))?)
}

fn busy(stat: &str) -> Result<f64, String> {
    let line = stat
        .lines()
        .find(|line| line.starts_with("cpu "))
        .ok_or("no cpu line in /proc/stat")?;
    let ticks: Vec<u64> = line
        .split_whitespace()
        .skip(1)
        .map(|field| field.parse().map_err(|_| format!("/proc/stat: {line}")))
        .collect::<Result<_, _>>()?;
    // user nice system idle iowait irq softirq steal, then guest time, which user holds.
    if ticks.len() < 8 {
        return Err(format!("/proc/stat: {line}"));
    }
    let busy = ticks[..8].iter().sum::<u64>() - ticks[3] - ticks[4];
    Ok(busy as f64 / TICKS)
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
    fn reads_a_cgroups_throttling() {
        let stat = "usage_usec 900\nuser_usec 600\nsystem_usec 300\nnr_periods 40\n\
                    nr_throttled 30\nthrottled_usec 1500\nnr_bursts 0\nburst_usec 0\n";
        let after = cpu_stat(stat).unwrap();
        assert_eq!(
            after,
            CpuStat {
                nr_periods: 40,
                nr_throttled: 30,
                throttled_usec: 1500
            }
        );
        let before = CpuStat {
            nr_periods: 10,
            nr_throttled: 5,
            throttled_usec: 500,
        };
        assert_eq!(
            after.since(before),
            Throttling {
                periods: 30,
                throttled_periods: 25,
                throttled_usec: 1000
            }
        );
        let error = cpu_stat("usage_usec 900\n").unwrap_err();
        assert!(error.contains("nr_periods"), "{error}");
    }

    #[test]
    fn reads_the_machines_busy_time() {
        let stat = "cpu  100 20 30 1000 50 5 5 10 7 0\ncpu0 1 2 3 4 5 6 7 8 0 0\n";
        assert_eq!(busy(stat).unwrap(), 1.7);
        assert!(busy("cpu0 1 2\n").is_err());
        assert!(busy_seconds().unwrap() > 0.0);
        assert!(harness_cpu_seconds().unwrap() >= 0.0);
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
