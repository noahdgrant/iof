//! Where the server keeps all of its state, a SQLite file or a PostgreSQL database, and
//! its migrations. Both are read and written with the same queries.
//!
//! Migrations only go forward: a released file in `migrations/` or `migrations-postgres/`
//! is never edited, and a change to the schema is a new file in each.

mod budget;
mod collation;
mod copy;
pub(crate) mod postgres;
mod queues;
mod snapshots;

use std::fmt;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use sqlx::any::{AnyConnectOptions, AnyPoolOptions, AnyTypeInfo, AnyTypeInfoKind, AnyValueRef};
use sqlx::pool::{MaybePoolConnection, PoolConnection};
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{AnyConnection, AnyPool, Connection, SqliteConnection, Transaction, ValueRef};

use crate::last_check_ins::LastCheckIns;
use crate::metrics::Waits;
use crate::project_settings::Remembered;

pub use budget::Budget;
pub(crate) use budget::{Uncommitted, bounded, commit, ran_out};
pub use copy::move_to_postgres;

/// The keys of the advisory locks of turns on PostgreSQL, and what a serving connection
/// calls its session, from which the tests' check of turns is written.
pub mod locks {
    pub use super::postgres::{
        APPLICATION, DEVICES, INSTALL, LOCKS, PLUGINS, PROJECTS, device_key,
    };
}
#[cfg(test)]
pub(crate) use snapshots::tests::opened;
pub(crate) use snapshots::{Snapshots, short_reads};

/// Where the state is, as the configuration chooses.
#[derive(Clone, PartialEq, Eq)]
pub enum Location {
    /// A SQLite file, for one copy of the server.
    Sqlite(PathBuf),
    /// A PostgreSQL database, which any number of copies share, by its connection URL.
    Postgres(String),
}

/// The URL may hold a password, so it is never printed.
impl fmt::Display for Location {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sqlite(path) => path.display().fmt(formatter),
            Self::Postgres(_) => formatter.write_str("(PostgreSQL)"),
        }
    }
}

impl fmt::Debug for Location {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, formatter)
    }
}

impl From<&Location> for Location {
    fn from(location: &Location) -> Self {
        location.clone()
    }
}

impl From<PathBuf> for Location {
    fn from(path: PathBuf) -> Self {
        Self::Sqlite(path)
    }
}

impl From<&PathBuf> for Location {
    fn from(path: &PathBuf) -> Self {
        Self::Sqlite(path.clone())
    }
}

impl From<&Path> for Location {
    fn from(path: &Path) -> Self {
        Self::Sqlite(path.to_owned())
    }
}

impl Location {
    /// The URL sqlx connects to. A SQLite file is created when `create` is set.
    fn url(&self, create: bool) -> Result<String, String> {
        match self {
            Self::Postgres(url) => Ok(url.clone()),
            Self::Sqlite(path) => {
                let text = path.to_str().ok_or_else(|| {
                    format!(
                        "cannot open the database {}: the path is not UTF-8",
                        path.display()
                    )
                })?;
                let encoded = utf8_percent_encode(text, NON_ALPHANUMERIC);
                let mode = if create { "rwc" } else { "rw" };
                Ok(format!("sqlite:{encoded}?mode={mode}"))
            }
        }
    }
}

/// A flag column or condition as it is read. SQLite stores a boolean as the integer 0 or
/// 1, and PostgreSQL gives a condition as a boolean.
pub(crate) struct Bit(pub bool);

impl From<Bit> for bool {
    fn from(bit: Bit) -> Self {
        bit.0
    }
}

impl sqlx::Type<sqlx::Any> for Bit {
    fn type_info() -> AnyTypeInfo {
        <i64 as sqlx::Type<sqlx::Any>>::type_info()
    }

    fn compatible(kind: &AnyTypeInfo) -> bool {
        kind.kind() == AnyTypeInfoKind::Bool || kind.kind().is_integer()
    }
}

impl<'r> sqlx::Decode<'r, sqlx::Any> for Bit {
    fn decode(value: AnyValueRef<'r>) -> Result<Self, sqlx::error::BoxDynError> {
        if value.type_info().kind() == AnyTypeInfoKind::Bool {
            <bool as sqlx::Decode<sqlx::Any>>::decode(value).map(Self)
        } else {
            <i64 as sqlx::Decode<sqlx::Any>>::decode(value).map(|number| Self(number != 0))
        }
    }
}

/// What every connection by sqlx's `Any` driver needs.
fn drivers() {
    collation::register();
    sqlx::any::install_default_drivers();
}

/// The options of a connection to the SQLite file at `path`.
fn sqlite_options(path: &Path) -> SqliteConnectOptions {
    collation::register();
    SqliteConnectOptions::new().filename(path)
}

/// The reason a database operation failed, without the SQL.
fn reason(error: sqlx::Error) -> String {
    match error.as_database_error() {
        Some(error) => error.message().to_owned(),
        None => error.to_string(),
    }
}

/// Opens one connection to the database, creating a SQLite file that is not there.
///
/// Foreign keys are on, so deleting a flag or a device deletes the rows that hang off it.
pub async fn open(location: impl Into<Location>) -> Result<AnyConnection, String> {
    let location = location.into();
    drivers();
    AnyConnection::connect(&location.url(true)?)
        .await
        .map_err(|error| format!("cannot open the database {location}: {}", reason(error)))
}

/// How many connections a pool opened outside a configured server holds for requests on
/// PostgreSQL, as a command such as `init` or a test opens it: the fewest a copy may hold.
pub const FEWEST_CONNECTIONS: u32 = 2;

/// Opens the database for serving, for a command or a test: see [`serving_pool`]. On
/// PostgreSQL it holds [`FEWEST_CONNECTIONS`] for requests.
pub async fn pool(location: impl Into<Location>) -> Result<Pool, String> {
    serving_pool(location.into(), None, FEWEST_CONNECTIONS).await
}

