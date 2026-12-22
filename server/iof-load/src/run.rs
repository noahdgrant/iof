//! A run: the harness sets the servers up through the operator API, enrols the fleet, then
//! checks each device in on its schedule for the scenario's duration, as a connector would,
//! while it changes a flag for a share of the fleet and disables another (IOF-248, IOF-249).

use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use iof_client::{KeyKind, Scope, Setting};
use tokio::sync::Semaphore;
use tokio::time::{Instant, sleep_until};

use crate::machine::{self, Cgroup, CpuStat, Database, Process};
use crate::receivers::{self, Received};
use crate::report::{self, Header, On};
use crate::results::{CheckIns, Copy, Cpu, Disable, Latency, Results, Server, Servers};
use crate::scenario::Scenario;
use crate::set::{self, Set};

/// The servers the fleet checks in with.
pub struct Target {
    /// Each copy's URL, such as `http://127.0.0.1:8080`. Device `n` checks in with copy
    /// `n` modulo the number of copies, as behind a load balancer.
    pub servers: Vec<String>,
    /// Each copy's process, in the same order.
    pub processes: Vec<Process>,
    /// Each copy's cgroup, in the same order, when each runs in one of its own; or none.
    pub cgroups: Vec<Cgroup>,
    pub database: Database,
    /// An operator key that may create keys, flags and groups.
    pub operator_key: String,
    /// The installed plugin that receives the check-in events, in a scenario with
    /// `receivers`.
    pub plugin: Option<String>,
}

/// The group of the devices that have a flag turned on.
const CHANGING_GROUP: &str = "load-changing";
/// How many devices enrol at once.
const ENROLLING: usize = 64;
/// How long one check-in may take before it counts as failed.
const CHECK_IN_TIMEOUT: Duration = Duration::from_secs(60);
/// How many times an enrolling device checks in again after a 503, a second apart.
const ENROL_REFUSALS: usize = 120;

