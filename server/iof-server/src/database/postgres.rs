//! What only PostgreSQL needs: the advisory locks that keep the copies of the server from
//! doing one thing twice, and the migrations. See "Several copies" in the server design,
//! and its decision on turns by project.
//!
//! Advisory locks belong to a database and a session, or to a transaction. PostgreSQL frees
//! a session's locks when its connection ends, so a copy that stops gives up what it had,
//! and a transaction's at its end, so a connection between requests holds no turn.

use std::io::ErrorKind;
use std::time::Duration;

use sha2::{Digest, Sha256};
use sqlx::any::AnyPoolOptions;
use sqlx::postgres::PgConnection;
use sqlx::{AnyConnection, Connection};

use super::reason;

/// The first key of each of IoF's advisory locks, apart from the plugins' and the projects'.
/// The tests' check of turns is written from these keys.
pub const LOCKS: i32 = 0x494f46;
/// The first key of the lock of one plugin's turn, whose second is the plugin's ID.
pub const PLUGINS: i32 = 0x494f47;
/// The first key of a project's turn, whose second is `hashtext` of the project's name.
pub const PROJECTS: i32 = 0x494f48;
/// The first key of a device's turn, whose second is [`device_key`].
pub const DEVICES: i32 = 0x494f49;

/// The install's turn: taken alone by a change to the install, and shared by every other
/// transaction that writes. Taken for a transaction, so its end frees it.
pub const INSTALL: i32 = 1;
/// Held by the one copy that does the timed work: webhook deliveries and plugins.
pub(crate) const OWNER: i32 = 2;
/// Held, shared, by every serving copy, and alone by whatever must find none.
pub(crate) const SERVING: i32 = 3;
/// Held while a copy joins, so that copies join one at a time.
pub(crate) const JOINING: i32 = 4;

/// What a serving connection's session is called, which the tests' check that every write
/// takes its turn looks for.
pub const APPLICATION: &str = "iof-server";

/// Keeps PostgreSQL from compiling a connection's queries. It takes the view of each
/// group's members for far more work than it is, and spent longer compiling each read of it
/// than reading.
pub(super) async fn without_jit(connection: &mut AnyConnection) -> Result<(), sqlx::Error> {
    sqlx::raw_sql("SET jit = off")
        .execute(connection)
        .await
        .map(drop)
}

/// Names the session of `connection` as a serving copy's, so the tests' check of turns
/// checks what it writes.
pub(crate) async fn name_serving<'c, E, DB>(connection: E) -> Result<(), sqlx::Error>
where
    E: sqlx::Executor<'c, Database = DB>,
    DB: sqlx::Database,
{
    let naming = format!("SET application_name = '{APPLICATION}'");
    sqlx::raw_sql(sqlx::AssertSqlSafe(naming))
        .execute(connection)
        .await
        .map(drop)
}

/// Sets up each connection of a serving pool. `idle` is how long PostgreSQL leaves a
/// transaction with nothing to do before it ends the connection, so a copy that stopped
/// answering in the middle of one gives up its turns. Between requests a connection holds
/// no turn, as every turn is a transaction's.
pub(super) fn serving(pool: AnyPoolOptions, idle: Option<Duration>) -> AnyPoolOptions {
    pool.after_connect(move |connection, _| {
        Box::pin(async move {
            without_jit(connection).await?;
            name_serving(&mut *connection).await?;
            // Nothing writes but in a transaction begun READ WRITE, which `beginning` and
            // `APPLYING` begin: a connection lent to read, and a transaction begun to read,
            // fail any write.
            sqlx::raw_sql("SET default_transaction_read_only = on")
                .execute(&mut *connection)
                .await?;
            if let Some(idle) = idle {
                // A number from a duration, so nothing but digits reaches the statement.
                let milliseconds = idle.as_millis().max(1);
                sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                    "SET idle_in_transaction_session_timeout = {milliseconds}"
                )))
                .execute(&mut *connection)
                .await?;
            }
            Ok(())
        })
    })
}

/// The second key of the turn of `device` of `project`. Two devices may share one: then a
/// check-in of one waits for the other's, which does no harm, as a transaction takes one.
pub fn device_key(project: &str, device: &str) -> i32 {
    let mut hash = Sha256::new();
    hash.update(project);
    hash.update([0]);
    hash.update(device);
    let digest = hash.finalize();
    i32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]])
}