/// Opens the database for serving, every connection of it as it opens, so a database that
/// cannot give a copy what it needs refuses it at start and not under load.
///
/// On SQLite, one connection for requests, which take it in turn: SQLite has one writer at
/// a time, so a second would only wait for the first or fail as busy. On PostgreSQL,
/// `connections` for requests, each transaction taking its turn as it begins (see
/// [`Turn`]), one of which only operators' changes take, and as many for plugins' turns.
/// Beside them, connections that only read, for authentication: as many again on
/// PostgreSQL, and as many as plugins' short reads on SQLite. The long reads are on `Snapshots`, and plugins' short ones on `short_reads`.
///
/// `idle` is how long PostgreSQL leaves a transaction with nothing to do before it ends its
/// connection, so a copy that stopped answering in one frees its turns. The server calls
/// nothing outside while it is in a transaction.
pub(crate) async fn serving_pool(
    location: Location,
    idle: Option<Duration>,
    connections: u32,
) -> Result<Pool, String> {
    drivers();
    let url = location.url(true)?;
    let failed =
        |error: sqlx::Error| format!("cannot open the database {location}: {}", reason(error));
    let options = AnyConnectOptions::from_str(&url).map_err(failed)?;
    let postgres = matches!(location, Location::Postgres(_));
    let serving = if postgres {
        connections.max(FEWEST_CONNECTIONS)
    } else {
        1
    };
    // On PostgreSQL one of them is kept for operators' changes, and the rest serve every
    // request.
    let others = if postgres { serving - 1 } else { serving };
    // A connection found broken fails its transaction with nothing written, so none is
    // pinged before it is lent: a round trip less for each.
    let options_of = |count: u32| {
        let pool = AnyPoolOptions::new()
            .max_connections(count)
            .min_connections(count)
            .test_before_acquire(false);
        if postgres {
            postgres::serving(pool, idle)
        } else {
            pool
        }
    };
    let pool = options_of(others)
        .connect_with(options.clone())
        .await
        .map_err(failed)?;
    let changes = postgres.then(|| options_of(1).connect_lazy_with(options.clone()));
    let reading = if postgres {
        serving
    } else {
        snapshots::SHORT_READS
    };
    let auth = snapshots::only_reading(&options, reading)
        .min_connections(reading)
        .test_before_acquire(false)
        .connect_lazy_with(options.clone());
    let turns = postgres.then(|| postgres::turns(serving).connect_lazy_with(options));
    let whole = async {
        open_whole(&pool, others).await?;
        if let Some(changes) = &changes {
            open_whole(changes, 1).await?;
        }
        open_whole(&auth, reading).await?;
        if let Some(turns) = &turns {
            open_whole(turns, serving).await?;
        }
        Ok::<(), sqlx::Error>(())
    };
    if let Err(error) = whole.await {
        pool.close().await;
        if let Some(changes) = &changes {
            changes.close().await;
        }
        auth.close().await;
        if let Some(turns) = &turns {
            turns.close().await;
        }
        return Err(if postgres {
            format!(
                "cannot open the connections a copy holds on {location}: {}. A copy holds \
                 3 × [postgres] connections + 6 connections, here {}: connections for \
                 requests, as many for authentication and as many for plugins' turns, one for \
                 counts, four for plugins' short reads and one for its place in the install. \
                 The database's max_connections has to cover that for every copy, and beside \
                 them superuser_reserved_connections and reserved_connections, the extra copy \
                 of a rolling deploy, commands such as backup, and the new connection of a \
                 copy that rejoins",
                reason(error),
                3 * u64::from(serving) + 6
            )
        } else {
            failed(error)
        });
    }
    Ok(Pool {
        pool,
        changes,
        auth,
        turns,
        queues: Arc::default(),
        auth_queues: Arc::default(),
        postgres,
        timed_wait: None,
        deadlocks: Arc::default(),
        remembered: Arc::default(),
        waits: None,
        last_check_ins: Arc::default(),
    })
}

/// Opens the connections of the reads beside the requests, the long ones of `snapshots` and
/// plugins' short ones of `reads`, as a copy starts, so a database that cannot give them
/// refuses it then and not under load.
pub(crate) async fn open_beside(snapshots: &Snapshots, reads: &AnyPool) -> Result<(), String> {
    let opened = async {
        snapshots.open().await?;
        open_whole(reads, snapshots::SHORT_READS).await
    };
    opened.await.map_err(|error| {
        format!(
            "cannot open the connections a copy reads beside its requests with: {}. On \
             PostgreSQL a copy holds 3 × [postgres] connections + 6 connections, which the \
             database's max_connections has to cover for every copy",
            reason(error)
        )
    })
}

/// Opens every one of the `count` connections of `pool` now, by holding them all at once.
async fn open_whole(pool: &AnyPool, count: u32) -> Result<(), sqlx::Error> {
    let mut held = Vec::new();
    for _ in 0..count {
        held.push(pool.acquire().await?);
    }
    Ok(())
}

/// The database a copy serves from. It gives no connection that writes but in a
/// transaction that has taken its turn, so a path cannot write without one by forgetting
/// it: [`Pool::begin`] names the turn, [`Pool::read`] and [`Pool::reading`] only read, which
/// PostgreSQL enforces, and [`Pool::applying`] writes only once it has taken the install's
/// turn, which its type enforces.
#[derive(Clone)]
pub struct Pool {
    /// The connections every request takes: on PostgreSQL all of them but one, which is
    /// kept in `changes`.
    pool: AnyPool,
    /// On PostgreSQL the one serving connection only operators' changes take, besides
    /// those of `pool`: so requests other than changes hold at most `connections` less
    /// one, and a change finds a connection as soon as one change ahead of it ends. See
    /// "What holds on one connection" in the server design's decision on turns by project.
    changes: Option<AnyPool>,
    /// Connections that only read, for authentication, which so waits for no change and no
    /// plugin's read.
    auth: AnyPool,
    /// On PostgreSQL, the connections that hold plugins' turns.
    turns: Option<AnyPool>,
    /// The order requests take a connection of `pool` in.
    queues: Arc<queues::Queues>,
    /// The order requests take a connection of `auth` in, which is the same.
    auth_queues: Arc<queues::Queues>,
    postgres: bool,
    /// `database_wait_ms`, which timed work waits for the database within for each
    /// transaction: see [`Pool::timed`].
    timed_wait: Option<Duration>,
    /// How many check-ins PostgreSQL rolled back for a deadlock, which the order of row
    /// locks should leave at none.
    deadlocks: Arc<AtomicU64>,
    /// What this copy remembers of each project for its check-ins.
    remembered: Arc<Remembered>,
    /// Where each wait for the database is timed, when the copy serves its metrics.
    waits: Option<Waits>,
    /// The last check-in times this copy has yet to write.
    last_check_ins: Arc<LastCheckIns>,
}

impl Pool {
    /// What this copy remembers of each project for its check-ins.
    pub(crate) fn remembered(&self) -> &Remembered {
        &self.remembered
    }

