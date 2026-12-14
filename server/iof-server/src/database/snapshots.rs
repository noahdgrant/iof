//! Long reads, such as a count across a fleet, beside the requests that take the
//! database in turn: on a connection of their own, off the thread that serves requests.
//! See "Reads beside check-ins" in `design/server.md`.

use sqlx::any::{AnyConnectOptions, AnyPoolOptions};
use sqlx::{Any, AnyPool, Transaction};
use tokio::runtime::Handle;
use tokio::sync::oneshot;

/// One connection that can only read. The reads take it in turn, so however many are
/// asked for at once, they keep one thread and one connection busy.
pub(crate) struct Snapshots(AnyPool);

impl Snapshots {
    /// Of the database `options` opens, which has been migrated. Nothing is opened before
    /// the first read.
    pub(crate) fn of(options: AnyConnectOptions) -> Self {
        let sqlite = options.database_url.scheme() == "sqlite";
        let pool = AnyPoolOptions::new()
            .max_connections(1)
            .after_connect(move |connection, _| {
                Box::pin(async move {
                    // A SQLite transaction reads one moment as it is. One of PostgreSQL
                    // does from this level up.
                    let reads_only = if sqlite {
                        "PRAGMA query_only = ON"
                    } else {
                        "SET SESSION CHARACTERISTICS AS TRANSACTION \
                         ISOLATION LEVEL REPEATABLE READ, READ ONLY"
                    };
                    sqlx::raw_sql(reads_only)
                        .execute(connection)
                        .await
                        .map(drop)
                })
            });
        Self(pool.connect_lazy_with(options))
    }

    /// Runs `read` on the state of one moment, every change answered before this call
    /// included. It holds no turn, so check-ins and changes go on meanwhile. The work on
    /// what is read is done on the same thread, apart from the one that serves requests.
    /// When nobody waits for the answer any more, as after a request's timeout, the read
    /// stops.
    pub(crate) async fn read<T, E>(
        &self,
        read: impl AsyncFnOnce(&mut Transaction<'static, Any>) -> Result<T, E> + Send + 'static,
    ) -> Result<T, E>
    where
        T: Send + 'static,
        E: From<sqlx::Error> + Send + 'static,
    {
        // Its turn comes first, so a read that waits for it keeps no thread.
        let mut transaction = self.0.begin().await?;
        // Dropped with this call, which `unwanted` then sees.
        let (_wanted, unwanted) = oneshot::channel::<()>();
        let runtime = Handle::current();
        let reading = tokio::task::spawn_blocking(move || {
            runtime.block_on(async move {
                tokio::select! {
                    answer = read(&mut transaction) => answer,
                    _ = unwanted => Err(sqlx::Error::PoolClosed.into()),
                }
            })
        });
        // It fails only when `read` panics, which has been written on stderr.
        reading
            .await
            .unwrap_or_else(|_| Err(sqlx::Error::WorkerCrashed.into()))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::super::{Location, migrate, open, pool};
    use super::*;

    /// How long something that has to happen may take before the test fails.
    const PATIENCE: Duration = Duration::from_secs(60);

    /// The pool requests take in turn, on a migrated database, and the snapshots of it.
    async fn opened() -> (tempfile::TempDir, AnyPool, Snapshots) {
        let dir = tempfile::tempdir().unwrap();
        let location = match std::env::var("IOF_TEST_POSTGRES") {
            Err(_) => Location::Sqlite(dir.path().join("iof.db")),
            Ok(server) => {
                let server = server.trim_end_matches('/');
                let admin = open(Location::Postgres(format!("{server}/postgres")));
                let name = dir.path().file_name().unwrap().as_encoded_bytes();
                let hex: String = name.iter().map(|byte| format!("{byte:02x}")).collect();
                let create = format!("CREATE DATABASE iof_{hex}");
                sqlx::raw_sql(sqlx::AssertSqlSafe(create))
                    .execute(&mut admin.await.unwrap())
                    .await
                    .unwrap();
                Location::Postgres(format!("{server}/iof_{hex}"))
            }
        };
        migrate(&location).await.unwrap();
        let pool = pool(&location).await.unwrap();
        let snapshots = Snapshots::of(pool.connect_options().as_ref().clone());
        (dir, pool, snapshots)
    }

    async fn flags(
        transaction: &mut Transaction<'static, Any>,
    ) -> Result<Vec<String>, sqlx::Error> {
        sqlx::query_scalar("SELECT name FROM flags ORDER BY name")
            .fetch_all(&mut **transaction)
            .await
    }

    async fn add_flag(pool: &AnyPool, name: &str) {
        sqlx::query("INSERT INTO flags (name, created_at) VALUES ($1, 1)")
            .bind(name)
            .execute(pool)
            .await
            .unwrap();
    }

    /// The test's runtime has one thread, as the server's has, so this also fails when
    /// the read works on it.
    #[tokio::test]
    async fn a_change_is_made_while_a_read_goes_on_and_the_read_stays_in_its_moment() {
        let (_dir, pool, snapshots) = opened().await;
        add_flag(&pool, "before").await;
        let (begun, has_begun) = oneshot::channel();
        let (changed, has_changed) = mpsc::channel();
        let reading = snapshots.read(async move |transaction| {
            let first = flags(transaction).await?;
            begun.send(()).unwrap();
            // Keeps its thread, as working on many rows does.
            has_changed.recv_timeout(PATIENCE).expect("no change made");
            Ok::<_, sqlx::Error>((first, flags(transaction).await?))
        });
        let changing = async {
            has_begun.await.unwrap();
            add_flag(&pool, "during").await;
            changed.send(()).unwrap();
        };

        let (read, ()) = tokio::join!(reading, changing);

        let before = vec!["before".to_owned()];
        assert_eq!(read.unwrap(), (before.clone(), before));
        let next = snapshots.read(flags).await.unwrap();
        assert_eq!(next, ["before", "during"]);
    }

    #[tokio::test]
    async fn a_read_nobody_waits_for_stops_and_the_next_gets_its_turn() {
        let (_dir, _pool, snapshots) = opened().await;
        let endless = snapshots.read(async |transaction| {
            flags(transaction).await?;
            std::future::pending::<Result<(), sqlx::Error>>().await
        });
        let given_up = tokio::time::timeout(Duration::from_millis(200), endless).await;
        assert!(given_up.is_err());

        let next = tokio::time::timeout(PATIENCE, snapshots.read(flags)).await;

        assert_eq!(next.unwrap().unwrap(), Vec::<String>::new());
    }

    #[tokio::test]
    async fn a_snapshot_cannot_write() {
        let (_dir, _pool, snapshots) = opened().await;

        let written = snapshots
            .read(async |transaction| {
                sqlx::query("DELETE FROM flags")
                    .execute(&mut **transaction)
                    .await
            })
            .await;

        let why = written.unwrap_err().to_string();
        assert!(why.contains("read"), "{why}");
    }
}
