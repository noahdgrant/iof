//! A copy's membership of an install on PostgreSQL: it joins with the install's signing
//! choice, and one member at a time owns the timed work. See "Several copies" in the
//! server design.
//!
//! It holds a connection of its own, not one of the serving pool's: its session-level
//! locks (joining, serving, owning the timed work) last as long as the connection, so
//! they cannot be taken on a connection the pool hands from request to request.

use std::time::Duration;

use sqlx::postgres::PgConnection;
use sqlx::{Connection, Row};
use tokio::task::JoinSet;

use crate::database::postgres::{self, JOINING, OWNER, SERVING};
use crate::health::Health;
use crate::signer::{Identity, Signers};
use crate::stop::Stop;

/// How often a member sees that it is still one, and looks for the timed work to be free.
const TICK: Duration = Duration::from_secs(1);

/// A serving copy's own connection, which holds its place in the install. It ends with the
/// process, however the process ends.
pub(crate) struct Member {
    url: String,
    connection: PgConnection,
}

/// Joins the install in the database at `url`: applies its migrations when no copy is
/// serving, and checks this copy's signers against the install's. The first copy to start
/// sets the choice; one that joins others must have the same. No other copy joins until
/// this one has `settled`.
pub(crate) async fn join(url: &str, signers: &Signers) -> Result<Member, String> {
    let mut connection = postgres::connect(url).await?;
    postgres::lock(&mut connection, JOINING).await?;
    postgres::apply_migrations(&mut connection).await?;
    // Named once its migrations are applied, which write with every copy stopped, so the
    // tests' check of turns checks what it writes as it joins.
    postgres::name_serving(&mut connection)
        .await
        .map_err(cannot_join)?;
    let alone = postgres::try_lock(&mut connection, SERVING).await?;
    choose(&mut connection, signers.identities(), alone).await?;
    if alone {
        postgres::unlock(&mut connection, SERVING).await?;
    }
    stay(&mut connection).await.map_err(cannot_join)?;
    Ok(Member {
        url: url.to_owned(),
        connection,
    })
}

fn cannot_join(error: sqlx::Error) -> String {
    format!("cannot join the install: {error}")
}

/// Holds the serving lock, shared with the other copies.
async fn stay(connection: &mut PgConnection) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT pg_advisory_lock_shared($1, $2)")
        .bind(postgres::LOCKS)
        .bind(SERVING)
        .execute(connection)
        .await
        .map(drop)
}

/// Records or checks each project's signer. `alone` is whether no copy is serving.
async fn choose(
    connection: &mut PgConnection,
    mine: Vec<(String, Identity)>,
    alone: bool,
) -> Result<(), String> {
    let failed = |error: sqlx::Error| format!("cannot read the signing choice: {error}");
    // Read under the joining lock. A copy that agrees with the install writes nothing, and
    // takes no turn of the install's: one that writes takes it alone first.
    let mut transaction = connection.begin().await.map_err(failed)?;
    if alone {
        postgres::take_install(&mut *transaction)
            .await
            .map_err(failed)?;
        sqlx::query("DELETE FROM signers")
            .execute(&mut *transaction)
            .await
            .map_err(failed)?;
    }
    let rows = sqlx::query("SELECT project, key_id, kind, public FROM signers")
        .fetch_all(&mut *transaction)
        .await
        .map_err(failed)?;
    // Whether the install already has a choice a joiner has to share.
    let chosen = !rows.is_empty();
    for row in &rows {
        let project: String = row.get("project");
        if !mine.iter().any(|(mine, _)| *mine == project) {
            return Err(format!(
                "the install signs for the project \"{project}\" and this configuration has no \
                 signer for it: give every copy the same signers"
            ));
        }
    }
    for (project, identity) in mine {
        let of_project: Vec<_> = rows
            .iter()
            .filter(|row| row.get::<String, _>("project") == project)
            .collect();
        let differs = |what: &str| {
            Err(format!(
                "the signer of the project \"{project}\" is not the install's: {what}. Give \
                 every copy the same signers, or stop every copy to change them"
            ))
        };
        if chosen && of_project.is_empty() {
            return differs("the other copies have none for it");
        }
        if of_project
            .iter()
            .any(|row| row.get::<String, _>("kind") != identity.kind)
        {
            return differs("one is a key file and the other a signing service");
        }
        let same_key = of_project
            .iter()
            .find(|row| row.get::<i64, _>("key_id") == identity.key_id);
        match same_key {
            Some(row) if row.get::<Option<Vec<u8>>, _>("public") != identity.public => {
                return differs("another private key has this key ID");
            }
            Some(_) => {}
            // A new key ID is a rotation, one copy at a time.
            None => {
                postgres::take_install(&mut *transaction)
                    .await
                    .map_err(failed)?;
                sqlx::query(
                    "INSERT INTO signers (project, key_id, kind, public) VALUES ($1, $2, $3, $4)",
                )
                .bind(&project)
                .bind(identity.key_id)
                .bind(identity.kind)
                .bind(identity.public)
                .execute(&mut *transaction)
                .await
                .map_err(failed)?;
            }
        }
    }
    transaction.commit().await.map_err(failed)
}