    /// Begins a transaction that writes, taking `turn`. Within a request, the wait for a
    /// connection and for the turn draws on its [`Budget`].
    pub(crate) async fn begin(
        &self,
        turn: Turn<'_>,
    ) -> Result<Transaction<'static, sqlx::Any>, sqlx::Error> {
        let postgres = self.postgres;
        let begun = self
            .begin_with(|timeouts| {
                if postgres {
                    postgres::beginning(turn, timeouts)
                } else {
                    Ok("BEGIN IMMEDIATE".to_owned())
                }
            })
            .await?;
        if matches!(turn, Turn::Change(_) | Turn::Install)
            && let Some(budget) = Budget::current()
        {
            budget.changing();
        }
        Ok(begun)
    }

    /// Begins a transaction that only reads, and takes no turn. On PostgreSQL it reads one
    /// moment, as check-ins commit between its statements.
    pub(crate) async fn read(&self) -> Result<Transaction<'static, sqlx::Any>, sqlx::Error> {
        let postgres = self.postgres;
        self.begin_with(|timeouts| {
            Ok(if postgres {
                postgres::reading(timeouts)
            } else {
                "BEGIN".to_owned()
            })
        })
        .await
    }

    /// Begins a transaction on a connection taken within the request's budget, with the
    /// statements `beginning` gives. On PostgreSQL they are given what bounds each lock
    /// wait and statement by what is left of the budget once the connection is taken, to
    /// set in the round trip that begins the transaction, so the wait for its turn is
    /// bounded too.
    ///
    /// No connection is pinged before it is lent, so one found broken as the transaction
    /// begins, with nothing written, is put aside, as its pool pings it as it comes back,
    /// and the transaction begun on another. Once the database has ended every session, as
    /// when it restarts, each idle connection is broken, so it tries no more often than
    /// the pool has connections, and once more.
    async fn begin_with(
        &self,
        beginning: impl Fn(Option<String>) -> Result<String, String>,
    ) -> Result<Transaction<'static, sqlx::Any>, sqlx::Error> {
        let _timed = self
            .waits
            .as_ref()
            .map(|waits| waits.requests.start_timer());
        let mut tries = self.serving_tries();
        loop {
            let connection = self.take().await?;
            let timeouts = Budget::current().map(|budget| budget.postgres_timeouts());
            let statement = beginning(timeouts).map_err(sqlx::Error::Protocol)?;
            let statement = sqlx::SqlSafeStr::into_sql_str(sqlx::AssertSqlSafe(statement));
            let begun = Transaction::begin(
                MaybePoolConnection::PoolConnection(connection),
                Some(statement),
            )
            .await;
            match begun {
                Err(error) if tries > 0 && is_broken(&error) => tries -= 1,
                begun => {
                    return begun.inspect_err(|error| {
                        ran_out(error);
                    });
                }
            }
        }
    }

    /// A connection for a few statements that only read, outside a transaction, where one
    /// round trip more for a transaction would cost every request: a caller's
    /// authentication, or what a change checks before it begins, or `ANALYZE`. Nothing
    /// writes on it: on PostgreSQL a serving connection is read-only outside a transaction
    /// begun READ WRITE, so a write fails, and the tests' check of turns fails one on
    /// SQLite's too. Within a request, the wait for it draws on its [`Budget`], and its
    /// first ends at half of it.
    pub(crate) async fn reading(&self) -> Result<PoolConnection<sqlx::Any>, sqlx::Error> {
        let _timed = self
            .waits
            .as_ref()
            .map(|waits| waits.requests.start_timer());
        self.take().await
    }

    /// How often a transaction or a read may begin again on another connection, its own
    /// found broken: as often as there are connections it may take, each of which may be.
    pub(crate) fn serving_tries(&self) -> u32 {
        self.pool.options().get_max_connections() + u32::from(self.changes.is_some())
    }

    /// A serving connection, taken in the request's turn and within its [`Budget`].
    async fn take(&self) -> Result<PoolConnection<sqlx::Any>, sqlx::Error> {
        let Some(budget) = Budget::current() else {
            return self.pool.acquire().await;
        };
        let queue = budget.queue();
        let in_turn = async {
            let _pass = self.queues.pass(queue).await;
            self.pool.acquire().await
        };
        let taken = match &self.changes {
            // A change takes whichever comes first: the connection kept for changes, or
            // one of the rest in its turn.
            Some(changes) if queue == queues::Queue::Change => {
                budget::taking_serving(async {
                    tokio::select! {
                        biased;
                        kept = changes.acquire() => kept,
                        taken = in_turn => taken,
                    }
                })
                .await?
            }
            _ => budget::taking_serving(in_turn).await?,
        };
        budget.took_serving();
        Ok(taken)
    }

    /// A connection that only reads, for a caller's authentication, beside the requests'
    /// own: it waits for no change to be made, and no plugin's read. Within a request, the
    /// wait for it draws on its [`Budget`], and an operator's change goes first, or it
    /// would wait behind the authentication of a fleet's check-ins. No connection is pinged before it is lent: an
    /// authentication that fails asks [`broken`] whether its connection was, and if so runs
    /// again on another, no more often than [`Self::authentication_tries`] says.
    pub(crate) async fn authenticating(&self) -> Result<PoolConnection<sqlx::Any>, sqlx::Error> {
        let _timed = self
            .waits
            .as_ref()
            .map(|waits| waits.authentication.start_timer());
        let Some(budget) = Budget::current() else {
            return self.auth.acquire().await;
        };
        budget::bounded(async {
            let _pass = self.auth_queues.pass(budget.queue()).await;
            self.auth.acquire().await
        })
        .await
    }

    /// How often an authentication may run again on another connection, its own found
    /// broken: as often as the pool has connections, each of which may be, as when the
    /// database has restarted.
    pub(crate) fn authentication_tries(&self) -> u32 {
        self.auth.options().get_max_connections()
    }

    /// Waits for the turn of the plugin `id` among every copy, on a connection of the pool
    /// for plugins' turns, which it holds until it is dropped. The wait for the connection
    /// and in PostgreSQL's own queue for the turn, so calls of one plugin take it in the
    /// order they asked, draw on the request's [`Budget`]; `lock_timeout` bounds the
    /// latter. `None` on SQLite, where the copy's own turn is the only one.
    pub(crate) async fn plugin_turn(&self, id: i64) -> Result<Option<PluginTurn>, sqlx::Error> {
        let Some(turns) = &self.turns else {
            return Ok(None);
        };
        let _timed = self
            .waits
            .as_ref()
            .map(|waits| waits.plugin_turns.start_timer());
        let mut connection = budget::bounded(turns.acquire()).await?;
        let budget = Budget::current();
        let milliseconds = budget.as_ref().map_or(0, |budget| {
            let left = budget.left();
            (left.as_millis() + u128::from(!left.subsec_nanos().is_multiple_of(1_000_000))).max(1)
        });
        let key = postgres::plugin_key(id);
        // Numbers alone, so nothing else reaches the statement.
        let taking = format!(
            "SET lock_timeout = {milliseconds}; SELECT pg_advisory_lock({}, {key})",
            postgres::PLUGINS
        );
        let started = tokio::time::Instant::now();
        let taken = sqlx::raw_sql(sqlx::AssertSqlSafe(taking))
            .execute(&mut *connection)
            .await;
        if let Some(budget) = &budget {
            budget.spend(started.elapsed());
        }
        match taken {
            Ok(_) => Ok(Some(PluginTurn {
                connection: Some(connection),
                key,
            })),
            Err(error) => {
                ran_out(&error);
                Err(error)
            }
        }
    }

    /// Begins a transaction that applies what a copy is configured with. It reads first,
    /// and gives a transaction that writes only once [`Applying::take_install`] has taken
    /// the install's turn alone: a copy that agrees with the install stalls no other as it
    /// starts.
    pub(crate) async fn applying(&self) -> Result<Applying, sqlx::Error> {
        let transaction = if self.postgres {
            self.pool.begin_with(postgres::APPLYING).await?
        } else {
            self.pool.begin_with("BEGIN IMMEDIATE").await?
        };
        Ok(Applying {
            transaction,
            postgres: self.postgres,
        })
    }

    /// The pool, whose timed work waits for the database within `wait` for each
    /// transaction, `database_wait_ms`, as a request waits within it in all.
    #[must_use]
    pub fn timed_waits(mut self, wait: Duration) -> Self {
        self.timed_wait = Some(wait);
        self
    }

    /// The pool, which times each wait for the database in `waits`.
    #[must_use]
    pub(crate) fn measured(mut self, waits: Waits) -> Self {
        self.waits = Some(waits);
        self
    }

    /// Each pool's name in the metrics, how many of its connections are in use and how
    /// many it has. It takes none to say so.
    pub(crate) fn usage(&self) -> Vec<(&'static str, u32, u32)> {
        [
            ("requests", Some(&self.pool)),
            ("changes", self.changes.as_ref()),
            ("authentication", Some(&self.auth)),
            ("plugin_turns", self.turns.as_ref()),
        ]
        .into_iter()
        .filter_map(|(name, pool)| {
            let pool = pool?;
            let idle = u32::try_from(pool.num_idle()).unwrap_or(u32::MAX);
            let in_use = pool.size().saturating_sub(idle);
            Some((name, in_use, pool.options().get_max_connections()))
        })
        .collect()
    }

    /// Runs `work`, timed work, so each of its transactions waits for the database within
    /// `database_wait_ms`, if [`Self::timed_waits`] set it, and in arriving order with
    /// check-ins. A transaction that runs out fails, and the work tries again at its next
    /// tick.
    pub(crate) async fn timed<F: Future>(&self, work: F) -> F::Output {
        match self.timed_wait {
            Some(wait) => Budget::each_transaction(wait).scope(work).await,
            None => work.await,
        }
    }

    /// Whether the database is PostgreSQL's.
    pub(crate) fn is_postgres(&self) -> bool {
        self.postgres
    }

    /// What its connections are opened with, for the pools beside it that only read.
    pub(crate) fn connect_options(&self) -> AnyConnectOptions {
        self.pool.connect_options().as_ref().clone()
    }

    /// Closes its connections, waiting for those in use to come back.
    pub async fn close(&self) {
        self.pool.close().await;
        if let Some(changes) = &self.changes {
            changes.close().await;
        }
        self.auth.close().await;
        if let Some(turns) = &self.turns {
            turns.close().await;
        }
    }

    /// The pool itself, on PostgreSQL without the connection kept for changes, for a
    /// test's fixtures and checks, which the tests' check of turns
    /// leaves alone only on a connection of the test's own or under the install's turn
    /// alone. Not built into the server.
    #[cfg(any(test, feature = "fixtures"))]
    pub fn raw(&self) -> &AnyPool {
        &self.pool
    }

    /// On PostgreSQL the serving connection kept for operators' changes, for a test that
    /// holds every serving connection. Not built into the server.
    #[cfg(any(test, feature = "fixtures"))]
    pub fn kept_for_changes(&self) -> Option<&AnyPool> {
        self.changes.as_ref()
    }

    /// Holds a last check-in time as a committed check-in at `now` does, for a test of how
    /// they are written. Not built into the server.
    #[cfg(any(test, feature = "fixtures"))]
    pub fn hold_last_check_in(&self, project: &str, device: &str, now: i64) {
        self.last_check_ins.hold(project, device, now);
    }

    /// A connection of the pool's own for a unit test's fixtures, taken out of the pool,
    /// that writes outside a transaction as a serving connection does not.
    #[cfg(test)]
    pub(crate) async fn writing(&self) -> AnyConnection {
        let mut connection = self.pool.acquire().await.unwrap().detach();
        if self.postgres {
            sqlx::raw_sql("SET default_transaction_read_only = off")
                .execute(&mut connection)
                .await
                .unwrap();
        }
        connection
    }

    /// The last check-in times this copy has yet to write.
    pub(crate) fn last_check_ins(&self) -> &LastCheckIns {
        &self.last_check_ins
    }

    /// Counts a check-in rolled back for a deadlock, to be tried again.
    pub(crate) fn deadlocked(&self) {
        self.deadlocks.fetch_add(1, Ordering::Relaxed);
    }

    /// How many check-ins on this pool were rolled back for a deadlock. Not built into the
    /// server.
    #[cfg(any(test, feature = "fixtures"))]
    pub fn deadlocks(&self) -> u64 {
        self.deadlocks.load(Ordering::Relaxed)
    }
}

