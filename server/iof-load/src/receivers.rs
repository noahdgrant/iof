//! What receives the fleet's check-in events in a scenario with `receivers`: a webhook
//! endpoint the harness serves itself, and a plugin the servers run (IOF-408). And what
//! PostgreSQL's MultiXacts cost meanwhile: many check-ins at once take `FOR KEY SHARE` on
//! the rows of the project, the endpoint and the plugin, which makes a MultiXact for each
//! new set of holders. See "The risk the capacity run watches" in the server design's
//! decision on turns by project.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use iof_client::PluginGrant;
use serde::Serialize;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::Instant;

/// The events a check-in makes, which the endpoint and the plugin receive.
pub const EVENTS: [&str; 4] = [
    "device.first_check_in",
    "device.flag_confirmed",
    "device.flag_reverted",
    "device.set_refused",
];
/// The project the harness's fleet checks in to.
const PROJECT: &str = "default";
/// How much the plugin may store: the example plugin keeps a count and the last event's
/// type.
const PLUGIN_STORAGE_BYTES: u64 = 4096;
/// How often the harness looks at what PostgreSQL's sessions wait for.
const SAMPLED_EVERY: Duration = Duration::from_millis(100);

/// The webhook endpoint, which answers every delivery 204 and counts it.
pub struct Endpoint {
    pub url: String,
    received: Arc<AtomicUsize>,
}

impl Endpoint {
    /// Listens on this machine, where the servers run, until the harness exits.
    pub async fn start() -> Result<Self, String> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|error| format!("the webhook endpoint: {error}"))?;
        let address = listener
            .local_addr()
            .map_err(|error| format!("the webhook endpoint: {error}"))?;
        let received = Arc::new(AtomicUsize::new(0));
        let counted = received.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(answer(stream, counted.clone()));
            }
        });
        Ok(Self {
            url: format!("http://{address}/events"),
            received,
        })
    }

    /// The deliveries it has received.
    pub fn received(&self) -> usize {
        self.received.load(Ordering::Relaxed)
    }
}

/// Answers each request of one connection 204, and counts it.
async fn answer(stream: TcpStream, received: Arc<AtomicUsize>) {
    let mut stream = BufReader::new(stream);
    loop {
        let mut length = 0;
        let mut line = String::new();
        loop {
            line.clear();
            match stream.read_line(&mut line).await {
                Ok(0) | Err(_) => return,
                Ok(_) => {}
            }
            if line == "\r\n" {
                break;
            }
            if let Some((name, value)) = line.split_once(':')
                && name.eq_ignore_ascii_case("content-length")
            {
                length = value.trim().parse().unwrap_or(0);
            }
        }
        let mut body = vec![0; length];
        if stream.read_exact(&mut body).await.is_err() {
            return;
        }
        received.fetch_add(1, Ordering::Relaxed);
        let answered = stream
            .get_mut()
            .write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n")
            .await;
        if answered.is_err() {
            return;
        }
    }
}

/// Registers `endpoint` for the check-in events, and grants `plugin`, which the servers
/// run, the same events.
pub async fn register(
    operator: &iof_client::Client,
    endpoint: &Endpoint,
    plugin: &str,
) -> Result<(), String> {
    let events: Vec<String> = EVENTS.iter().map(|event| (*event).to_owned()).collect();
    operator
        .create_webhook(&endpoint.url, &events)
        .await
        .map_err(|error| format!("registering the webhook endpoint: {error}"))?;
    let grant = PluginGrant {
        projects: vec![PROJECT.to_owned()],
        role: None,
        events,
        storage_bytes: Some(PLUGIN_STORAGE_BYTES),
        clock: false,
        hosts: Vec::new(),
        decision_hook: None,
        field_source: None,
    };
    operator
        .set_plugin_grant(plugin, &grant)
        .await
        .map_err(|error| format!("granting the plugin {plugin} the check-in events: {error}"))
}

/// What the endpoint and the plugin received during the run.
#[derive(Debug, Serialize)]
pub struct Received {
    /// The deliveries the webhook endpoint received.
    pub webhook_deliveries: usize,
    /// The events the servers had queued for the plugin and not yet given it at the end.
    pub plugin_events_queued: Option<u64>,
}

/// What PostgreSQL's MultiXacts cost over the run: what `pg_stat_slru` counted for each of
/// their caches, and how often its sessions were seen waiting on one of them.
#[derive(Debug, Default, Serialize)]
pub struct MultiXact {
    pub caches: Vec<Cache>,
    /// How many times the harness looked at `pg_stat_activity`, once each
    /// `SAMPLED_EVERY`.
    pub samples: u64,
    /// For each MultiXact wait event seen, how many sessions were seen waiting on it, over
    /// all the samples.
    pub waits: Vec<Waits>,
}

/// One MultiXact cache of `pg_stat_slru`, over the run.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Cache {
    pub name: String,
    pub blks_zeroed: i64,
    pub blks_hit: i64,
    pub blks_read: i64,
    pub blks_written: i64,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Waits {
    pub event: String,
    pub sessions: u64,
}

