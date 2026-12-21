//! The suite's side of the adapter: a program the connector ships, spoken to in JSON
//! lines on its stdin and stdout. The README lists every field.

use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

/// What a simulated device got from its device server within the time limit.
#[derive(Debug, PartialEq, Eq)]
pub enum Received {
    Set(Vec<u8>),
    Refusal,
    Nothing,
}

pub struct Adapter {
    stdin: ChildStdin,
    stdout: Lines<BufReader<ChildStdout>>,
    next_id: u64,
    /// How long the suite waits for any reply beyond the wait the request itself asks for.
    patience: Duration,
    child: Child,
}

impl Adapter {
    /// Runs `command`, whose first word is the program. Its stderr passes through.
    /// An adapter that does not answer within `patience` (plus a request's own wait)
    /// fails the request.
    pub fn spawn(command: &[String], patience: Duration) -> Result<Self, String> {
        let (program, arguments) = command
            .split_first()
            .ok_or_else(|| "no adapter command".to_owned())?;
        let mut child = Command::new(program)
            .args(arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| format!("cannot run the adapter {program}: {error}"))?;
        Ok(Self {
            stdin: child.stdin.take().expect("stdin is piped"),
            stdout: BufReader::new(child.stdout.take().expect("stdout is piped")).lines(),
            next_id: 1,
            patience,
            child,
        })
    }

    /// Tells the connector where IoF is and the connector key to use.
    pub async fn start(&mut self, iof_url: &str, connector_key: &str) -> Result<(), String> {
        let request = json!({"op": "start", "iof_url": iof_url, "connector_key": connector_key});
        self.request(request, Duration::ZERO).await.map(drop)
    }

    /// A simulated device checks in with its device server and sends `report`.
    pub async fn device_send(&mut self, device_id: &str, report: &[u8]) -> Result<(), String> {
        let request =
            json!({"op": "device_send", "device_id": device_id, "report": hex::encode(report)});
        self.request(request, Duration::ZERO).await.map(drop)
    }

    /// What the device got next from its device server, waiting at most `limit`.
    pub async fn device_receive(
        &mut self,
        device_id: &str,
        limit: Duration,
    ) -> Result<Received, String> {
        let timeout_ms = u64::try_from(limit.as_millis()).unwrap_or(u64::MAX);
        let request =
            json!({"op": "device_receive", "device_id": device_id, "timeout_ms": timeout_ms});
        let reply = self.request(request, limit).await?;
        match reply["received"].as_str() {
            Some("set") => {
                let set = reply["flag_set"]
                    .as_str()
                    .and_then(|text| hex::decode(text).ok())
                    .ok_or_else(|| format!("the adapter sent a set that is not hex: {reply}"))?;
                Ok(Received::Set(set))
            }
            Some("refusal") => Ok(Received::Refusal),
            Some("nothing") => Ok(Received::Nothing),
            _ => Err(format!(
                "the adapter sent no \"received\" this suite knows: {reply}"
            )),
        }
    }

    /// Stops the connector. The adapter exits after it answers.
    pub async fn stop(&mut self) -> Result<(), String> {
        self.request(json!({"op": "stop"}), Duration::ZERO)
            .await
            .map(drop)
    }

    /// Waits at most `limit` for the adapter to exit, as it does once it has replied to
    /// `stop`.
    pub async fn exited(&mut self, limit: Duration) -> Result<(), String> {
        match tokio::time::timeout(limit, self.child.wait()).await {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(error)) => Err(format!("stop: cannot wait for the adapter: {error}")),
            Err(_) => Err(format!(
                "stop: the adapter did not exit within {} ms of its reply",
                limit.as_millis()
            )),
        }
    }

    /// Sends one request and waits for its reply. A reply with `"ok": false` is an error.
    async fn request(&mut self, mut request: Value, wait: Duration) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        request["id"] = json!(id);
        let op = request["op"].as_str().unwrap_or_default().to_owned();
        let mut line = request.to_string();
        line.push('\n');
        self.stdin
            .write_all(line.as_bytes())
            .await
            .map_err(|error| format!("{op}: cannot write to the adapter: {error}"))?;
        self.stdin
            .flush()
            .await
            .map_err(|error| format!("{op}: cannot write to the adapter: {error}"))?;
        let line = tokio::time::timeout(wait + self.patience, self.stdout.next_line())
            .await
            .map_err(|_| format!("{op}: the adapter did not answer in time"))?
            .map_err(|error| format!("{op}: cannot read from the adapter: {error}"))?
            .ok_or_else(|| format!("{op}: the adapter exited"))?;
        let reply: Value = serde_json::from_str(&line)
            .map_err(|error| format!("{op}: the adapter's reply is not JSON ({error}): {line}"))?;
        if reply["id"] != json!(id) {
            return Err(format!(
                "{op}: the adapter answered id {} to id {id}",
                reply["id"]
            ));
        }
        match reply["ok"].as_bool() {
            Some(true) => Ok(reply),
            Some(false) => Err(format!(
                "{op}: the adapter failed: {}",
                reply["error"].as_str().unwrap_or("no error given")
            )),
            None => Err(format!("{op}: the adapter's reply has no \"ok\": {line}")),
        }
    }
}