impl fmt::Debug for Pool {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(if self.postgres {
            "Pool(PostgreSQL)"
        } else {
            "Pool(SQLite)"
        })
    }
}

/// The turn of one plugin among every copy, on a connection of its own. [`Self::end`]
/// unlocks the turn and resets `lock_timeout`, and only then does the connection go back
/// to the pool. One dropped before it has, as when its call is cancelled, closes its
/// connection, which PostgreSQL frees the turn with: so no connection goes back to the pool
/// holding a plugin's turn.
pub(crate) struct PluginTurn {
    connection: Option<PoolConnection<sqlx::Any>>,
    key: i32,
}

impl PluginTurn {
    /// Unlocks the turn, then gives the connection back to the pool, or closes it should
    /// it not unlock.
    pub(crate) async fn end(mut self) {
        let freeing = format!(
            "SELECT pg_advisory_unlock({}, {}); RESET lock_timeout",
            postgres::PLUGINS,
            self.key
        );
        let Some(connection) = self.connection.as_mut() else {
            return;
        };
        // The connection stays in `self` while it unlocks, so an end cancelled meanwhile
        // closes it.
        let freed = sqlx::raw_sql(sqlx::AssertSqlSafe(freeing))
            .execute(&mut **connection)
            .await;
        let Some(connection) = self.connection.take() else {
            return;
        };
        if freed.is_err() {
            let _ = connection.detach().close().await;
        }
    }
}

impl Drop for PluginTurn {
    fn drop(&mut self) {
        if let Some(connection) = self.connection.take() {
            // Out of the pool, and closed as it is dropped.
            drop(connection.detach());
        }
    }
}

/// A transaction of [`Pool::applying`]: it only reads until it takes the install's turn.
pub(crate) struct Applying {
    transaction: Transaction<'static, sqlx::Any>,
    postgres: bool,
}

impl Applying {
    /// What it reads to see whether the copy has anything to apply. The transaction is
    /// begun READ WRITE, as PostgreSQL makes none writable once it has read, so only this
    /// type and the tests' check of turns keep it to reading until [`Self::take_install`].
    pub(crate) fn reading(&mut self) -> &mut AnyConnection {
        &mut self.transaction
    }