/// The statements that begin a transaction and take `turn`, in one round trip, with
/// `timeouts` between the two, so they bound the wait for the turn. The project's name is
/// written in as a literal and its key computed by PostgreSQL, as the tests' check
/// computes it. A name that is not a project's, which could hold a quote, is refused.
pub(super) fn beginning(turn: super::Turn<'_>, timeouts: Option<String>) -> Result<String, String> {
    use super::Turn;
    let install = |how: &str| format!("SELECT pg_advisory_xact_lock{how}({LOCKS}, {INSTALL})");
    let project = |how: &str, name: &str| {
        if !crate::projects::valid_name(name) {
            return Err(format!("{name:?} cannot name a project"));
        }
        Ok(format!(
            "SELECT pg_advisory_xact_lock{how}({PROJECTS}, hashtext('{name}'))"
        ))
    };
    let turns = match turn {
        Turn::Install => vec![install("")],
        Turn::Change(name) => vec![install("_shared"), project("", name)?],
        Turn::Shared(name) => vec![install("_shared"), project("_shared", name)?],
        Turn::CheckIn(name, device) => vec![
            install("_shared"),
            project("_shared", name)?,
            format!(
                "SELECT pg_advisory_xact_lock({DEVICES}, {})",
                device_key(name, device)
            ),
        ],
        Turn::Work => vec![install("_shared")],
    };
    let statements = std::iter::once("BEGIN READ WRITE".to_owned())
        .chain(timeouts)
        .chain(turns);
    Ok(statements.collect::<Vec<_>>().join("; "))
}

/// The statement that begins a copy's transaction that applies what it is configured with,
/// which reads first and writes once it has taken the install's turn alone.
pub(super) const APPLYING: &str = "BEGIN READ WRITE";

/// The statements that begin a transaction that only reads, at one moment, with
/// `timeouts` after.
pub(super) fn reading(timeouts: Option<String>) -> String {
    std::iter::once("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY".to_owned())
        .chain(timeouts)
        .collect::<Vec<_>>()
        .join("; ")
}

/// Takes the install's turn alone in the transaction under way on `connection`, of either
/// driver: one that applies what a copy is configured with, or a copy's that joins, once
/// it has something to write.
pub(crate) async fn take_install<'c, E, DB>(connection: E) -> Result<(), sqlx::Error>
where
    E: sqlx::Executor<'c, Database = DB>,
    DB: sqlx::Database,
{
    let lock = format!("SELECT pg_advisory_xact_lock({LOCKS}, {INSTALL})");
    sqlx::raw_sql(sqlx::AssertSqlSafe(lock))
        .execute(connection)
        .await
        .map(drop)
}

/// How long before a connection that failed is first tried again. Each later wait is twice
/// the one before, up to `LONGEST_WAIT`.
pub(crate) const FIRST_WAIT: Duration = Duration::from_millis(250);
const LONGEST_WAIT: Duration = Duration::from_secs(30);
/// The bound on one attempt.
const ATTEMPT: Duration = Duration::from_secs(10);
/// How often a connection is tried before whatever asked for it fails.
const ATTEMPTS: u32 = 8;

/// Opens a connection, trying again while the failure can pass, as one of a database
/// that restarts or fails over does.
pub(crate) async fn connect(url: &str) -> Result<PgConnection, String> {
    connect_trying(url, FIRST_WAIT, Some(ATTEMPTS)).await
}

/// As `connect`, with the first wait given, and `attempts` of `None` to try for as long
/// as the failure can pass. Any other failure is returned at once.
pub(crate) async fn connect_trying(
    url: &str,
    first_wait: Duration,
    attempts: Option<u32>,
) -> Result<PgConnection, String> {
    let mut wait = first_wait;
    let mut attempt = 1;
    loop {
        let (why, passing) = match tokio::time::timeout(ATTEMPT, PgConnection::connect(url)).await {
            Ok(Ok(connection)) => return Ok(connection),
            Ok(Err(error)) => {
                let passing = can_pass(&error);
                (reason(error), passing)
            }
            Err(_) => ("the database did not answer".to_owned(), true),
        };
        let why = format!("cannot open the database (PostgreSQL): {why}");
        if !passing || attempts.is_some_and(|attempts| attempt >= attempts) {
            return Err(why);
        }
        eprintln!("iof-server: {why}; retrying");
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(LONGEST_WAIT);
        attempt += 1;
    }
}

