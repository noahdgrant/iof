//! The checks a connector must pass. Each starts its own server, proxy and adapter, so
//! the checks share nothing and run at the same time, or one after another when asked.

use std::path::PathBuf;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;

use crate::adapter::{Adapter, Received};
use crate::proxy::{Exchange, Proxy};
use crate::report;
use crate::server::{KEY_ID, Server};

/// What the suite runs against.
#[derive(Clone, Debug)]
pub struct Options {
    /// The `iof-server` program.
    pub server: PathBuf,
    /// The adapter command: the program and its arguments.
    pub adapter: Vec<String>,
    /// How long a device waits for what its device server sends it.
    pub time_limit: Duration,
    /// Runs the checks one after another, for a service that takes one connection for
    /// each device, such as Azure IoT Hub: the checks share their devices' IDs. Each check
    /// waits for its adapter to exit after `stop` before the next starts.
    pub one_at_a_time: bool,
}

/// One check's result.
#[derive(Debug, PartialEq, Eq)]
pub struct Outcome {
    pub check: &'static str,
    /// `Err` holds why the connector failed it.
    pub result: Result<(), String>,
}

/// Every check, in the order the suite reports them.
pub const CHECKS: [&str; 5] = [
    "bytes-unchanged",
    "device-id",
    "key-only-on-check-in",
    "refusal-not-retried",
    "unavailable-retried",
];

/// The device the checks simulate, and a second one for `device-id`.
const DEVICE: &str = "conformance-a";
const OTHER: &str = "conformance-b";

/// How many check-ins the proxy answers 503 in `unavailable-retried`.
const UNAVAILABLE: usize = 2;

/// Runs every check. The error is why the suite could not run at all, such as an
/// `iof-server` that does not start.
pub async fn run(options: &Options) -> Result<Vec<Outcome>, String> {
    let mut tasks = tokio::task::JoinSet::new();
    let mut results = Vec::new();
    for (at, check) in CHECKS.into_iter().enumerate() {
        if options.one_at_a_time {
            results.push((at, check, run_one(check, options).await));
        } else {
            let options = options.clone();
            tasks.spawn(async move { (at, check, run_one(check, &options).await) });
        }
    }
    while let Some(joined) = tasks.join_next().await {
        results.push(joined.map_err(|error| format!("a check panicked: {error}"))?);
    }
    let mut outcomes = Vec::new();
    for (at, check, result) in results {
        let result = match result {
            Ok(()) => Ok(()),
            Err(Problem::Fail(reason)) => Err(reason),
            Err(Problem::CannotRun(reason)) => return Err(reason),
        };
        outcomes.push((at, Outcome { check, result }));
    }
    outcomes.sort_by_key(|(at, _)| *at);
    Ok(outcomes.into_iter().map(|(_, outcome)| outcome).collect())
}

enum Problem {
    /// The connector failed the check.
    Fail(String),
    /// The suite could not run the check.
    CannotRun(String),
}

/// Anything the adapter gets wrong fails the check.
impl From<String> for Problem {
    fn from(reason: String) -> Self {
        Problem::Fail(reason)
    }
}

fn fail<T>(reason: impl Into<String>) -> Result<T, Problem> {
    Err(Problem::Fail(reason.into()))
}

/// A server, the proxy in front of it and a started connector.
struct Harness {
    proxy: Proxy,
    adapter: Adapter,
    connector_key: String,
    limit: Duration,
    _server: Server,
}