    /// Takes the install's turn alone, and gives the transaction to write in. What the copy
    /// compared before is read again in it, as another copy may have applied it meanwhile.
    pub(crate) async fn take_install(
        mut self,
    ) -> Result<Transaction<'static, sqlx::Any>, sqlx::Error> {
        if self.postgres {
            postgres::take_install(&mut *self.transaction).await?;
        }
        Ok(self.transaction)
    }
}

/// What a transaction that writes is for, which says the turn it takes on PostgreSQL. See
/// "Turns by project" in the server design's decision on turns by project.
///
/// Two levels of turn, each taken shared or alone, for the transaction: the install's,
/// and a project's. Check-ins of one project share their project's turn, so they run at
/// once on every copy, and wait only for a change of their project, which takes it alone.
/// Every transaction that writes takes the install's turn, shared but for a change to the
/// install. They are taken in that order, then rows, so none waits in a circle.
///
/// On SQLite there is one writer, so a transaction that writes takes the write lock as it
/// begins, whatever it is for, and that is the turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Turn<'a> {
    /// A change to the install: projects, plugins, publishers, system admin keys and
    /// signers. The install's turn alone.
    Install,
    /// A change in the project: the operator's, the web UI's, MCP's or a plugin's call, a
    /// step of a freeze, an import. The install's turn shared and the project's alone.
    Change(&'a str),
    /// What runs beside the project's check-ins and waits only for a change of it: a
    /// check-in's storing of a signed set, a batch of last check-in times, a sign-in's for
    /// the project whose access and teams it syncs, and a webhook delivery's record. Both
    /// turns shared: what these do to each other row locks keep right.
    Shared(&'a str),
    /// A check-in's transaction that applies its report or decides its set, for the project
    /// and the device: as `Shared`, and then the device's turn alone, so a device's
    /// check-ins run one at a time on every copy. A turn and not a lock of the device's row,
    /// which PostgreSQL writes to: a check-in that changes nothing writes nothing.
    CheckIn(&'a str, &'a str),
    /// Work kept right by a lock or a row of its own, beside check-ins: timed work under
    /// the owner's lock, a plugin's row and storage, sessions and sign-ins. The install's
    /// turn shared.
    Work,
}

/// Whether `connection` is to PostgreSQL, whose SQL differs from SQLite's in places.
pub(crate) fn is_postgres(connection: &AnyConnection) -> bool {
    connection.backend_name() == "PostgreSQL"
}

/// The clause that locks the rows a `SELECT` reads until its transaction ends, as an
/// `UPDATE` of a column that is not a key would, on PostgreSQL. On SQLite the one writer
/// already keeps them.
pub(crate) fn for_no_key_update(connection: &AnyConnection) -> &'static str {
    if is_postgres(connection) {
        " FOR NO KEY UPDATE"
    } else {
        ""
    }
}

/// Whether a failure is PostgreSQL rolling back one of two transactions that waited for
/// each other.
pub(crate) fn is_deadlock(error: &sqlx::Error) -> bool {
    error
        .as_database_error()
        .and_then(|error| error.code())
        .is_some_and(|code| code == "40P01")
}

/// Whether `connection`, on which a statement failed, is broken, as one whose session
/// PostgreSQL ended is: then it is closed, not given back to its pool. It is pinged, which
/// only a failure costs.
pub(crate) async fn broken(mut connection: PoolConnection<sqlx::Any>) -> bool {
    if connection.ping().await.is_ok() {
        return false;
    }
    let _ = connection.detach().close().await;
    true
}

/// Whether a failure is of a connection that was broken before it was used: it ended, or
/// PostgreSQL ended its session.
pub(crate) fn is_broken(error: &sqlx::Error) -> bool {
    match error {
        sqlx::Error::Io(_) => true,
        sqlx::Error::Database(error) => error
            .code()
            .is_some_and(|code| code.starts_with("08") || code.starts_with("57P0")),
        _ => false,
    }
}

/// Whether a failure is PostgreSQL giving up on a lock or a statement that ran out of time:
/// `lock_timeout` or `statement_timeout`.
pub(crate) fn is_out_of_time(error: &sqlx::Error) -> bool {
    error
        .as_database_error()
        .and_then(|error| error.code())
        .is_some_and(|code| code == "55P03" || code == "57014")
}

/// The condition that holds `group_name` of the view `group_members` to the names in the
/// JSON list bound as `parameter`, such as `$2`. PostgreSQL works out every group's
/// members and then picks those of a subquery, but looks only at the groups of an array.
pub(crate) fn of_groups(connection: &AnyConnection, parameter: &str) -> String {
    in_list(connection, "group_name", parameter)
}

/// The condition that holds `column` to the texts in the JSON list bound as `parameter`,
/// given to PostgreSQL as an array, as [`of_groups`] does.
pub(crate) fn in_list(connection: &AnyConnection, column: &str, parameter: &str) -> String {
    let names = format!("(SELECT value FROM json_each({parameter}))");
    if is_postgres(connection) {
        format!("{column} = ANY(ARRAY{names})")
    } else {
        format!("{column} IN {names}")
    }
}

/// Creates a SQLite file that is not there, and applies every migration the database
/// lacks. A SQLite file then keeps a write-ahead log. On PostgreSQL it refuses to change
/// the schema under a running server.
pub async fn migrate(location: impl Into<Location>) -> Result<(), String> {
    match location.into() {
        Location::Sqlite(path) => {
            migrate_sqlite(&path).await?;
            log_ahead(&path).await
        }
        Location::Postgres(url) => postgres::migrate(&url).await,
    }
}

async fn migrate_sqlite(path: &Path) -> Result<(), String> {
    let failed = |error: &dyn fmt::Display| {
        format!("cannot migrate the database {}: {error}", path.display())
    };
    let options = sqlite_options(path)
        .create_if_missing(true)
        .foreign_keys(true);
    let mut connection = SqliteConnection::connect_with(&options)
        .await
        .map_err(|error| format!("cannot open the database {}: {error}", path.display()))?;
    // The files are read when this is built, so a new one needs a build of this crate.
    sqlx::migrate!()
        .run(&mut connection)
        .await
        .map_err(|error| failed(&error))?;
    connection.close().await.map_err(|error| failed(&error))
}

/// Sees whether the SQLite database at `path` is there and can be read, on one connection
/// of its own that only reads and stays open, so that looking again opens no file.
pub(crate) struct Reader {
    path: PathBuf,
    connection: Option<SqliteConnection>,
}

impl Reader {
    pub(crate) fn new(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
            connection: None,
        }
    }

    /// Reads it now.
    pub(crate) async fn read(&mut self) -> Result<(), String> {
        let path = self.path.clone();
        // An open file can be read after its name is gone. Off the thread that serves, as a
        // disk that hangs would hold it.
        tokio::task::spawn_blocking(move || std::fs::metadata(path))
            .await
            .map_err(|error| error.to_string())?
            .map_err(|error| format!("{}: {error}", self.path.display()))?;
        if self.connection.is_none() {
            let options = sqlite_options(&self.path).read_only(true);
            let opened = SqliteConnection::connect_with(&options).await;
            self.connection = Some(opened.map_err(reason)?);
        }
        if let Some(connection) = &mut self.connection {
            sqlx::query("SELECT count(*) FROM sqlite_schema")
                .execute(connection)
                .await
                .map_err(reason)?;
        }
        Ok(())
    }
}