/// Whether a failure is one known to pass: the database is out of reach, starting,
/// stopping or full. Any other, such as a wrong password, is not.
pub(crate) fn can_pass(error: &sqlx::Error) -> bool {
    match error {
        sqlx::Error::Io(error) => {
            matches!(
                error.kind(),
                ErrorKind::ConnectionRefused
                    | ErrorKind::ConnectionReset
                    | ErrorKind::ConnectionAborted
                    | ErrorKind::BrokenPipe
                    | ErrorKind::UnexpectedEof
                    | ErrorKind::TimedOut
                    | ErrorKind::HostUnreachable
                    | ErrorKind::NetworkUnreachable
                    | ErrorKind::NetworkDown
                    // A server that is down has removed its Unix socket.
                    | ErrorKind::NotFound
            ) || is_lookup_failure(error)
        }
        // Connection exceptions, too many connections, and a server shutting down or not
        // yet up.
        sqlx::Error::Database(error) => error.code().is_some_and(|code| {
            code.starts_with("08") || ["53300", "57P01", "57P02", "57P03"].contains(&&*code)
        }),
        _ => false,
    }
}

/// Whether the database's host name did not resolve, as the name of a stopped container or
/// of a service with nothing behind it does not. Neither the standard library nor tokio
/// gives this a kind of its own, so it is told by their messages.
fn is_lookup_failure(error: &std::io::Error) -> bool {
    let message = error.to_string();
    message.starts_with("failed to lookup address information")
        // A lookup that succeeded with no address.
        || message == "could not resolve to any address"
}

/// Waits for the lock `key` and takes it, alone.
pub(crate) async fn lock(connection: &mut PgConnection, key: i32) -> Result<(), String> {
    sqlx::query("SELECT pg_advisory_lock($1, $2)")
        .bind(LOCKS)
        .bind(key)
        .execute(connection)
        .await
        .map(drop)
        .map_err(|error| format!("cannot lock the database: {}", reason(error)))
}

/// Takes the lock `key` alone, if nobody holds it.
pub(crate) async fn try_lock(connection: &mut PgConnection, key: i32) -> Result<bool, String> {
    sqlx::query_scalar("SELECT pg_try_advisory_lock($1, $2)")
        .bind(LOCKS)
        .bind(key)
        .fetch_one(connection)
        .await
        .map_err(|error| format!("cannot lock the database: {}", reason(error)))
}

pub(crate) async fn unlock(connection: &mut PgConnection, key: i32) -> Result<(), String> {
    sqlx::query("SELECT pg_advisory_unlock($1, $2)")
        .bind(LOCKS)
        .bind(key)
        .execute(connection)
        .await
        .map(drop)
        .map_err(|error| format!("cannot unlock the database: {}", reason(error)))
}

/// The second key of the turn of the plugin `id`. It is 32 bits wide, which IDs count up to
/// long before.
pub(super) fn plugin_key(id: i64) -> i32 {
    i32::try_from(id % i64::from(i32::MAX)).unwrap_or_default()
}

/// The pool of the connections that hold plugins' turns: `connections` of them, so a copy
/// runs calls for at most that many plugins at once.
pub(super) fn turns(connections: u32) -> AnyPoolOptions {
    AnyPoolOptions::new()
        .max_connections(connections)
        .min_connections(connections)
        .test_before_acquire(false)
        .after_connect(|connection, _| Box::pin(async move { without_jit(connection).await }))
}

/// Applies the migrations the database lacks. Changing the schema under a server that is
/// serving would break it, so that is refused: the copies are stopped to upgrade.
pub(super) async fn migrate(url: &str) -> Result<(), String> {
    let mut connection = connect(url).await?;
    lock(&mut connection, JOINING).await?;
    apply_migrations(&mut connection).await?;
    // Closing the connection frees the lock.
    let _ = connection.close().await;
    Ok(())
}