pub async fn run(scenario: Scenario, target: Target) -> Result<Results, String> {
    let operator = iof_client::Client::new(
        &target.servers[0],
        &target.operator_key,
        Duration::from_millis(500),
        CHECK_IN_TIMEOUT,
    )
    .map_err(|error| error.to_string())?;
    let flags = scenario.flag_names();
    let disabled_flag = flags[0].clone();
    let connector = operator
        .create_key("load-connector", KeyKind::Connector, None)
        .await
        .map_err(|error| format!("creating the connector key: {error}"))?
        .key;
    for name in &flags {
        operator
            .create_flag(name, "A flag of the load harness")
            .await
            .map_err(|error| format!("creating {name}: {error}"))?;
    }
    operator
        .set_flag(&disabled_flag, Scope::AllDevices, Setting::On)
        .await
        .map_err(|error| format!("turning {disabled_flag} on: {error}"))?;

    let http = reqwest::Client::builder()
        .timeout(CHECK_IN_TIMEOUT)
        .build()
        .map_err(|error| error.to_string())?;
    let shared = Arc::new(Shared {
        http,
        connector,
        flags: flags.clone(),
        disabled_flag: disabled_flag.clone(),
        overload: scenario.overload,
    });
    // Before the fleet enrols, so its first check-ins' events are received too.
    let endpoint = match (&target.plugin, scenario.receivers) {
        (Some(plugin), true) => {
            let endpoint = receivers::Endpoint::start().await?;
            receivers::register(&operator, &endpoint, plugin).await?;
            Some(endpoint)
        }
        _ => None,
    };
    let devices = enrol(&scenario, &target, &shared).await?;

    if scenario.changing_share > 0.0 {
        let changing: Vec<String> = (0..scenario.devices)
            .filter(|&n| scenario.changes(n))
            .map(|n| scenario.device_id(n))
            .collect();
        operator
            .create_group(CHANGING_GROUP)
            .await
            .map_err(|error| format!("creating the group: {error}"))?;
        operator
            .set_group_devices(CHANGING_GROUP, &changing)
            .await
            .map_err(|error| format!("filling the group: {error}"))?;
    }

    let cpu_before = cpu(&target.processes)?;
    let throttling_before = cpu_stats(&target.cgroups)?;
    let busy_before = machine::busy_seconds()?;
    let harness_before = machine::harness_cpu_seconds()?;
    let start = Instant::now();
    let end = start + scenario.duration();
    let multixact = match &target.database {
        Database::Postgres(url) => Some(receivers::Watch::start(url, end).await?),
        Database::Sqlite(_) => None,
    };
    // The change for the share that changes, at the start of the run.
    if scenario.changing_share > 0.0 {
        operator
            .set_flag(&flags[1], Scope::Group(CHANGING_GROUP), Setting::On)
            .await
            .map_err(|error| format!("turning {} on for the group: {error}", flags[1]))?;
    }
    let tasks: Vec<_> = devices
        .into_iter()
        .enumerate()
        .map(|(index, device)| {
            let shared = shared.clone();
            let first = start + scenario.offset(index);
            let back = scenario.reconnects(index).then(|| start + scenario.gap());
            let interval = scenario.interval();
            tokio::spawn(async move { device.live(&shared, first, back, interval, end).await })
        })
        .collect();
    sleep_until(start + scenario.disable_after()).await;
    let disabled_at = disable(&operator, &disabled_flag, scenario.overload.then_some(end)).await?;

    let mut times = Vec::new();
    let mut failed = 0;
    let mut refused = 0;
    let mut late = 0;
    let mut disable_seconds = Some(0.0f64);
    let mut disable_devices = 0;
    for task in tasks {
        let lived = task.await.map_err(|error| error.to_string())?;
        times.extend(lived.times);
        failed += lived.failed;
        refused += lived.refused;
        late += lived.late;
        match (lived.without_disabled_flag, disabled_at) {
            (Some(at), Some(disabled)) if at >= disabled => {
                disable_devices += 1;
                let seconds = (at - disabled).as_secs_f64();
                disable_seconds = disable_seconds.map(|most| most.max(seconds));
            }
            _ => disable_seconds = None,
        }
    }
    let elapsed = start.elapsed().as_secs_f64();
    let cpu_after = cpu(&target.processes)?;
    let throttling_after = cpu_stats(&target.cgroups)?;
    let busy = machine::busy_seconds()? - busy_before;
    let harness = machine::harness_cpu_seconds()? - harness_before;
    let mut throttling = throttling_after
        .into_iter()
        .zip(throttling_before)
        .map(|(after, before)| after.since(before));
    let mut copies = Vec::new();
    for ((process, before), after) in target.processes.iter().zip(cpu_before).zip(cpu_after) {
        copies.push(Copy {
            cpu_seconds: after - before,
            cpu_cores: (after - before) / elapsed,
            peak_memory_bytes: process.peak_memory_bytes()?,
            throttling: throttling.next(),
        });
    }
    let count = times.len();
    let multixact = match multixact {
        Some(watch) => Some(watch.finish().await?),
        None => None,
    };
    let received = match (endpoint, &target.database) {
        (Some(endpoint), database) => Some(Received {
            webhook_deliveries: endpoint.received(),
            plugin_events_queued: match database {
                Database::Postgres(url) => Some(receivers::plugin_events_queued(url).await?),
                Database::Sqlite(_) => None,
            },
        }),
        (None, _) => None,
    };
    Ok(Results {
        servers: Servers {
            copies: target.servers.len(),
            database: target.database.kind(),
        },
        machine: machine::machine(),
        check_ins: CheckIns {
            count,
            failed,
            refused,
            late,
            per_second: count as f64 / elapsed,
            latency_ms: Latency::of(times),
        },
        disable: Disable {
            seconds: disable_seconds,
            devices: disable_devices,
        },
        server: Server {
            copies,
            database_bytes: target.database.bytes().await?,
        },
        cpu: Cpu {
            busy_cores: busy / elapsed,
            harness_cores: harness / elapsed,
        },
        received,
        multixact,
        scenario,
    })
}

fn cpu(processes: &[Process]) -> Result<Vec<f64>, String> {
    processes
        .iter()
        .map(|process| process.cpu_seconds())
        .collect()
}