/// Makes SQLite keep the changes to the database at `path` in a write-ahead log, which the
/// file then says itself. Without one, a change waits for every read to end, so a count
/// would hold up check-ins.
async fn log_ahead(path: &Path) -> Result<(), String> {
    let failed = |why: &str| {
        format!(
            "cannot keep a write-ahead log beside the database {}: {why}",
            path.display()
        )
    };
    let mut connection = SqliteConnection::connect_with(&sqlite_options(path))
        .await
        .map_err(|error| failed(&reason(error)))?;
    let mode: String = sqlx::query_scalar("PRAGMA journal_mode = WAL")
        .fetch_one(&mut connection)
        .await
        .map_err(|error| failed(&reason(error)))?;
    connection
        .close()
        .await
        .map_err(|error| failed(&reason(error)))?;
    // SQLite answers the mode it kept when the file system cannot hold the log.
    if mode != "wal" {
        return Err(failed("SQLite cannot use one on this file system"));
    }
    Ok(())
}

/// Takes the lock on the file next to the database at `path` (its name with `.lock`
/// added), so a second copy of the server on the same data is refused. The lock lasts
/// as long as the returned file is open, and the operating system releases it when the
/// process ends, however it ends.
pub fn lock(path: &Path) -> Result<File, String> {
    let lock_path = beside(path, ".lock");
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .map_err(|error| format!("cannot open the lock file {}: {error}", lock_path.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(format!(
            "another iof-server is using {}: {} is locked",
            path.display(),
            lock_path.display()
        )),
        Err(TryLockError::Error(error)) => {
            Err(format!("cannot lock {}: {error}", lock_path.display()))
        }
    }
}

/// Writes a consistent copy of the database to `target`, a SQLite file whichever the
/// database is. It needs no lock, so it runs while the server serves. It refuses a
/// `target` that already holds data, and does not create a database that is not there.
pub async fn backup(location: impl Into<Location>, target: &Path) -> Result<(), String> {
    let location = location.into();
    let failed = |error: &dyn fmt::Display| {
        format!("cannot back up {location} to {}: {error}", target.display())
    };
    let path = match &location {
        Location::Sqlite(path) => path,
        Location::Postgres(url) => {
            return copy::backup(url, target).await.map_err(|e| failed(&e));
        }
    };
    let target_text = target
        .to_str()
        .ok_or_else(|| failed(&"the path is not UTF-8"))?;
    let options = sqlite_options(path).read_only(true);
    let mut connection = SqliteConnection::connect_with(&options)
        .await
        .map_err(|error| format!("cannot open the database {}: {error}", path.display()))?;
    sqlx::query("VACUUM INTO ?")
        .bind(target_text)
        .execute(&mut connection)
        .await
        .map_err(|error| failed(&error))?;
    connection.close().await.map_err(|error| failed(&error))
}

/// Puts the backup at `backup` in place of the database at `path`. The caller holds the
/// lock, so no server is using the database.
///
/// The backup is copied beside the database, with what a log beside it holds, so a copy of
/// a stopped server's files is restored whole. The copy is checked, and renamed over it, so the database
/// is either the old file or the whole backup. The check is on the copy, so what is checked
/// is what goes in place: it must be an SQLite file that passes `PRAGMA quick_check` and
/// holds IoF's migration record. Anything else, such as the configuration file or a
/// cut-short download, is refused and the database is untouched.
///
/// A server leaves its `-wal` file beside the database as it stops, and one stopped during
/// a migration may leave a `-journal`. SQLite would roll them into the restored file and
/// damage it, so they are first rolled into the old one. It refuses when they cannot be,
/// as when the database is damaged.
pub async fn restore(location: impl Into<Location>, backup: &Path) -> Result<(), String> {
    match location.into() {
        Location::Sqlite(path) => restore_sqlite(&path, backup).await,
        Location::Postgres(url) => copy::restore(&url, backup).await.map_err(|error| {
            format!(
                "cannot restore {} over (PostgreSQL): {error}",
                backup.display()
            )
        }),
    }
}

async fn restore_sqlite(path: &Path, backup: &Path) -> Result<(), String> {
    let failed = |error: &dyn std::fmt::Display| {
        format!(
            "cannot restore {} over {}: {error}",
            backup.display(),
            path.display()
        )
    };
    let staged = beside(path, ".restoring");
    let result = match stage(backup, &staged).await {
        Err(why) => Err(failed(&why)),
        Ok(()) => match is_iof_database(&staged).await {
            Err(reason) => Err(failed(&format_args!(
                "it is not a backup of an IoF database ({reason})"
            ))),
            Ok(()) => match roll_in(path).await {
                Err(why) => Err(why),
                Ok(()) => std::fs::rename(&staged, path).map_err(|error| failed(&error)),
            },
        },
    };
    if result.is_err() {
        let _ = std::fs::remove_file(&staged);
    }
    result
}

/// Makes `staged` the database at `backup` in one file. It holds secrets, so it has the
/// backup's permissions.
async fn stage(backup: &Path, staged: &Path) -> Result<(), String> {
    let text = |error: std::io::Error| error.to_string();
    let permissions = std::fs::metadata(backup).map_err(text)?.permissions();
    let file = File::create(staged).map_err(text)?;
    file.set_permissions(permissions).map_err(text)?;
    vacuum_into(backup, staged)
        .await
        .map_err(|why| format!("it is not a backup of an IoF database ({why})"))?;
    // On the disk before it takes the place of the old database.
    file.sync_all().map_err(text)
}

/// Copies the database at `source` to the file `target`, which holds nothing yet, with what
/// a write-ahead log beside it holds. `source` and its log are only read.
async fn vacuum_into(source: &Path, target: &Path) -> Result<(), String> {
    let text = target.to_str().ok_or("the path is not UTF-8")?;
    let [log, shared] = ["-wal", "-shm"].map(|suffix| beside(source, suffix));
    let (no_log, no_shared) = (!log.exists(), !shared.exists());
    let copied = async {
        let options = sqlite_options(source).read_only(true);
        let mut connection = SqliteConnection::connect_with(&options).await?;
        sqlx::query("VACUUM INTO ?")
            .bind(text)
            .execute(&mut connection)
            .await?;
        connection.close().await
    }
    .await;
    // A connection that only reads leaves the files it made to read by, its log empty.
    if no_log && std::fs::metadata(&log).is_ok_and(|log| log.len() == 0) {
        let _ = std::fs::remove_file(log);
    }
    if no_shared {
        let _ = std::fs::remove_file(shared);
    }
    copied.map_err(reason)
}

/// Leaves the database at `path` in one file, with what its server left beside it in it.
async fn roll_in(path: &Path) -> Result<(), String> {
    let [journal, log] = ["-journal", "-wal"].map(|suffix| beside(path, suffix));
    if !journal.exists() && !log.exists() {
        return Ok(());
    }
    let rolled = async {
        let options = sqlite_options(path);
        let mut connection = SqliteConnection::connect_with(&options)
            .await
            .map_err(reason)?;
        // Taking the write lock rolls back a journal, and fails while a program writes.
        sqlx::raw_sql("BEGIN IMMEDIATE; ROLLBACK")
            .execute(&mut connection)
            .await
            .map_err(reason)?;
        // The last connection to close writes the log into the file and removes it.
        connection.close().await.map_err(reason)?;
        if log.exists() {
            return Err("another program has it open".to_owned());
        }
        // SQLite leaves a journal that has nothing to roll back.
        match std::fs::remove_file(&journal) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.to_string()),
            _ => Ok(()),
        }
    }
    .await;
    rolled.map_err(|why: String| {
        format!(
            "cannot restore over {}: what its server left beside it cannot be rolled into it \
             ({why}). Move it and the files whose names start with its own elsewhere, then \
             restore",
            path.display()
        )
    })
}

