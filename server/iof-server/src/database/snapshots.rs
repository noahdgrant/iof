//! Reads beside the requests that take the database in turn. Long ones, such as a count
//! across a fleet, are on a connection of their own, off the thread that serves requests:
//! see "Reads beside check-ins" in `design/server.md`. The short ones of plugins' calls are
//! on others, so that they wait for neither.

use sqlx::any::{AnyConnectOptions, AnyPoolOptions};
use sqlx::{Any, AnyConnection, AnyPool, Row, Transaction};
use tokio::runtime::Handle;
use tokio::sync::oneshot;

use super::postgres;

/// How many of the [`short_reads`] run at once. Each takes well under a millisecond on
/// SQLite, and on PostgreSQL this is how many connections a copy holds for them at most.
pub(super) const SHORT_READS: u32 = 4;

/// Connections that can only read, for reads as short as a row or two: each sees every
/// change answered before it began, and waits for no change under way.
///
/// SQLite writes its write-ahead log back by itself, and these do not start it over as
/// [`Snapshots`] does: once it is written back, a read takes nothing from it, so the next
/// change uses its space again.
pub(crate) fn short_reads(options: AnyConnectOptions) -> AnyPool {
    only_reading(&options, SHORT_READS).connect_lazy_with(options)
}

/// A pool of at most `most` connections that can only read, whose transactions each read
/// one moment, of the database `options` opens, which has been migrated.
pub(super) fn only_reading(options: &AnyConnectOptions, most: u32) -> AnyPoolOptions {
    let sqlite = options.database_url.scheme() == "sqlite";
    AnyPoolOptions::new()
        .max_connections(most)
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
                sqlx::raw_sql(reads_only).execute(&mut *connection).await?;
                if !sqlite {
                    postgres::without_jit(connection).await?;
                }
                Ok(())
            })
        })
}

/// One connection that can only read. The reads take it in turn, so however many are
/// asked for at once, they keep one thread and one connection busy.
pub(crate) struct Snapshots(AnyPool);

impl Snapshots {
    /// Of the database `options` opens, which has been migrated. Nothing is opened before
    /// the first read.
    pub(crate) fn of(options: AnyConnectOptions) -> Self {
        let sqlite = options.database_url.scheme() == "sqlite";
        let pool = only_reading(&options, 1).before_acquire(move |connection, _| {
            Box::pin(async move {
                if sqlite {
                    // The log is tried again at the next read, and this one goes on.
                    let _ = start_log_over(connection).await;
                }
                Ok(true)
            })
        });
        Self(pool.connect_lazy_with(options))
    }

