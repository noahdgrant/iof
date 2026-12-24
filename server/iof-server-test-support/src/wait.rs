//! How a test waits: for what happens, with a limit that only ends a test that hangs.

use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// How long something that has to happen may take before the test fails.
const PATIENCE: Duration = Duration::from_secs(60);

/// Waits until `happened` says so, for what tells nobody when it changes, such as a row of
/// the database. `what` is said when it never does.
pub async fn until(what: &str, mut happened: impl AsyncFnMut() -> bool) {
    let started = Instant::now();
    while !happened().await {
        assert!(started.elapsed() < PATIENCE, "never: {what}");
        // pause: what it asks about tells nobody when it changes.
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// An HTTP service that answers each request when the test says, and as it says, so the test
/// decides what happens while the request is out.
pub struct Asked(TcpListener);

impl Asked {
    pub async fn start() -> Self {
        Self(TcpListener::bind("127.0.0.1:0").await.unwrap())
    }

    /// Its address, as a grant's `hosts` names it.
    pub fn host(&self) -> String {
        self.0.local_addr().unwrap().to_string()
    }

    /// Whether a request has come that `next` has not given. It takes that request.
    pub async fn is_asked(&self) -> bool {
        tokio::time::timeout(Duration::ZERO, self.0.accept())
            .await
            .is_ok()
    }

    /// The next request, once it has come.
    pub async fn next(&self) -> Waiting {
        let (mut socket, _) = tokio::time::timeout(PATIENCE, self.0.accept())
            .await
            .expect("no request came")
            .unwrap();
        let mut read = Vec::new();
        // Its body too: a connection closed with some of it unread can lose the answer.
        while !whole(&read) {
            assert_ne!(socket.read_buf(&mut read).await.unwrap(), 0);
        }
        let head = String::from_utf8_lossy(&read);
        let path = head.split(' ').nth(1).unwrap().to_owned();
        Waiting { socket, path }
    }
}

/// Whether `read` holds a request's head and the body its `content-length` tells of.
fn whole(read: &[u8]) -> bool {
    let Some(end) = read.windows(4).position(|end| end == b"\r\n\r\n") else {
        return false;
    };
    let head = String::from_utf8_lossy(&read[..end]).to_ascii_lowercase();
    let length = head
        .lines()
        .find_map(|line| line.strip_prefix("content-length:"))
        .map_or(0, |length| length.trim().parse().unwrap());
    read.len() >= end + 4 + length
}

/// A request that waits for its answer.
pub struct Waiting {
    socket: TcpStream,
    /// The path it asks for.
    pub path: String,
}

impl Waiting {
    /// Answers 200 with `body`.
    pub async fn answer(mut self, body: &str) {
        let answer = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\
             connection: close\r\n\r\n{body}",
            body.len()
        );
        self.socket.write_all(answer.as_bytes()).await.unwrap();
    }
}