/// As `migrate`, on a connection that holds the joining lock.
pub(crate) async fn apply_migrations(connection: &mut PgConnection) -> Result<(), String> {
    let failed = |error: &dyn std::fmt::Display| {
        format!("cannot migrate the database (PostgreSQL): {error}")
    };
    let migrator = sqlx::migrate!("./migrations-postgres");
    let recorded: bool = sqlx::query_scalar("SELECT to_regclass('_sqlx_migrations') IS NOT NULL")
        .fetch_one(&mut *connection)
        .await
        .map_err(|error| failed(&reason(error)))?;
    let applied: Vec<i64> = if recorded {
        sqlx::query_scalar("SELECT version FROM _sqlx_migrations")
            .fetch_all(&mut *connection)
            .await
            .map_err(|error| failed(&reason(error)))?
    } else {
        Vec::new()
    };
    if migrator
        .iter()
        .all(|migration| applied.contains(&migration.version))
    {
        // Still run, so that a schema newer than this program or an edited file is refused.
        return migrator
            .run(connection)
            .await
            .map_err(|error| failed(&error));
    }
    if !applied.is_empty() && !try_lock(connection, SERVING).await? {
        return Err(failed(
            &"other copies of iof-server are serving it. Stop every copy, then start the new \
              version",
        ));
    }
    migrator
        .run(&mut *connection)
        .await
        .map_err(|error| failed(&error))?;
    if !applied.is_empty() {
        unlock(connection, SERVING).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    /// What a stand-in for PostgreSQL does with one connection.
    #[derive(Clone, Copy)]
    enum Answer {
        Drop,
        Refuse(&'static str),
        Accept,
    }

    /// A message of PostgreSQL's protocol: its type, its length and its body.
    fn message(kind: u8, body: &[u8]) -> Vec<u8> {
        let mut message = vec![kind];
        message.extend(u32::try_from(body.len() + 4).unwrap().to_be_bytes());
        message.extend(body);
        message
    }

    /// Answers the connections in turn, the last answer to every one after it, and counts
    /// them.
    async fn stand_in(answers: &'static [Answer]) -> (String, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let count = Arc::new(AtomicUsize::new(0));
        let counted = count.clone();
        tokio::spawn(async move {
            let mut open = Vec::new();
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                let at = counted.fetch_add(1, Ordering::SeqCst);
                let length = stream.read_u32().await.unwrap();
                let mut startup = vec![0; length as usize - 4];
                stream.read_exact(&mut startup).await.unwrap();
                match answers[at.min(answers.len() - 1)] {
                    Answer::Drop => continue,
                    Answer::Refuse(code) => {
                        let body = format!("SFATAL\0VFATAL\0C{code}\0Mrefused as {code}\0\0");
                        let refusal = message(b'E', body.as_bytes());
                        stream.write_all(&refusal).await.unwrap();
                    }
                    Answer::Accept => {
                        let mut welcome = message(b'R', &[0; 4]);
                        welcome.extend(message(b'Z', b"I"));
                        stream.write_all(&welcome).await.unwrap();
                    }
                }
                open.push(stream);
            }
        });
        let url = format!("postgres://iof:iof@127.0.0.1:{port}/iof?sslmode=disable");
        (url, count)
    }

    #[tokio::test]
    async fn a_failure_that_can_pass_is_tried_again() {
        for answers in [
            &[Answer::Drop, Answer::Accept][..],
            &[Answer::Refuse("57P03"), Answer::Accept],
            &[Answer::Refuse("57P01"), Answer::Accept],
            &[Answer::Refuse("53300"), Answer::Accept],
            &[Answer::Refuse("08006"), Answer::Accept],
        ] {
            let (url, count) = stand_in(answers).await;

            let connected = connect_trying(&url, Duration::ZERO, Some(3)).await;

            assert!(connected.is_ok(), "{:?}", connected.err());
            assert_eq!(count.load(Ordering::SeqCst), 2);
        }
    }

    #[tokio::test]
    async fn any_other_failure_is_returned_at_once() {
        for answers in [
            &[Answer::Refuse("28P01")][..],
            &[Answer::Refuse("3D000")],
            &[Answer::Refuse("55000")],
        ] {
            let (url, count) = stand_in(answers).await;

            let failed = connect_trying(&url, Duration::ZERO, None)
                .await
                .err()
                .unwrap();

            assert!(failed.contains("refused as"), "{failed}");
            assert_eq!(count.load(Ordering::SeqCst), 1);
        }
    }

    #[tokio::test]
    async fn a_failure_that_lasts_is_given_up_after_the_attempts() {
        let (url, count) = stand_in(&[Answer::Refuse("57P03")]).await;

        let failed = connect_trying(&url, Duration::ZERO, Some(3))
            .await
            .err()
            .unwrap();

        assert!(failed.contains("refused as 57P03"), "{failed}");
        assert_eq!(count.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn a_refused_connection_can_pass() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let url = format!("postgres://iof:iof@127.0.0.1:{port}/iof?sslmode=disable");

        let failed = PgConnection::connect(&url).await.err().unwrap();

        assert!(can_pass(&failed), "{failed}");
    }

    #[tokio::test]
    async fn a_host_name_that_does_not_resolve_can_pass() {
        // `.invalid` is reserved never to resolve.
        let url = "postgres://iof:iof@database.invalid:5432/iof?sslmode=disable";

        let failed = PgConnection::connect(url).await.err().unwrap();

        assert!(can_pass(&failed), "{failed:?}");
    }

    #[test]
    fn a_host_name_with_no_address_can_pass() {
        // What tokio returns for a lookup that gives an empty list.
        let none = std::io::Error::new(ErrorKind::InvalidInput, "could not resolve to any address");
        let invalid = std::io::Error::new(ErrorKind::InvalidInput, "invalid port value");

        assert!(can_pass(&sqlx::Error::Io(none)));
        assert!(!can_pass(&sqlx::Error::Io(invalid)));
    }
}