/// Whether the file at `path` is a whole SQLite database whose migration record holds
/// IoF's first migration, with the same checksum.
/// The reason it is not is a phrase for the operator.
async fn is_iof_database(path: &Path) -> Result<(), String> {
    let reason = |error: sqlx::Error| match error.as_database_error() {
        Some(error) => error.message().to_owned(),
        None => error.to_string(),
    };
    let options = sqlite_options(path).read_only(true);
    let mut connection = SqliteConnection::connect_with(&options)
        .await
        .map_err(reason)?;
    let checked: Result<(), String> = async {
        let problems: Vec<String> = sqlx::query_scalar("PRAGMA quick_check")
            .fetch_all(&mut connection)
            .await
            .map_err(reason)?;
        if problems != ["ok"] {
            return Err(problems.join("; "));
        }
        let table: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM sqlite_schema WHERE type = 'table' AND name = '_sqlx_migrations'",
        )
        .fetch_one(&mut connection)
        .await
        .map_err(reason)?;
        let no_migrations = || "it has no IoF migrations".to_owned();
        if table == 0 {
            return Err(no_migrations());
        }
        // Any program built with sqlx has this table, so the record must hold IoF's
        // first migration, with the checksum of IoF's own file.
        let first = sqlx::migrate!()
            .iter()
            .next()
            .expect("IoF has at least one migration");
        let checksum: Option<Vec<u8>> =
            sqlx::query_scalar("SELECT checksum FROM _sqlx_migrations WHERE version = ?")
                .bind(first.version)
                .fetch_optional(&mut connection)
                .await
                .map_err(reason)?;
        if checksum.as_deref() != Some(&*first.checksum) {
            return Err(no_migrations());
        }
        Ok(())
    }
    .await;
    let _ = connection.close().await;
    checked
}