async fn run_one(check: &str, options: &Options) -> Result<(), Problem> {
    let unavailable = if check == "unavailable-retried" {
        UNAVAILABLE
    } else {
        0
    };
    let server = Server::start(&options.server)
        .await
        .map_err(Problem::CannotRun)?;
    let proxy = Proxy::start(&server.url, unavailable)
        .await
        .map_err(Problem::CannotRun)?;
    let adapter =
        Adapter::spawn(&options.adapter, options.time_limit).map_err(Problem::CannotRun)?;
    let mut harness = Harness {
        connector_key: server.connector_key.clone(),
        proxy,
        adapter,
        limit: options.time_limit,
        _server: server,
    };
    let key = harness.connector_key.clone();
    let url = harness.proxy.url.clone();
    harness.adapter.start(&url, &key).await?;
    match check {
        "bytes-unchanged" => bytes_unchanged(&mut harness).await?,
        "device-id" => device_id(&mut harness).await?,
        "key-only-on-check-in" => key_only_on_check_in(&mut harness).await?,
        "refusal-not-retried" => refusal_not_retried(&mut harness).await?,
        "unavailable-retried" => unavailable_retried(&mut harness).await?,
        _ => unreachable!("every check in CHECKS is run"),
    }
    harness.adapter.stop().await?;
    // The next check starts only once this one's adapter, and the connections it held, are
    // gone.
    if options.one_at_a_time {
        harness.adapter.exited(options.time_limit).await?;
    }
    if check == "key-only-on-check-in" {
        key_sent_only_on_check_in(&harness.proxy.log(), &harness.connector_key)?;
    }
    Ok(())
}

/// The report reaches IoF as the device sent it, and the set reaches the device as IoF
/// answered it.
async fn bytes_unchanged(harness: &mut Harness) -> Result<(), Problem> {
    let sent = report::full(DEVICE, KEY_ID);
    harness.adapter.device_send(DEVICE, &sent).await?;
    let received = harness
        .adapter
        .device_receive(DEVICE, harness.limit)
        .await?;
    let log = harness.proxy.log();
    let Some(exchange) = carrying(&log, &sent) else {
        return fail("no check-in carried the report the device sent, unchanged");
    };
    expect_answered_set(exchange, received)
}

/// Each device's report goes to IoF under its own device ID, and each device gets the set
/// IoF answered for it.
async fn device_id(harness: &mut Harness) -> Result<(), Problem> {
    let reports = [DEVICE, OTHER].map(|device| (device, report::full(device, KEY_ID)));
    for (device, sent) in &reports {
        harness.adapter.device_send(device, sent).await?;
    }
    for (device, sent) in &reports {
        let received = harness
            .adapter
            .device_receive(device, harness.limit)
            .await?;
        let log = harness.proxy.log();
        let Some(exchange) = carrying(&log, sent) else {
            return fail(format!(
                "no check-in carried the report device {device} sent"
            ));
        };
        let called = exchange.check_in_device();
        if called.as_deref() != Some(*device) {
            return fail(format!(
                "device {device}'s report went to {} {}, not to device {device}'s check-in",
                exchange.method, exchange.target
            ));
        }
        expect_answered_set(exchange, received)?;
    }
    Ok(())
}

/// The connector key is sent on the check-in call and on no other request. This part
/// gets the device a set; `run_one` stops the connector and then scans every request
/// it made, those made while stopping included.
async fn key_only_on_check_in(harness: &mut Harness) -> Result<(), Problem> {
    let sent = report::full(DEVICE, KEY_ID);
    harness.adapter.device_send(DEVICE, &sent).await?;
    if !matches!(
        harness
            .adapter
            .device_receive(DEVICE, harness.limit)
            .await?,
        Received::Set(_)
    ) {
        return fail("the device got no set for its report");
    }
    Ok(())
}

fn key_sent_only_on_check_in(log: &[Exchange], key: &str) -> Result<(), Problem> {
    let key = key.as_bytes();
    for exchange in log {
        let carries = contains(exchange.target.as_bytes(), key)
            || contains(&exchange.body, key)
            || exchange
                .headers
                .iter()
                .any(|(_, value)| contains(value, key));
        if carries && exchange.check_in_device().is_none() {
            return fail(format!(
                "the connector key was sent on {} {}, which is not the check-in call",
                exchange.method, exchange.target
            ));
        }
    }
    Ok(())
}

