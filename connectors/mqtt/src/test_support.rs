//! What the tests of this crate and of the connectors built on it share: a fake IoF, and a
//! Mosquitto broker in a container. Behind the `test-support` feature, for tests only.

use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::time::Instant;

pub const KEY: &str = "iof_connector_test-key";

/// One request the fake IoF took: its request line, its Authorization header and its body.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub line: String,
    pub authorization: String,
    pub body: String,
}

/// A fake IoF that gives the scripted answers in order, `None` meaning it closes the
/// connection without answering, and records every request.
pub struct FakeIof {
    pub url: String,
    requests: Arc<Mutex<Vec<Request>>>,
    /// When each request arrived, on Tokio's clock.
    times: Arc<Mutex<Vec<Instant>>>,
}

impl FakeIof {
    pub async fn start(script: Vec<Option<(u16, &'static str)>>) -> FakeIof {
        let script = script
            .into_iter()
            .map(|answer| answer.map(|(status, body)| (status, "", body)))
            .collect();
        FakeIof::start_with_headers(script).await
    }

    /// As [`FakeIof::start`], with each answer's extra header lines, such as
    /// `"Retry-After: 3\r\n"`, between its status and its body.
    pub async fn start_with_headers(
        script: Vec<Option<(u16, &'static str, &'static str)>>,
    ) -> FakeIof {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let recorded = requests.clone();
        let times = Arc::new(Mutex::new(Vec::new()));
        let timed = times.clone();
        tokio::spawn(async move {
            for answer in script {
                let (stream, _) = listener.accept().await.unwrap();
                timed.lock().unwrap().push(Instant::now());
                let mut stream = BufReader::new(stream);
                let mut line = String::new();
                stream.read_line(&mut line).await.unwrap();
                let (mut authorization, mut length) = (String::new(), 0);
                loop {
                    let mut header = String::new();
                    stream.read_line(&mut header).await.unwrap();
                    let header = header.trim_end();
                    if header.is_empty() {
                        break;
                    }
                    let (name, value) = header.split_once(": ").unwrap();
                    match name.to_ascii_lowercase().as_str() {
                        "authorization" => authorization = value.to_owned(),
                        "content-length" => length = value.parse().unwrap(),
                        _ => {}
                    }
                }
                let mut body = vec![0; length];
                stream.read_exact(&mut body).await.unwrap();
                recorded.lock().unwrap().push(Request {
                    line: line.trim_end().to_owned(),
                    authorization,
                    body: String::from_utf8(body).unwrap(),
                });
                if let Some((status, headers, body)) = answer {
                    let answer = format!(
                        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\n{headers}\
                         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    stream.write_all(answer.as_bytes()).await.unwrap();
                }
            }
        });
        FakeIof {
            url,
            requests,
            times,
        }
    }

    pub fn requests(&self) -> Vec<Request> {
        self.requests.lock().unwrap().clone()
    }

    pub fn bodies(&self) -> Vec<String> {
        self.requests().into_iter().map(|r| r.body).collect()
    }

    /// The time between each request and the next.
    pub fn gaps(&self) -> Vec<Duration> {
        let times = self.times.lock().unwrap();
        times.windows(2).map(|pair| pair[1] - pair[0]).collect()
    }
}

/// Mosquitto 2.0.22, by digest, so every run uses the same broker.
pub const MOSQUITTO: &str =
    "eclipse-mosquitto@sha256:81a6193ae693942a3231cd3ac52875b02b7e3a19da671b2fb4b55cc874c5b279";

/// A broker in a container, removed when dropped.
pub struct Broker {
    container: String,
    /// Where the broker listens, `127.0.0.1:PORT`.
    pub address: String,
}

impl Broker {
    pub fn start() -> Broker {
        // The image's no-auth configuration listens on 1883 and lets any client in; Docker
        // publishes it on a free port of the loopback interface only.
        let output = Command::new("docker")
            .args(["run", "--detach", "--rm", "--publish", "127.0.0.1::1883"])
            .arg(MOSQUITTO)
            .args(["mosquitto", "-c", "/mosquitto-no-auth.conf"])
            .output()
            .expect("cannot run docker");
        assert!(
            output.status.success(),
            "cannot start Mosquitto: {output:?}"
        );
        let container = String::from_utf8(output.stdout).unwrap().trim().to_owned();
        let mut broker = Broker {
            container,
            address: String::new(),
        };
        let output = Command::new("docker")
            .args(["port", &broker.container, "1883/tcp"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let address = String::from_utf8(output.stdout).unwrap();
        broker.address = address.lines().next().unwrap().to_owned();
        broker
    }
}

impl Drop for Broker {
    fn drop(&mut self) {
        let _ = Command::new("docker")
            .args(["rm", "--force", &self.container])
            .output();
    }
}