/// Disables the flag, and returns when the call that did began. With `until`, in a scenario
/// that offers more than the servers serve, a refusal with 503 is tried again a second later
/// until then, and one still refused then leaves the flag on: `None`.
async fn disable(
    operator: &iof_client::Client,
    flag: &str,
    until: Option<Instant>,
) -> Result<Option<Instant>, String> {
    loop {
        let at = Instant::now();
        match operator.disable_flag(flag).await {
            Ok(()) => return Ok(Some(at)),
            Err(error) if error.status() == Some(503) && until.is_some() => {
                if until.is_some_and(|until| Instant::now() + Duration::from_secs(1) >= until) {
                    eprintln!(
                        "iof-load: disabling {flag} was refused with 503 until the run ended"
                    );
                    return Ok(None);
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            Err(error) => return Err(format!("disabling {flag}: {error}")),
        }
    }
}

fn cpu_stats(cgroups: &[Cgroup]) -> Result<Vec<CpuStat>, String> {
    cgroups.iter().map(Cgroup::cpu_stat).collect()
}

/// What every device's checks-in share.
struct Shared {
    http: reqwest::Client,
    connector: String,
    flags: Vec<String>,
    disabled_flag: String,
    /// Whether the scenario offers more than the servers serve.
    overload: bool,
}

/// Checks every device in until it holds a set with the flag to disable on: a full report,
/// then a report that it holds the set it got.
async fn enrol(
    scenario: &Scenario,
    target: &Target,
    shared: &Arc<Shared>,
) -> Result<Vec<Device>, String> {
    let permits = Arc::new(Semaphore::new(ENROLLING));
    let tasks: Vec<_> = (0..scenario.devices)
        .map(|index| {
            let id = scenario.device_id(index);
            let server = &target.servers[index % target.servers.len()];
            let mut device = Device::new(server, id);
            let shared = shared.clone();
            let permits = permits.clone();
            tokio::spawn(async move {
                let _permit = permits.acquire().await.map_err(|error| error.to_string())?;
                let mut refusals = 0;
                let mut answered = 0;
                while answered < 2 {
                    match device.check_in(&shared).await? {
                        Answer::Took(_) => answered += 1,
                        Answer::Refused if refusals < ENROL_REFUSALS => {
                            refusals += 1;
                            tokio::time::sleep(Duration::from_secs(1)).await;
                        }
                        Answer::Refused => {
                            return Err(format!(
                                "{}: refused with 503 {refusals} times while enrolling",
                                device.id
                            ));
                        }
                    }
                }
                match &device.held {
                    Some(set)
                        if device.pending.is_none() && set.lists_on(&shared.disabled_flag) =>
                    {
                        Ok(device)
                    }
                    _ => Err(format!(
                        "{}: enrolled without a set that has {} on",
                        device.id, shared.disabled_flag
                    )),
                }
            })
        })
        .collect();
    let mut devices = Vec::with_capacity(tasks.len());
    for task in tasks {
        devices.push(task.await.map_err(|error| error.to_string())??);
    }
    Ok(devices)
}

/// A simulated device, as the agent behaves at a check-in: it reports in full when it starts
/// or is asked to, reports the set it took after it gets one, and otherwise reports nothing.
struct Device {
    id: String,
    uri: String,
    sequence: u64,
    held: Option<Set>,
    /// A set it got and has not reported holding yet.
    pending: Option<Set>,
    full: bool,
}

/// What the server did with a check-in.
#[derive(Debug, PartialEq)]
enum Answer {
    /// It answered, with a new set or not.
    Took(bool),
    /// It refused it with 503, applying nothing.
    Refused,
}

/// What a device's run gave.
struct Lived {
    times: Vec<Duration>,
    failed: usize,
    refused: usize,
    late: usize,
    /// When it first got a set without the flag to disable on.
    without_disabled_flag: Option<Instant>,
}

impl Device {
    fn new(server: &str, id: String) -> Self {
        Self {
            uri: format!(
                "{}/connector/v1/devices/{id}/check-ins",
                server.trim_end_matches('/')
            ),
            id,
            sequence: 0,
            held: None,
            pending: None,
            full: true,
        }
    }

    /// Checks in at `first` and each interval after it until `end`. A device that reconnects
    /// is quiet until `back`, then checks in with a full report and goes on with the
    /// intervals after it. A device that went late makes the check-ins it owes after `end`,
    /// unless the scenario offers more than the servers serve: then it would owe them ever
    /// more, and stops at `end`.
    async fn live(
        mut self,
        shared: &Shared,
        first: Instant,
        back: Option<Instant>,
        interval: Duration,
        end: Instant,
    ) -> Lived {
        let mut lived = Lived {
            times: Vec::new(),
            failed: 0,
            refused: 0,
            late: 0,
            without_disabled_flag: None,
        };
        let mut next = first;
        if let Some(back) = back {
            self.full = true;
            while next <= back {
                next += interval;
            }
            self.timed_check_in(shared, back, &mut lived).await;
        }
        while next < end && !(shared.overload && Instant::now() >= end) {
            self.timed_check_in(shared, next, &mut lived).await;
            next += interval;
        }
        lived
    }

    /// Checks in when it is due at `at`. Its latency runs from `at`, so a check-in that waits
    /// on the one before it counts the wait; one due before the device was free goes late.
    async fn timed_check_in(&mut self, shared: &Shared, at: Instant, lived: &mut Lived) {
        if Instant::now() > at {
            lived.late += 1;
        }
        sleep_until(at).await;
        match self.check_in(shared).await {
            Ok(Answer::Refused) => lived.refused += 1,
            Ok(Answer::Took(got)) => {
                lived.times.push(at.elapsed());
                if got
                    && lived.without_disabled_flag.is_none()
                    && self
                        .pending
                        .as_ref()
                        .is_some_and(|set| !set.lists_on(&shared.disabled_flag))
                {
                    lived.without_disabled_flag = Some(Instant::now());
                }
            }
            Err(error) => {
                lived.failed += 1;
                eprintln!("iof-load: {error}");
            }
        }
    }

    /// One check-in. A 503 applied nothing, so the device stays as it was and sends the
    /// same report at its next check-in.
    async fn check_in(&mut self, shared: &Shared) -> Result<Answer, String> {
        let report = self.report(&shared.flags);
        let body = match &report {
            Some(bytes) => serde_json::json!({"report": BASE64.encode(bytes)}),
            None => serde_json::json!({}),
        };
        let answer = shared
            .http
            .post(&self.uri)
            .bearer_auth(&shared.connector)
            .json(&body)
            .send()
            .await
            .map_err(|error| format!("{}: {error}", self.id))?;
        let status = answer.status();
        let text = answer
            .text()
            .await
            .map_err(|error| format!("{}: {error}", self.id))?;
        if status == reqwest::StatusCode::SERVICE_UNAVAILABLE {
            return Ok(Answer::Refused);
        }
        if !status.is_success() {
            return Err(format!("{}: {status}: {text}", self.id));
        }
        // The server took the report, so the device moves on from it.
        if report.is_some() {
            self.sequence += 1;
            self.full = false;
            if let Some(set) = self.pending.take() {
                self.held = Some(set);
            }
        }
        let json: serde_json::Value = serde_json::from_str(&text)
            .map_err(|error| format!("{}: an answer that is not JSON: {error}", self.id))?;
        let Some(message) = json.get("flag_set").and_then(|value| value.as_str()) else {
            return Ok(Answer::Took(false));
        };
        let bytes = BASE64
            .decode(message)
            .map_err(|error| format!("{}: a set that is not base64: {error}", self.id))?;
        let set = set::read(&bytes).map_err(|error| format!("{}: {error}", self.id))?;
        if self
            .held
            .as_ref()
            .is_some_and(|held| held.number == set.number)
        {
            return Ok(Answer::Took(false));
        }
        self.full |= set.full_report;
        self.pending = Some(set);
        Ok(Answer::Took(true))
    }

    /// The report to send: a full one when it starts or is asked to, one that it holds the
    /// set it got, or none.
    fn report(&self, flags: &[String]) -> Option<Vec<u8>> {
        let taking = self.pending.as_ref().or(self.held.as_ref());
        let header = Header {
            device_id: &self.id,
            sequence: self.sequence + 1,
            held: taking.map(|set| set.number),
        };
        let on = |set: Option<&Set>, name: &str| {
            if set.is_some_and(|set| set.lists_on(name)) {
                On::Confirmed
            } else {
                On::Off
            }
        };
        if self.full {
            let states: Vec<_> = flags
                .iter()
                .map(|name| (name.as_str(), on(taking, name)))
                .collect();
            return Some(report::full(&header, &states));
        }
        let pending = self.pending.as_ref()?;
        let changed: Vec<_> = flags
            .iter()
            .map(|name| (name.as_str(), on(Some(pending), name)))
            .filter(|&(name, now)| on(self.held.as_ref(), name) != now)
            .collect();
        Some(report::changes(&header, &changed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iof_protocol::report::{FlagState, decode};

    fn set(number: u64, on: &[&str]) -> Set {
        Set {
            number,
            on: on.iter().map(|name| name.to_string()).collect(),
            full_report: false,
        }
    }

    fn flags() -> Vec<String> {
        vec!["a".into(), "b".into()]
    }

    /// A server on this machine that answers each request with the next of `statuses`, and
    /// no body.
    fn answering(statuses: &'static [&'static str]) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for (stream, status) in listener.incoming().zip(statuses) {
                let mut stream = stream.unwrap();
                let mut request = [0; 65536];
                let _ = stream.read(&mut request);
                let answer = format!(
                    "HTTP/1.1 {status}\r\nRetry-After: 1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                stream.write_all(answer.as_bytes()).unwrap();
            }
        });
        format!("http://{address}")
    }

    #[tokio::test]
    async fn a_503_is_refused_and_applies_nothing_where_another_status_fails() {
        let server = answering(&["503 Service Unavailable", "500 Internal Server Error"]);
        let shared = Shared {
            http: reqwest::Client::new(),
            connector: "key".into(),
            flags: flags(),
            disabled_flag: "a".into(),
            overload: true,
        };
        let mut device = Device::new(&server, "d".into());
        assert_eq!(device.check_in(&shared).await.unwrap(), Answer::Refused);
        // The server took no report, so the device sends the same one again.
        assert_eq!(device.sequence, 0);
        assert!(device.full);
        let error = device.check_in(&shared).await.unwrap_err();
        assert!(error.contains("500"), "{error}");
    }

    #[test]
    fn a_new_device_reports_in_full_holding_nothing() {
        let device = Device::new("http://iof/", "d".into());
        assert_eq!(device.uri, "http://iof/connector/v1/devices/d/check-ins");
        let report = decode(&device.report(&flags()).unwrap()).unwrap();
        assert!(report.full.is_some());
        assert_eq!(report.sequence, 1);
        assert_eq!(report.held_set, None);
    }

    #[test]
    fn after_a_set_it_reports_holding_it_and_the_flags_that_changed() {
        let mut device = Device::new("http://iof", "d".into());
        device.full = false;
        device.sequence = 3;
        device.held = Some(set(5, &["a"]));
        device.pending = Some(set(6, &["b"]));
        let report = decode(&device.report(&flags()).unwrap()).unwrap();
        assert!(report.full.is_none());
        assert_eq!(report.sequence, 4);
        assert_eq!(report.held_set, Some(6));
        let states: Vec<_> = report
            .states
            .iter()
            .map(|s| (s.name.as_str(), s.state))
            .collect();
        assert_eq!(states, [("a", FlagState::Off), ("b", FlagState::Confirmed)]);
    }

    #[test]
    fn with_nothing_new_it_reports_nothing() {
        let mut device = Device::new("http://iof", "d".into());
        device.full = false;
        device.held = Some(set(5, &["a"]));
        assert!(device.report(&flags()).is_none());
    }

    #[test]
    fn a_device_back_from_a_gap_reports_in_full_with_the_flags_it_holds() {
        let mut device = Device::new("http://iof", "d".into());
        device.sequence = 7;
        device.held = Some(set(5, &["b"]));
        let report = decode(&device.report(&flags()).unwrap()).unwrap();
        assert!(report.full.is_some());
        assert_eq!(report.held_set, Some(5));
        let states: Vec<_> = report.states.iter().map(|s| s.state).collect();
        assert_eq!(states, [FlagState::Off, FlagState::Confirmed]);
    }
}
