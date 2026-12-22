//! The results file (IOF-249): the scenario, the servers and the machine it ran on, and every
//! measure. scripts/load-table.py reads it.

use std::time::Duration;

use serde::Serialize;

use crate::scenario::Scenario;

#[derive(Debug, Serialize)]
pub struct Results {
    pub scenario: Scenario,
    pub servers: Servers,
    pub machine: Machine,
    pub check_ins: CheckIns,
    pub disable: Disable,
    pub server: Server,
    pub cpu: Cpu,
    /// What the webhook endpoint and the plugin received, in a scenario with `receivers`.
    pub received: Option<crate::receivers::Received>,
    /// What PostgreSQL's MultiXacts cost over the run, on PostgreSQL.
    pub multixact: Option<crate::receivers::MultiXact>,
}

#[derive(Debug, Serialize)]
pub struct Servers {
    pub copies: usize,
    /// `sqlite` or `postgres`.
    pub database: &'static str,
}

/// The machine the harness and the servers ran on.
#[derive(Debug, Serialize)]
pub struct Machine {
    pub cpus: usize,
    pub cpu_model: Option<String>,
    pub memory_bytes: Option<u64>,
}

#[derive(Debug, Serialize)]
pub struct CheckIns {
    /// The check-ins answered during the run.
    pub count: usize,
    /// The check-ins that got no answer, or one that was neither a success nor a 503.
    pub failed: usize,
    /// The check-ins the server refused with 503, applying nothing: it was offered more
    /// than it serves (IOF-409). They are not failures, and not in `count`.
    pub refused: usize,
    /// The check-ins that were due before the device's last one was answered, so they went
    /// late. Their latency counts the wait.
    pub late: usize,
    /// The check-ins answered over the run's length: the load the scenario offers, which a
    /// server that keeps up meets.
    pub per_second: f64,
    pub latency_ms: Latency,
}

/// From when each check-in was due to its whole answer.
#[derive(Debug, PartialEq, Serialize)]
pub struct Latency {
    pub median: Option<f64>,
    pub p99: Option<f64>,
    pub p99_9: Option<f64>,
}

impl Latency {
    /// The percentiles of `times`, by nearest rank; none when there are no times.
    pub fn of(mut times: Vec<Duration>) -> Self {
        times.sort();
        // In thousandths, so the rank is exact.
        let at = |thousandths: usize| {
            let rank = (thousandths * times.len()).div_ceil(1000);
            times
                .get(rank.max(1) - 1)
                .map(|time| time.as_secs_f64() * 1000.0)
        };
        Self {
            median: at(500),
            p99: at(990),
            p99_9: at(999),
        }
    }
}

/// The time from disabling a flag to the last device's set without it.
#[derive(Debug, Serialize)]
pub struct Disable {
    /// None when a device got no such set before the run ended.
    pub seconds: Option<f64>,
    /// The devices that got such a set.
    pub devices: usize,
}

#[derive(Debug, Serialize)]
pub struct Server {
    pub copies: Vec<Copy>,
    pub database_bytes: u64,
}

/// One server copy's process during the run.
#[derive(Debug, Serialize)]
pub struct Copy {
    /// The CPU time it used during the run.
    pub cpu_seconds: f64,
    /// That time over the run's length: how many CPUs it kept busy.
    pub cpu_cores: f64,
    /// The most memory it held at once since it started.
    pub peak_memory_bytes: u64,
    /// How its cgroup's CPU quota held it back during the run, when it ran in a cgroup of
    /// its own.
    pub throttling: Option<Throttling>,
}

/// What a cgroup's `cpu.stat` counted during the run.
#[derive(Debug, PartialEq, Serialize)]
pub struct Throttling {
    /// The quota's periods in which the cgroup had something to run.
    pub periods: u64,
    /// Those in which it used its whole quota and was held back.
    pub throttled_periods: u64,
    /// How long it was held back in all.
    pub throttled_usec: u64,
}

/// The machine's CPUs during the run, beside what the servers used.
#[derive(Debug, Serialize)]
pub struct Cpu {
    /// How many CPUs anything on the machine kept busy: the servers, the database if it
    /// runs here, the harness and whatever else ran.
    pub busy_cores: f64,
    /// How many the harness kept busy.
    pub harness_cores: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(values: impl IntoIterator<Item = u64>) -> Vec<Duration> {
        values.into_iter().map(Duration::from_millis).collect()
    }

    #[test]
    fn takes_each_percentile_by_nearest_rank() {
        let latency = Latency::of(ms((1..=1000).rev()));
        assert_eq!(latency.median, Some(500.0));
        assert_eq!(latency.p99, Some(990.0));
        assert_eq!(latency.p99_9, Some(999.0));
    }

    #[test]
    fn a_few_times_give_the_slowest_for_the_high_percentiles() {
        let latency = Latency::of(ms([3, 1, 2]));
        assert_eq!(latency.median, Some(2.0));
        assert_eq!(latency.p99, Some(3.0));
        assert_eq!(latency.p99_9, Some(3.0));
    }

    #[test]
    fn no_times_give_no_percentiles() {
        let latency = Latency::of(Vec::new());
        assert_eq!(
            latency,
            Latency {
                median: None,
                p99: None,
                p99_9: None
            }
        );
    }
}