impl Member {
    /// Lets the next copy join, once this one has made what it configures of the install.
    pub(crate) async fn settled(&mut self) -> Result<(), String> {
        postgres::unlock(&mut self.connection, JOINING).await
    }

    /// Runs `work` while this copy owns the timed work, and waits to own it while another
    /// does. A copy that loses its connection stops the work at once, since the database
    /// has freed its locks and another may take it up. It returns only when the copy
    /// cannot take its place again, with why, or once `stop` is told and `work`, which ends
    /// by itself then, has ended: the timed work is then another copy's to take, and this
    /// one still has its place, for the requests it is finishing. `health` says whether it
    /// has its place.
    pub(crate) async fn lead(
        mut self,
        health: &Health,
        stop: &Stop,
        work: impl Fn(&mut JoinSet<()>),
    ) -> Result<Self, String> {
        loop {
            let mut running = JoinSet::new();
            let mut owner = false;
            let lost = loop {
                while running.try_join_next().is_some() {}
                if stop.is_told() && running.is_empty() {
                    if owner {
                        // Should it fail, the connection is lost and the lock with it.
                        let _ = postgres::unlock(&mut self.connection, OWNER).await;
                        eprintln!("iof-server: this copy has handed on the timed work");
                    }
                    return Ok(self);
                }
                let asked = tokio::time::timeout(TICK * 5, async {
                    if owner {
                        self.connection
                            .ping()
                            .await
                            .map_err(|error| error.to_string())
                            .map(|()| true)
                    } else {
                        postgres::try_lock(&mut self.connection, OWNER).await
                    }
                })
                .await;
                match asked {
                    Ok(Ok(true)) if !owner => {
                        owner = true;
                        eprintln!("iof-server: this copy now does the timed work");
                        work(&mut running);
                    }
                    Ok(Ok(_)) => {}
                    Ok(Err(error)) => break error,
                    Err(_) => break "the database did not answer".to_owned(),
                }
                let told = stop.is_told();
                tokio::select! {
                    () = tokio::time::sleep(TICK) => {}
                    () = stop.told(), if !told => {}
                    Some(_) = running.join_next(), if told => {}
                }
            };
            health.has_database(false);
            running.shutdown().await;
            eprintln!("iof-server: lost the connection that holds its place: {lost}");
            self.rejoin().await?;
            health.has_database(true);
            eprintln!("iof-server: this copy has its place in the install again");
        }
    }

    /// Gives up this copy's place in the install, once it writes nothing more.
    pub(crate) async fn leave(self) {
        // Closing the connection frees its locks; so does the end of the process.
        let _ = self.connection.close().await;
    }

    /// Takes this copy's place again, trying for as long as what stops it can pass.
    async fn rejoin(&mut self) -> Result<(), String> {
        loop {
            tokio::time::sleep(TICK).await;
            let mut connection =
                postgres::connect_trying(&self.url, postgres::FIRST_WAIT, None).await?;
            match tokio::time::timeout(TICK * 5, stay(&mut connection)).await {
                Ok(Ok(())) => {
                    self.connection = connection;
                    return Ok(());
                }
                Ok(Err(error)) if !postgres::can_pass(&error) => return Err(cannot_join(error)),
                Ok(Err(error)) => eprintln!("iof-server: {}", cannot_join(error)),
                Err(_) => eprintln!("iof-server: cannot rejoin: the database did not answer"),
            }
        }
    }
}
