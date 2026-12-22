//! Where the server keeps all of its state, a SQLite file or a PostgreSQL database, and
//! its migrations. Both are read and written with the same queries.
//!
//! Migrations only go forward: a released file in `migrations/` or `migrations-postgres/`
//! is never edited, and a change to the schema is a new file in each.

mod budget;
mod collation;
mod copy;
pub(crate) mod postgres;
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

pub use budget::Budget;
pub(crate) use budget::{Uncommitted, commit, ran_out};
pub use copy::move_to_postgres;

/// The keys of the advisory locks of turns on PostgreSQL, and what a serving connection
/// calls its session, from which the tests' check of turns is written.
pub mod locks {
    pub use super::postgres::{APPLICATION, INSTALL, LOCKS, PLUGINS, PROJECTS};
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

/// Opens the database for serving: one connection, which the requests of a copy take in
/// turn but for the long reads, which `Snapshots` does, and those of plugins' calls,
/// `short_reads`.
///
/// SQLite has one writer at a time, so a second connection would only wait for the first
/// or fail as busy. On PostgreSQL each transaction takes its turn as it begins: see
/// [`Turn`].
pub async fn pool(location: impl Into<Location>) -> Result<Pool, String> {
    serving_pool(location.into(), None).await
}

/// As `pool`. `idle` is how long PostgreSQL leaves a transaction with nothing to do before
/// it ends its connection, so a copy that stopped answering in one frees its turns. The
/// server calls nothing outside while it is in a transaction.
pub(crate) async fn serving_pool(
    location: Location,
    idle: Option<Duration>,
) -> Result<Pool, String> {
    drivers();
    let url = location.url(true)?;
    let failed =
        |error: sqlx::Error| format!("cannot open the database {location}: {}", reason(error));
    let options = AnyConnectOptions::from_str(&url).map_err(failed)?;
    let pool = AnyPoolOptions::new().max_connections(1);
    let postgres = matches!(location, Location::Postgres(_));
    let pool = if postgres {
        postgres::serving(pool, idle)
    } else {
        pool
    };
    let pool = pool.connect_with(options).await.map_err(failed)?;
    Ok(Pool {
        pool,
        postgres,
        deadlocks: Arc::default(),
    })
}

/// The database a copy serves from. It gives no connection that writes but in a
/// transaction that has taken its turn, so a path cannot write without one by forgetting
/// it: [`Pool::begin`] names the turn, [`Pool::read`] and [`Pool::reading`] only read, which
/// PostgreSQL enforces, and [`Pool::applying`] writes only once it has taken the install's
/// turn, which its type enforces.
#[derive(Clone)]
pub struct Pool {
    pool: AnyPool,
    postgres: bool,
    /// How many check-ins PostgreSQL rolled back for a deadlock, which the order of row
    /// locks should leave at none.
    deadlocks: Arc<AtomicU64>,
}

impl Pool {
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
    async fn begin_with(
        &self,
        beginning: impl FnOnce(Option<String>) -> Result<String, String>,
    ) -> Result<Transaction<'static, sqlx::Any>, sqlx::Error> {
        let connection = self.reading().await?;
        let timeouts = Budget::current().map(|budget| budget.postgres_timeouts());
        let beginning = beginning(timeouts).map_err(sqlx::Error::Protocol)?;
        let statement = sqlx::SqlSafeStr::into_sql_str(sqlx::AssertSqlSafe(beginning));
        Transaction::begin(
            MaybePoolConnection::PoolConnection(connection),
            Some(statement),
        )
        .await
        .inspect_err(|error| {
            ran_out(error);
        })
    }

    /// A connection for a few statements that only read, outside a transaction, where one
    /// round trip more for a transaction would cost every request: a caller's
    /// authentication, or what a change checks before it begins, or `ANALYZE`. Nothing
    /// writes on it: on PostgreSQL a serving connection is read-only outside a transaction
    /// begun READ WRITE, so a write fails, and the tests' check of turns fails one on
    /// SQLite's too. Within a request, the wait for it draws on its [`Budget`].
    pub(crate) async fn reading(&self) -> Result<PoolConnection<sqlx::Any>, sqlx::Error> {
        budget::bounded(self.pool.acquire()).await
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
    }

    /// The pool itself, for a test's fixtures and checks, which the tests' check of turns
    /// leaves alone only on a connection of the test's own or under the install's turn
    /// alone. Not built into the server.
    #[cfg(any(test, feature = "fixtures"))]
    pub fn raw(&self) -> &AnyPool {
        &self.pool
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
    /// check-in's transaction, a sign-in's for the project whose access and teams it syncs,
    /// and a webhook delivery's record. Both turns shared: what these do to each other row
    /// locks keep right.
    Shared(&'a str),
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
        let hung = serving_pool(location.clone(), idle).await.unwrap();
        let held = hung.begin(Turn::Install).await.unwrap();

        let next = pool(&location).await.unwrap();
        let next = tokio::time::timeout(Duration::from_secs(60), next.begin(Turn::Install));

        next.await.unwrap().unwrap();
        drop(held);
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