    /// Opens its one connection now, so a database that cannot give it refuses the copy
    /// at start.
    pub(crate) async fn open(&self) -> Result<(), sqlx::Error> {
        self.0.acquire().await.map(drop)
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
        // Its turn comes first, so a read that waits for it keeps no thread. Within a
        // request, the wait draws on its budget.
        let mut transaction = super::budget::bounded(self.0.begin()).await?;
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

/// How many pages SQLite's write-ahead log may hold before a read starts it over: what
/// SQLite itself writes back at.
const LOG_PAGES: i64 = 1000;

/// Empties SQLite's write-ahead log once it is long. SQLite writes the log back by itself,
/// but uses its space again only when a change finds nobody reading from it, which reads
/// that follow each other may never allow. This runs between two of them, on their own connection.
async fn start_log_over(connection: &mut AnyConnection) -> Result<(), sqlx::Error> {
    // Most of the work, and no change waits for it.
    let pages: i64 = sqlx::query("PRAGMA wal_checkpoint(PASSIVE)")
        .fetch_one(&mut *connection)
        .await?
        .try_get(1)?;
    if pages < LOG_PAGES {
        return Ok(());
    }
    // Changes wait for the rest, so it waits for nobody: while a backup reads, it is left.
    sqlx::raw_sql("PRAGMA busy_timeout = 0")
        .execute(&mut *connection)
        .await?;
    let emptied = sqlx::raw_sql("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(&mut *connection)
        .await;
    // What sqlx opens a connection with.
    sqlx::raw_sql("PRAGMA busy_timeout = 5000")
        .execute(&mut *connection)
        .await?;
    emptied.map(drop)
}

#[cfg(test)]
pub(super) mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::super::{Location, migrate, of_groups, open, pool};
    use super::*;

    /// How long something that has to happen may take before the test fails.
    const PATIENCE: Duration = Duration::from_secs(60);

    /// The pool requests take in turn, on a migrated database, and the snapshots of it.
    pub(crate) async fn opened() -> (tempfile::TempDir, super::super::Pool, Snapshots) {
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
        let snapshots = Snapshots::of(pool.connect_options());
        (dir, pool, snapshots)
    }

    async fn flags(
        transaction: &mut Transaction<'static, Any>,
    ) -> Result<Vec<String>, sqlx::Error> {
        sqlx::query_scalar("SELECT name FROM flags ORDER BY name")
            .fetch_all(&mut **transaction)
            .await
    }

    async fn add_flag(pool: &super::super::Pool, name: &str) {
        sqlx::query("INSERT INTO flags (name, created_at) VALUES ($1, 1)")
            .bind(name)
            .execute(&mut pool.writing().await)
            .await
            .unwrap();
    }

    /// The test's runtime has one thread, as the server's has, so this also fails when
    /// the read works on it.
    #[tokio::test]
    async fn a_change_is_made_while_a_read_goes_on_and_the_read_stays_in_its_moment() {
        let (_dir, served, snapshots) = opened().await;
        add_flag(&served, "before").await;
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
            add_flag(&served, "during").await;
            changed.send(()).unwrap();
        };

        let (read, ()) = tokio::join!(reading, changing);

        let before = vec!["before".to_owned()];
        assert_eq!(read.unwrap(), (before.clone(), before));
        let next = snapshots.read(flags).await.unwrap();
        assert_eq!(next, ["before", "during"]);
    }

    /// PostgreSQL alone looks at the conditions of groups nobody asked about, or compiles
    /// the query, unless it is kept from both.
    #[tokio::test]
    async fn postgresql_reads_only_the_groups_asked_about_and_compiles_nothing() {
        if std::env::var_os("IOF_TEST_POSTGRES").is_none() {
            return;
        }
        let (_dir, served, snapshots) = opened().await;
        let pool = served.raw().clone();
        const JIT: &str = "SELECT current_setting('jit')";
        let served: String = sqlx::query_scalar(JIT).fetch_one(&pool).await.unwrap();

        let (read, plan) = snapshots
            .read(async |transaction| {
                let read: String = sqlx::query_scalar(JIT)
                    .fetch_one(&mut **transaction)
                    .await?;
                let explain = format!(
                    "EXPLAIN SELECT device_id FROM group_members WHERE project = $1 AND {}",
                    of_groups(transaction, "$2")
                );
                let plan: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(explain))
                    .bind("default")
                    .bind(r#"["night"]"#)
                    .fetch_all(&mut **transaction)
                    .await?;
                Ok::<_, sqlx::Error>((read, plan.join("\n")))
            })
            .await
            .unwrap();

        assert_eq!((served.as_str(), read.as_str()), ("off", "off"));
        let groups = plan.split(" on groups g ").nth(1).expect(&plan);
        let scan = groups.split("->").next().unwrap();
        assert!(scan.contains("name = ANY"), "{plan}");
    }

    #[tokio::test]
    async fn a_read_nobody_waits_for_stops_and_the_next_gets_its_turn() {
        let (_dir, served, snapshots) = opened().await;
        let _pool = served.raw().clone();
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
        let (_dir, served, snapshots) = opened().await;
        let _pool = served.raw().clone();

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

    /// Two callers that read again and again, so one read begins as another ends. Several
    /// changes are made during each and few between two, so SQLite finds no moment to start
    /// its log over by itself.
    #[tokio::test]
    async fn the_write_ahead_log_stays_small_while_reads_follow_each_other() {
        let (dir, served, snapshots) = opened().await;
        let pool = served.raw().clone();
        // PostgreSQL has no such log.
        if !dir.path().join("iof.db").exists() {
            return;
        }
        add_flag(&served, "f").await;
        let log = dir.path().join("iof.db-wal");
        let written = std::cell::Cell::new(false);
        let reader = async || {
            while !written.get() {
                let read = snapshots.read(async |transaction| {
                    let read = flags(transaction).await;
                    // pause: how long the read takes, over several changes.
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    read
                });
                assert_eq!(read.await.unwrap(), ["f"]);
            }
        };
        let writer = async {
            let mut largest = 0;
            for change in 0..200 {
                sqlx::query("UPDATE flags SET description = $1")
                    .bind(format!("{change:04}").repeat(50_000))
                    .execute(&pool)
                    .await
                    .unwrap();
                largest = largest.max(std::fs::metadata(&log).unwrap().len());
                // pause: the pace of the changes.
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
            written.set(true);
            largest
        };

        let (largest, (), ()) = tokio::join!(writer, reader(), reader());

        // 40 MB were written, and SQLite writes its log back from 4 MB.
        println!("the log reached {largest} bytes");
        assert!(largest < 12_000_000, "{largest} bytes");
    }

    /// Three callers whose reads follow each other with no pause, as plugins' calls do on a
    /// busy server, while changes are made.
    #[tokio::test]
    async fn the_write_ahead_log_stays_small_while_short_reads_follow_each_other() {
        let (dir, served, _snapshots) = opened().await;
        let pool = served.raw().clone();
        // PostgreSQL has no such log.
        if !dir.path().join("iof.db").exists() {
            return;
        }
        let reads = short_reads(served.connect_options());
        add_flag(&served, "f").await;
        let log = dir.path().join("iof.db-wal");
        let written = std::cell::Cell::new(false);
        let reader = async || {
            while !written.get() {
                let mut transaction = reads.begin().await.unwrap();
                assert_eq!(flags(&mut transaction).await.unwrap(), ["f"]);
            }
        };
        let writer = async {
            let mut largest = 0;
            for change in 0..200 {
                sqlx::query("UPDATE flags SET description = $1")
                    .bind(format!("{change:04}").repeat(50_000))
                    .execute(&pool)
                    .await
                    .unwrap();
                largest = largest.max(std::fs::metadata(&log).unwrap().len());
            }
            written.set(true);
            largest
        };

        let (largest, (), (), ()) = tokio::join!(writer, reader(), reader(), reader());

        // 40 MB were written, and SQLite writes its log back from 4 MB.
        println!("the log reached {largest} bytes");
        assert!(largest < 12_000_000, "{largest} bytes");
    }

    /// A change under way holds the one connection requests take, and, on PostgreSQL, the
    /// lock of the data.
    #[tokio::test]
    async fn a_short_read_waits_for_no_change_and_cannot_write() {
        let (_dir, served, _snapshots) = opened().await;
        let reads = short_reads(served.connect_options());
        add_flag(&served, "before").await;
        let mut change = served.begin(super::super::Turn::Work).await.unwrap();
        sqlx::query("DELETE FROM flags")
            .execute(&mut *change)
            .await
            .unwrap();

        let reading = async { flags(&mut reads.begin().await.unwrap()).await };
        let read = tokio::time::timeout(PATIENCE, reading).await;
        assert_eq!(read.unwrap().unwrap(), ["before"]);
        change.commit().await.unwrap();
        let next = flags(&mut reads.begin().await.unwrap()).await;
        assert_eq!(next.unwrap(), Vec::<String>::new());

        let written = sqlx::query("DELETE FROM flags").execute(&reads).await;
        let why = written.unwrap_err().to_string();
        assert!(why.contains("read"), "{why}");
    }
}