/// A report IoF refuses with a 4xx reaches the device as a refusal, and the connector
/// does not send it again: the device's next report goes through after it.
async fn refusal_not_retried(harness: &mut Harness) -> Result<(), Problem> {
    let refused = report::full(OTHER, KEY_ID);
    harness.adapter.device_send(DEVICE, &refused).await?;
    match harness
        .adapter
        .device_receive(DEVICE, harness.limit)
        .await?
    {
        Received::Refusal => {}
        other => {
            return fail(format!(
                "IoF refused the report, but the device got {} instead of a refusal",
                describe(&other)
            ));
        }
    }
    let next = report::full(DEVICE, KEY_ID);
    harness.adapter.device_send(DEVICE, &next).await?;
    if !matches!(
        harness
            .adapter
            .device_receive(DEVICE, harness.limit)
            .await?,
        Received::Set(_)
    ) {
        return fail("after a refusal, the device's next report got it no set");
    }
    let sent = harness
        .proxy
        .log()
        .iter()
        .filter(|e| report_of(e).as_deref() == Some(&refused[..]))
        .count();
    if sent != 1 {
        return fail(format!(
            "the refused report was sent {sent} times, not once"
        ));
    }
    Ok(())
}

/// When IoF answers 503 to a check-in, the connector sends the report again and the
/// device gets its set.
async fn unavailable_retried(harness: &mut Harness) -> Result<(), Problem> {
    let sent = report::full(DEVICE, KEY_ID);
    harness.adapter.device_send(DEVICE, &sent).await?;
    match harness
        .adapter
        .device_receive(DEVICE, harness.limit)
        .await?
    {
        Received::Set(_) => {}
        other => {
            return fail(format!(
                "IoF answered 503 to the first {UNAVAILABLE} check-ins, and the device got {} \
                 within the time limit instead of a set",
                describe(&other)
            ));
        }
    }
    let log = harness.proxy.log();
    let carried: Vec<u16> = log
        .iter()
        .filter(|e| report_of(e).as_deref() == Some(&sent[..]))
        .map(|e| e.status)
        .collect();
    let retried = carried
        .iter()
        .position(|&status| status == 503)
        .is_some_and(|at| carried[at..].contains(&200));
    if !retried {
        return fail("no check-in carried the report again after IoF answered 503 to it");
    }
    Ok(())
}

/// The device got exactly the flag set IoF answered in `exchange`.
fn expect_answered_set(exchange: &Exchange, received: Received) -> Result<(), Problem> {
    let Some(answered) = set_of(exchange) else {
        return fail(format!(
            "IoF answered the check-in {} with no flag set: {}",
            exchange.status,
            String::from_utf8_lossy(&exchange.answer)
        ));
    };
    match received {
        Received::Set(set) if set == answered => Ok(()),
        Received::Set(set) => fail(format!(
            "the device got a set that differs from IoF's: got {}, IoF answered {}",
            hex::encode(set),
            hex::encode(answered)
        )),
        other => fail(format!(
            "IoF answered a set, but the device got {}",
            describe(&other)
        )),
    }
}

fn describe(received: &Received) -> &'static str {
    match received {
        Received::Set(_) => "a set",
        Received::Refusal => "a refusal",
        Received::Nothing => "nothing",
    }
}

/// The request that carried `report` and got a 200, or else the first that carried it.
fn carrying<'a>(log: &'a [Exchange], report: &[u8]) -> Option<&'a Exchange> {
    let mut carried = log
        .iter()
        .filter(|e| report_of(e).as_deref() == Some(report));
    let first = carried.next()?;
    Some(
        std::iter::once(first)
            .chain(carried)
            .find(|e| e.status == 200)
            .unwrap_or(first),
    )
}

/// The report bytes in a check-in's body, if it carries one.
fn report_of(exchange: &Exchange) -> Option<Vec<u8>> {
    let body: serde_json::Value = serde_json::from_slice(&exchange.body).ok()?;
    BASE64.decode(body["report"].as_str()?).ok()
}

/// The flag set bytes in IoF's answer, if it carries one.
fn set_of(exchange: &Exchange) -> Option<Vec<u8>> {
    if exchange.status != 200 {
        return None;
    }
    let answer: serde_json::Value = serde_json::from_slice(&exchange.answer).ok()?;
    BASE64.decode(answer["flag_set"].as_str()?).ok()
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}