/// The MultiXact caches of `pg_stat_slru` now.
async fn caches(connection: &mut sqlx::PgConnection) -> Result<Vec<Cache>, String> {
    let rows: Vec<(String, i64, i64, i64, i64)> = sqlx::query_as(
        "SELECT name, blks_zeroed, blks_hit, blks_read, blks_written FROM pg_stat_slru
         WHERE name ILIKE 'multixact%' ORDER BY name",
    )
    .fetch_all(connection)
    .await
    .map_err(|error| format!("PostgreSQL: {error}"))?;
    Ok(rows
        .into_iter()
        .map(
            |(name, blks_zeroed, blks_hit, blks_read, blks_written)| Cache {
                name,
                blks_zeroed,
                blks_hit,
                blks_read,
                blks_written,
            },
        )
        .collect())
}

/// What changed in each cache from `before` to `after`.
fn since(before: &[Cache], after: Vec<Cache>) -> Vec<Cache> {
    after
        .into_iter()
        .map(
            |cache| match before.iter().find(|old| old.name == cache.name) {
                Some(old) => Cache {
                    blks_zeroed: cache.blks_zeroed - old.blks_zeroed,
                    blks_hit: cache.blks_hit - old.blks_hit,
                    blks_read: cache.blks_read - old.blks_read,
                    blks_written: cache.blks_written - old.blks_written,
                    name: cache.name,
                },
                None => cache,
            },
        )
        .collect()
}

/// Watches PostgreSQL's MultiXacts from now until `end`, on a connection of its own.
pub struct Watch {
    before: Vec<Cache>,
    url: String,
    sampling: tokio::task::JoinHandle<Result<(u64, Vec<Waits>), String>>,
}

impl Watch {
    pub async fn start(url: &str, end: Instant) -> Result<Self, String> {
        let connect = || async {
            <sqlx::PgConnection as sqlx::Connection>::connect(url)
                .await
                .map_err(|error| format!("PostgreSQL: {error}"))
        };
        let before = caches(&mut connect().await?).await?;
        let mut sampled = connect().await?;
        let sampling = tokio::spawn(async move {
            let mut samples = 0;
            let mut waits: Vec<Waits> = Vec::new();
            while Instant::now() < end {
                let seen: Vec<(String, i64)> = sqlx::query_as(
                    "SELECT wait_event, count(*) FROM pg_stat_activity
                     WHERE wait_event ILIKE 'multixact%' GROUP BY wait_event",
                )
                .fetch_all(&mut sampled)
                .await
                .map_err(|error| format!("PostgreSQL: {error}"))?;
                samples += 1;
                for (event, sessions) in seen {
                    let sessions = u64::try_from(sessions).unwrap_or(0);
                    match waits.iter_mut().find(|waits| waits.event == event) {
                        Some(waits) => waits.sessions += sessions,
                        None => waits.push(Waits { event, sessions }),
                    }
                }
                tokio::time::sleep(SAMPLED_EVERY).await;
            }
            waits.sort_by(|one, other| one.event.cmp(&other.event));
            Ok((samples, waits))
        });
        Ok(Self {
            before,
            url: url.to_owned(),
            sampling,
        })
    }

    /// What it saw, once the run has ended.
    pub async fn finish(self) -> Result<MultiXact, String> {
        let (samples, waits) = self.sampling.await.map_err(|error| error.to_string())??;
        let mut connection = <sqlx::PgConnection as sqlx::Connection>::connect(&self.url)
            .await
            .map_err(|error| format!("PostgreSQL: {error}"))?;
        let after = caches(&mut connection).await?;
        Ok(MultiXact {
            caches: since(&self.before, after),
            samples,
            waits,
        })
    }
}

/// How many events the servers hold queued for plugins, which the harness reads at the end.
pub async fn plugin_events_queued(url: &str) -> Result<u64, String> {
    let mut connection = <sqlx::PgConnection as sqlx::Connection>::connect(url)
        .await
        .map_err(|error| format!("PostgreSQL: {error}"))?;
    let (queued,): (i64,) = sqlx::query_as("SELECT count(*) FROM plugin_events")
        .fetch_one(&mut connection)
        .await
        .map_err(|error| format!("PostgreSQL: {error}"))?;
    Ok(u64::try_from(queued).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cache(name: &str, zeroed: i64) -> Cache {
        Cache {
            name: name.to_owned(),
            blks_zeroed: zeroed,
            blks_hit: zeroed * 10,
            blks_read: 0,
            blks_written: zeroed,
        }
    }

    #[test]
    fn a_cache_counts_what_changed_over_the_run() {
        let before = [cache("MultiXactMember", 2), cache("MultiXactOffset", 1)];

        let over = since(
            &before,
            vec![cache("MultiXactMember", 5), cache("MultiXactOffset", 1)],
        );

        assert_eq!(
            over,
            [cache("MultiXactMember", 3), cache("MultiXactOffset", 0)]
        );
    }

    #[tokio::test]
    async fn the_endpoint_answers_each_delivery_and_counts_it() {
        let endpoint = Endpoint::start().await.unwrap();
        let client = reqwest::Client::new();

        for _ in 0..3 {
            let answer = client
                .post(&endpoint.url)
                .body(r#"{"type": "device.flag_confirmed"}"#)
                .send()
                .await
                .unwrap();
            assert_eq!(answer.status().as_u16(), 204);
        }

        assert_eq!(endpoint.received(), 3);
    }
}