/// The path of the file beside the database at `path`: its name with `suffix` added.
fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A copy that stops answering in a transaction does not hold its turn for good.
    #[tokio::test]
    async fn postgresql_ends_a_transaction_that_does_nothing_and_the_next_gets_its_turn() {
        // The tests that need a PostgreSQL run when this is set. Nothing is written, so
        // the server's own database serves.
        let Ok(server) = std::env::var("IOF_TEST_POSTGRES") else {
            return;
        };
        let location = Location::Postgres(format!("{}/postgres", server.trim_end_matches('/')));
        let idle = Some(Duration::from_millis(500));
        let hung = serving_pool(location.clone(), idle, FEWEST_CONNECTIONS)
            .await
            .unwrap();
        let held = hung.begin(Turn::Install).await.unwrap();

        let next = pool(&location).await.unwrap();
        let next = tokio::time::timeout(Duration::from_secs(60), next.begin(Turn::Install));

        next.await.unwrap().unwrap();
        drop(held);
    }

    /// A copy whose database cannot give it every connection it holds does not start, and
    /// says how many a copy needs.
    #[tokio::test]
    async fn postgresql_a_copy_that_cannot_open_its_connections_refuses_to_start() {
        let Ok(server) = std::env::var("IOF_TEST_POSTGRES") else {
            return;
        };
        let server = server.trim_end_matches('/');
        drivers();
        let mut admin = AnyConnection::connect(&format!("{server}/postgres"))
            .await
            .unwrap();
        let role = format!("iof_limited_{}", std::process::id());
        let creating = format!(
            "DROP ROLE IF EXISTS {role}; \
             CREATE ROLE {role} LOGIN PASSWORD 'iof' CONNECTION LIMIT 6"
        );
        sqlx::raw_sql(sqlx::AssertSqlSafe(creating))
            .execute(&mut admin)
            .await
            .unwrap();
        let address = server.rsplit('@').next().unwrap();
        let location = Location::Postgres(format!("postgres://{role}:iof@{address}/postgres"));

        let refused = serving_pool(location.clone(), None, 3).await.err().unwrap();
        let fits = serving_pool(location, None, 2).await;

        assert!(
            refused.contains("3 × [postgres] connections + 6 connections, here 15"),
            "{refused}"
        );
        // 2 for requests, one of them kept for changes, 2 for authentication and 2 for
        // plugins' turns.
        fits.unwrap().close().await;
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!("DROP ROLE {role}")))
            .execute(&mut admin)
            .await
            .unwrap();
    }

    /// Calls of one plugin on every copy take its turn in the order they asked, as they
    /// wait in PostgreSQL's own queue for it.
    #[tokio::test]
    async fn postgresql_calls_of_one_plugin_take_its_turn_in_the_order_they_asked() {
        let Ok(server) = std::env::var("IOF_TEST_POSTGRES") else {
            return;
        };
        let location = Location::Postgres(format!("{}/postgres", server.trim_end_matches('/')));
        // Two copies, a plugin's ID of this test's own.
        let copies = [
            pool(&location).await.unwrap(),
            pool(&location).await.unwrap(),
        ];
        let plugin = 553_000 + i64::from(std::process::id() % 1_000);
        let waiting = |count: i64| {
            let copy = copies[0].clone();
            async move {
                for _ in 0..6_000 {
                    let waiters: i64 = sqlx::query_scalar(
                        "SELECT count(*) FROM pg_locks WHERE locktype = 'advisory' \
                         AND classid = $1 AND objid = $2 AND NOT granted",
                    )
                    .bind(i64::from(postgres::PLUGINS))
                    .bind(plugin)
                    .fetch_one(&mut *copy.raw().acquire().await.unwrap())
                    .await
                    .unwrap();
                    if waiters == count {
                        return;
                    }
                    // pause: PostgreSQL tells nobody when its locks change.
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                panic!("the calls did not wait for the turn");
            }
        };
        let first = copies[0].plugin_turn(plugin).await.unwrap().unwrap();
        let (order, mut taken) = tokio::sync::mpsc::unbounded_channel();
        let mut calls = Vec::new();
        for call in 0..3_i64 {
            let (copy, order) = (copies[usize::from(call % 2 == 0)].clone(), order.clone());
            calls.push(tokio::spawn(async move {
                let turn = copy.plugin_turn(plugin).await.unwrap().unwrap();
                order.send(call).unwrap();
                // pause: how long the turn is held, in which another would show.
                tokio::time::sleep(Duration::from_millis(20)).await;
                turn.end().await;
            }));
            waiting(call + 1).await;
        }

        first.end().await;
        for call in calls {
            call.await.unwrap();
        }

        let mut asked = Vec::new();
        while let Ok(call) = taken.try_recv() {
            asked.push(call);
        }
        assert_eq!(asked, [0, 1, 2]);
    }

    /// Timed work waits for a connection no longer than `database_wait_ms` for each
    /// transaction, and gives up to try again at its next tick.
    #[tokio::test]
    async fn timed_work_waits_out_its_wait_for_each_transaction() {
        let dir = tempfile::tempdir().unwrap();
        let location = Location::Sqlite(dir.path().join("iof.db"));
        migrate(&location).await.unwrap();
        let pool = pool(&location)
            .await
            .unwrap()
            .timed_waits(Duration::from_millis(200));
        let held = pool.raw().acquire().await.unwrap();

        let begun =
            tokio::time::timeout(Duration::from_secs(5), pool.timed(pool.begin(Turn::Work)))
                .await
                .expect("timed work waited past its wait");

        assert!(matches!(begun, Err(sqlx::Error::PoolTimedOut)), "{begun:?}");
        drop(held);
        let begun = pool.timed(pool.begin(Turn::Work)).await.unwrap();
        begun.commit().await.unwrap();
    }

    /// An operator's change authenticates before the check-ins that wait to.
    #[tokio::test]
    async fn an_operators_change_authenticates_before_the_check_ins_that_wait() {
        let dir = tempfile::tempdir().unwrap();
        let location = Location::Sqlite(dir.path().join("iof.db"));
        migrate(&location).await.unwrap();
        let pool = pool(&location).await.unwrap();
        let mut held = Vec::new();
        for _ in 0..pool.authentication_tries() {
            held.push(pool.authenticating().await.unwrap());
        }
        let (order, mut said) = tokio::sync::mpsc::unbounded_channel();
        let authenticate = |name: &'static str| {
            let budget = Budget::new(Duration::from_secs(20), Duration::from_secs(60));
            if name == "change" {
                budget.operator();
            }
            let (pool, order) = (pool.clone(), order.clone());
            tokio::spawn(budget.scope(async move {
                let _connection = pool.authenticating().await.unwrap();
                order.send(name).unwrap();
            }))
        };
        let mut waiting = Vec::new();
        // The first waits in the pool itself, and the rest in their queues.
        for name in ["check-in 1", "check-in 2", "check-in 3", "change"] {
            waiting.push(authenticate(name));
            // One thread runs the tests' tasks, so each reaches its wait before the next.
            tokio::task::yield_now().await;
        }

        // One connection, which each then takes in turn.
        held.pop();
        for waiting in waiting {
            waiting.await.unwrap();
        }

        let mut served = Vec::new();
        while let Ok(name) = said.try_recv() {
            served.push(name);
        }
        assert_eq!(served, ["check-in 1", "change", "check-in 2", "check-in 3"]);
    }

    /// How many sessions hold the turn of the plugin `plugin`, as PostgreSQL sees them.
    async fn holding(location: &Location, plugin: i64) -> i64 {
        let mut connection = open(location.clone()).await.unwrap();
        sqlx::query_scalar(
            "SELECT count(*) FROM pg_locks WHERE locktype = 'advisory' \
             AND classid = $1 AND objid = $2 AND granted",
        )
        .bind(i64::from(postgres::PLUGINS))
        .bind(plugin)
        .fetch_one(&mut connection)
        .await
        .unwrap()
    }

    /// A plugin's turn is unlocked before its connection goes back to the pool, so once
    /// the call has ended nobody holds it, and the connection is there for the next call.
    #[tokio::test]
    async fn postgresql_a_plugin_turn_is_unlocked_as_the_call_ends() {
        let Ok(server) = std::env::var("IOF_TEST_POSTGRES") else {
            return;
        };
        let location = Location::Postgres(format!("{}/postgres", server.trim_end_matches('/')));
        let copy = pool(&location).await.unwrap();
        let plugin = 554_000 + i64::from(std::process::id() % 1_000);
        let turn = copy.plugin_turn(plugin).await.unwrap().unwrap();
        assert_eq!(holding(&location, plugin).await, 1);

        turn.end().await;

        assert_eq!(holding(&location, plugin).await, 0);
        let turns = copy.turns.as_ref().unwrap();
        assert_eq!(turns.num_idle(), usize::try_from(turns.size()).unwrap());
    }

    /// A call cancelled while it holds a plugin's turn closes its connection, so no
    /// connection goes back to the pool holding the turn.
    #[tokio::test]
    async fn postgresql_a_cancelled_call_closes_the_connection_of_its_plugin_turn() {
        let Ok(server) = std::env::var("IOF_TEST_POSTGRES") else {
            return;
        };
        let location = Location::Postgres(format!("{}/postgres", server.trim_end_matches('/')));
        let copy = pool(&location).await.unwrap();
        let plugin = 555_000 + i64::from(std::process::id() % 1_000);
        let (took, taken) = tokio::sync::oneshot::channel();
        let call = {
            let copy = copy.clone();
            tokio::spawn(async move {
                let _turn = copy.plugin_turn(plugin).await.unwrap().unwrap();
                took.send(()).unwrap();
                std::future::pending::<()>().await;
            })
        };
        taken.await.unwrap();

        call.abort();
        let _ = call.await;

        for _ in 0..500 {
            if holding(&location, plugin).await == 0 {
                return;
            }
            // pause: PostgreSQL tells nobody when its locks change.
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("a connection of the pool still holds the plugin's turn");
    }

    /// A connection between transactions holds no turn, so a copy idle between requests
    /// stops no other.
    #[tokio::test]
    async fn postgresql_a_turn_ends_with_its_transaction() {
        let Ok(server) = std::env::var("IOF_TEST_POSTGRES") else {
            return;
        };
        let location = Location::Postgres(format!("{}/postgres", server.trim_end_matches('/')));
        let one = pool(&location).await.unwrap();
        let two = pool(&location).await.unwrap();
        let first = one.begin(Turn::Change("p")).await.unwrap();
        first.commit().await.unwrap();
        let _idle = one.reading().await.unwrap();

        let next = tokio::time::timeout(Duration::from_secs(5), two.begin(Turn::Install));

        next.await.unwrap().unwrap();
    }
}
