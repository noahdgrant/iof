//! `iof-conformance-stub`, a connector and its adapter in one program. Its device server
//! is the adapter: a simulated device's report is a check-in, and what IoF answers goes
//! to the device. It shows what a correct connector does, and with `--fault` it breaks
//! one rule, so the suite's own tests can see each check fail.

use std::collections::HashMap;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use clap::{Parser, ValueEnum};
use reqwest::{Client, Url};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::mpsc;

/// A stub connector that speaks the adapter's JSON lines on stdin and stdout.
///
/// Example: iof-conformance connector check ./iof-server -- iof-conformance-stub
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// Break one rule of the connector interface, to show the matching check fail.
    #[arg(long, value_enum)]
    fault: Option<Fault>,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Fault {
    /// Alter the last byte of every flag set before the device gets it.
    ChangeBytes,
    /// Also send the connector key on a call that is not the check-in.
    KeyElsewhere,
    /// Tell the device nothing when IoF refuses a report.
    RefusalAsSuccess,
    /// Drop a report when IoF is unavailable, instead of trying again.
    NoRetry,
    /// Send a refused report once more before telling the device.
    RetryRefusal,
    /// Call the check-in under another device ID than the device's.
    WrongDevice,
    /// Make two calls that are not check-ins at start, and drop a report when IoF is
    /// unavailable.
    ProbeFirst,
    /// After IoF answers 503, call the check-in again without the report.
    RetryWithoutReport,
    /// Also send the connector key on a call that is not the check-in, while stopping.
    KeyOnStop,
}

/// What a device gets from its device server.
enum Received {
    Set(Vec<u8>),
    Refusal,
}

/// Where the connector calls IoF and how.
#[derive(Clone)]
struct Iof {
    client: Client,
    url: Url,
    key: String,
    fault: Option<Fault>,
}

/// A simulated device: its reports waiting to go to IoF, in order, and what it got.
struct Device {
    reports: mpsc::UnboundedSender<Option<Vec<u8>>>,
    inbox: mpsc::UnboundedReceiver<Received>,
}

#[tokio::main]
async fn main() {
    let fault = Cli::parse().fault;
    let mut iof: Option<Iof> = None;
    let mut devices: HashMap<String, Device> = HashMap::new();
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let request: Value = match serde_json::from_str(&line) {
            Ok(request) => request,
            Err(error) => {
                println!(
                    "{}",
                    json!({"id": null, "ok": false, "error": format!("not JSON: {error}")})
                );
                continue;
            }
        };
        let id = request["id"].clone();
        let reply = match request["op"].as_str() {
            Some("start") => start(&request, fault).await.map(|started| {
                iof = Some(started);
                json!({})
            }),
            Some("device_send") => match &iof {
                Some(iof) => device_send(&request, iof, &mut devices),
                None => Err("device_send before start".to_owned()),
            },
            Some("device_receive") => device_receive(&request, &mut devices).await,
            Some("stop") => {
                if let Some(iof) = iof
                    .as_ref()
                    .filter(|iof| iof.fault == Some(Fault::KeyOnStop))
                    && let Ok(devices) = iof.url.join("v1/devices")
                {
                    let _ = iof.client.get(devices).bearer_auth(&iof.key).send().await;
                }
                println!("{}", json!({"id": id, "ok": true}));
                return;
            }
            _ => Err(format!("unknown op in {request}")),
        };
        let reply = match reply {
            Ok(mut reply) => {
                reply["id"] = id;
                reply["ok"] = json!(true);
                reply
            }
            Err(error) => json!({"id": id, "ok": false, "error": error}),
        };
        println!("{reply}");
    }
}

async fn start(request: &Value, fault: Option<Fault>) -> Result<Iof, String> {
    let url = request["iof_url"]
        .as_str()
        .and_then(|url| Url::parse(url).ok())
        .ok_or("start needs iof_url, a URL")?;
    let key = request["connector_key"]
        .as_str()
        .ok_or("start needs connector_key")?
        .to_owned();
    let iof = Iof {
        client: Client::new(),
        url,
        key,
        fault,
    };
    if fault == Some(Fault::KeyElsewhere) {
        let devices = iof
            .url
            .join("v1/devices")
            .map_err(|error| error.to_string())?;
        let _ = iof.client.get(devices).bearer_auth(&iof.key).send().await;
    }
    if fault == Some(Fault::ProbeFirst) {
        let health = iof.url.join("health").map_err(|error| error.to_string())?;
        for _ in 0..2 {
            let _ = iof.client.get(health.clone()).send().await;
        }
    }
    Ok(iof)
}

fn device_send(
    request: &Value,
    iof: &Iof,
    devices: &mut HashMap<String, Device>,
) -> Result<Value, String> {
    let device_id = request["device_id"]
        .as_str()
        .ok_or("device_send needs device_id")?;
    let report = match &request["report"] {
        Value::Null => None,
        Value::String(text) => Some(hex::decode(text).map_err(|_| "report is not hex")?),
        _ => return Err("report is not hex".to_owned()),
    };
    device(device_id, iof, devices)
        .reports
        .send(report)
        .map_err(|_| "the device's connector stopped".to_owned())?;
    Ok(json!({}))
}

async fn device_receive(
    request: &Value,
    devices: &mut HashMap<String, Device>,
) -> Result<Value, String> {
    let device_id = request["device_id"]
        .as_str()
        .ok_or("device_receive needs device_id")?;
    let limit = request["timeout_ms"]
        .as_u64()
        .ok_or("device_receive needs timeout_ms")?;
    let Some(device) = devices.get_mut(device_id) else {
        return Ok(json!({"received": "nothing"}));
    };
    let received = tokio::time::timeout(Duration::from_millis(limit), device.inbox.recv()).await;
    Ok(match received {
        Ok(Some(Received::Set(set))) => json!({"received": "set", "flag_set": hex::encode(set)}),
        Ok(Some(Received::Refusal)) => json!({"received": "refusal"}),
        Ok(None) | Err(_) => json!({"received": "nothing"}),
    })
}

/// The device, starting the task that sends its reports the first time it is seen.
fn device<'a>(id: &str, iof: &Iof, devices: &'a mut HashMap<String, Device>) -> &'a mut Device {
    devices.entry(id.to_owned()).or_insert_with(|| {
        let (reports, mut queue) = mpsc::unbounded_channel::<Option<Vec<u8>>>();
        let (deliver, inbox) = mpsc::unbounded_channel();
        let iof = iof.clone();
        let id = id.to_owned();
        tokio::spawn(async move {
            // One request at a time, in order (the connector interface's rule 3).
            while let Some(report) = queue.recv().await {
                if let Some(received) = check_in(&iof, &id, report.as_deref()).await {
                    let _ = deliver.send(received);
                }
            }
        });
        Device { reports, inbox }
    })
}

/// Calls the check-in until IoF accepts or refuses it, and returns what the device gets.
async fn check_in(iof: &Iof, device_id: &str, report: Option<&[u8]>) -> Option<Received> {
    let device_id = if iof.fault == Some(Fault::WrongDevice) {
        format!("{device_id}-x")
    } else {
        device_id.to_owned()
    };
    let device_id = device_id.as_str();
    let mut url = iof.url.clone();
    url.path_segments_mut().ok()?.pop_if_empty().extend([
        "connector",
        "v1",
        "devices",
        device_id,
        "check-ins",
    ]);
    let mut body = match report {
        Some(report) => json!({"report": BASE64.encode(report)}),
        None => json!({}),
    };
    let mut wait = Duration::from_millis(10);
    let mut refused_before = false;
    loop {
        let sent = iof
            .client
            .post(url.clone())
            .bearer_auth(&iof.key)
            .header("content-type", "application/json")
            .body(body.to_string())
            .send()
            .await;
        let failure = match sent {
            Ok(response) if response.status() == 200 => {
                let answer: Value = serde_json::from_slice(&response.bytes().await.ok()?).ok()?;
                let mut set = BASE64.decode(answer["flag_set"].as_str()?).ok()?;
                if iof.fault == Some(Fault::ChangeBytes) {
                    *set.last_mut()? ^= 0xff;
                }
                return Some(Received::Set(set));
            }
            Ok(response) if matches!(response.status().as_u16(), 401 | 403) => {
                eprintln!(
                    "iof-conformance-stub: IoF refused the connector key: {}",
                    response.status()
                );
                return None;
            }
            Ok(response) if response.status().is_client_error() && response.status() != 429 => {
                eprintln!(
                    "iof-conformance-stub: IoF refused {device_id}'s report: {}",
                    response.status()
                );
                if iof.fault == Some(Fault::RetryRefusal) && !refused_before {
                    refused_before = true;
                    continue;
                }
                if iof.fault == Some(Fault::RefusalAsSuccess) {
                    return None;
                }
                return Some(Received::Refusal);
            }
            Ok(response) => response.status().to_string(),
            Err(error) => error.to_string(),
        };
        if iof.fault == Some(Fault::RetryWithoutReport) {
            body = json!({});
        }
        if matches!(iof.fault, Some(Fault::NoRetry | Fault::ProbeFirst)) {
            eprintln!(
                "iof-conformance-stub: check-in for {device_id} failed ({failure}); dropping it"
            );
            return None;
        }
        eprintln!(
            "iof-conformance-stub: check-in for {device_id} failed ({failure}); trying again"
        );
        // pause: how late the answer is to come, as the case says.
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(Duration::from_secs(1));
    }
}
