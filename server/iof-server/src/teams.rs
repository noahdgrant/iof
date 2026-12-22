//! Teams and flag owners (IOF-176 to IOF-179). See `design/roles.md`, "Flag owners"
//! and "Teams".
//!
//! A flag's owners are keys, people and teams. Every member of an owner team counts as an
//! owner. A team can be linked to an identity provider's group, whose people join and leave
//! it as they sign in; other members are added by hand.

use serde::{Deserialize, Serialize};
use sqlx::AnyConnection;

use crate::database::Bit;
use crate::keys::{Caller, Holder};

/// What an owner or a member is. A team's members are keys and people only; a plugin owns
/// flags as a key does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Key,
    Person,
    Team,
    Plugin,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Key => "key",
            Kind::Person => "person",
            Kind::Team => "team",
            Kind::Plugin => "plugin",
        }
    }

    fn parse(text: &str) -> Self {
        match text {
            "key" => Kind::Key,
            "person" => Kind::Person,
            "plugin" => Kind::Plugin,
            _ => Kind::Team,
        }
    }
}

/// A key, person, team or plugin by its ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Party {
    pub kind: Kind,
    pub id: i64,
}

/// An owner of a flag, with its name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Owner {
    pub kind: Kind,
    pub id: i64,
    pub name: String,
}

/// A team's member, and why it is one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Member {
    pub kind: Kind,
    pub id: i64,
    pub name: String,
    pub by_hand: bool,
    /// It signed in while in the team's provider group.
    pub from_provider: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Team {
    pub id: i64,
    pub name: String,
    pub provider_group: Option<String>,
    pub members: Vec<Member>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    EmptyName,
    EmptyProviderGroup,
    NameInUse(String),
    /// No team, key or person has this ID.
    NotFound(Party),
    /// A connector key has no role, so it can neither own a flag nor be a member.
    Connector(i64),
    /// A team's member is a team.
    TeamMember,
    /// The flags that have no owner but the team, so it can't be deleted.
    Owns {
        team: String,
        flags: Vec<String>,
    },
    NotAnOwner {
        flag: String,
        owner: Party,
    },
    Database(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::EmptyName => f.write_str("a team needs a name"),
            Error::EmptyProviderGroup => {
                f.write_str("a provider group needs a name; leave it out for a team linked to none")
            }
            Error::NameInUse(name) => write!(f, "a team named \"{name}\" already exists"),
            Error::NotFound(party) => {
                write!(f, "no {} has the ID {}", party.kind.as_str(), party.id)
            }
            Error::Connector(id) => write!(
                f,
                "the key {id} is a connector key, which can't own a flag or join a team"
            ),
            Error::TeamMember => f.write_str("a team's members are keys and people"),
            Error::Owns { team, flags } => write!(
                f,
                "the team \"{team}\" is the only owner of the flags {}: give them other owners \
                 first",
                flags
                    .iter()
                    .map(|flag| format!("\"{flag}\""))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Error::NotAnOwner { flag, owner } => write!(
                f,
                "the {} {} does not own the flag \"{flag}\"",
                owner.kind.as_str(),
                owner.id
            ),
            Error::Database(message) => write!(f, "database error: {message}"),
        }
    }
}

fn database(error: sqlx::Error) -> Error {
    Error::Database(error.to_string())
}

/// Refuses a party `project` does not have, or a connector key. A key is of its own
/// project, or of the install; a person belongs to the install, and so to every project.
pub(crate) async fn exists(
    connection: &mut AnyConnection,
    project: &str,
    party: Party,
) -> Result<(), Error> {
    let query = match party.kind {
        Kind::Key => {
            "SELECT kind FROM api_keys WHERE id = $1 AND (project = $2 OR system_admin = 1)"
        }
        Kind::Person => "SELECT 'person' FROM people WHERE id = $1 AND $2 IS NOT NULL",
        Kind::Team => "SELECT 'team' FROM teams WHERE id = $1 AND project = $2",
        // A plugin acts in the projects it is granted.
        Kind::Plugin => {
            "SELECT 'plugin' FROM plugins WHERE id = $1
             AND EXISTS (SELECT 1 FROM json_each(grants, '$.projects') WHERE value = $2)"
        }
    };
    let found: Option<String> = sqlx::query_scalar(query)
        .bind(party.id)
        .bind(project)
        .fetch_optional(connection)
        .await
        .map_err(database)?;
    match found.as_deref() {
        None => Err(Error::NotFound(party)),
        Some("connector") => Err(Error::Connector(party.id)),
        Some(_) => Ok(()),
    }
}

/// The name of `party`, as the change log has it beside the ID.
pub async fn name(connection: &mut AnyConnection, party: Party) -> Result<String, Error> {
    let query = match party.kind {
        Kind::Key => "SELECT name FROM api_keys WHERE id = $1",
        Kind::Person => "SELECT name FROM people WHERE id = $1",
        Kind::Team => "SELECT name FROM teams WHERE id = $1",
        Kind::Plugin => "SELECT name FROM plugins WHERE id = $1",
    };
    let found: Option<String> = sqlx::query_scalar(query)
        .bind(party.id)
        .fetch_optional(connection)
        .await
        .map_err(database)?;
    found.ok_or(Error::NotFound(party))
}

/// Every team of `project` with its members, ordered by ID.
pub async fn list(connection: &mut AnyConnection, project: &str) -> Result<Vec<Team>, Error> {
    let teams: Vec<(i64, String, Option<String>)> =
        sqlx::query_as("SELECT id, name, provider_group FROM teams WHERE project = $1 ORDER BY id")
            .bind(project)
            .fetch_all(&mut *connection)
            .await
            .map_err(database)?;
    let members: Vec<(i64, String, i64, String, Bit, Bit)> = sqlx::query_as(
        "SELECT m.team_id, m.kind, m.member_id, coalesce(k.name, p.name, ''), m.by_hand,
                m.from_provider
         FROM team_members m
         LEFT JOIN api_keys k ON m.kind = 'key' AND k.id = m.member_id
         LEFT JOIN people p ON m.kind = 'person' AND p.id = m.member_id
         ORDER BY m.kind, m.member_id",
    )
    .fetch_all(connection)
    .await
    .map_err(database)?;
    Ok(teams
        .into_iter()
        .map(|(id, name, provider_group)| Team {
            id,
            name,
            provider_group,
            members: members
                .iter()
                .filter(|(team, ..)| *team == id)
                .map(|(_, kind, member, name, by_hand, from_provider)| Member {
                    kind: Kind::parse(kind),
                    id: *member,
                    name: name.clone(),
                    by_hand: by_hand.0,
                    from_provider: from_provider.0,
                })
                .collect(),
        })
        .collect())
}

fn check(name: &str, provider_group: Option<&str>) -> Result<(), Error> {
    if name.trim().is_empty() {
        return Err(Error::EmptyName);
    }
    if provider_group.is_some_and(|group| group.trim().is_empty()) {
        return Err(Error::EmptyProviderGroup);
    }
    Ok(())
}

fn named(error: sqlx::Error, name: &str) -> Error {
    match error.as_database_error() {
        Some(e) if e.is_unique_violation() => Error::NameInUse(name.to_owned()),
        _ => database(error),
    }
}

/// Makes a team of `project` with no members and returns its ID. `now` is Unix
/// milliseconds.
pub async fn create(
    connection: &mut AnyConnection,
    project: &str,
    name: &str,
    provider_group: Option<&str>,
    now: i64,
) -> Result<i64, Error> {
    check(name, provider_group)?;
    sqlx::query_scalar(
        "INSERT INTO teams (name, provider_group, created_at, project) VALUES ($1, $2, $3, $4)
         RETURNING id",
    )
    .bind(name)
    .bind(provider_group)
    .bind(now)
    .bind(project)
    .fetch_one(connection)
    .await
    .map_err(|error| named(error, name))
}

/// What an update does to a team's link to a provider group.
#[derive(Debug, Clone, Copy)]
pub enum Link<'a> {
    Keep,
    To(&'a str),
    Unlink,
}

/// Renames the team and keeps or replaces its link to a provider group, and returns the
/// group it is linked to afterwards. When the link changes, the members the old group gave
/// leave at once, and the new group's join as they sign in.
pub async fn update(
    connection: &mut AnyConnection,
    project: &str,
    id: i64,
    name: &str,
    link: Link<'_>,
) -> Result<Option<String>, Error> {
    let given = match link {
        Link::To(group) => Some(group),
        Link::Keep | Link::Unlink => None,
    };
    check(name, given)?;
    let old: Option<(Option<String>,)> =
        sqlx::query_as("SELECT provider_group FROM teams WHERE id = $1 AND project = $2")
            .bind(id)
            .bind(project)
            .fetch_optional(&mut *connection)
            .await
            .map_err(database)?;
    let (old,) = old.ok_or(Error::NotFound(Party {
        kind: Kind::Team,
        id,
    }))?;
    let provider_group = match link {
        Link::Keep => old.as_deref(),
        Link::To(_) | Link::Unlink => given,
    };
    sqlx::query("UPDATE teams SET name = $1, provider_group = $2 WHERE id = $3")
        .bind(name)
        .bind(provider_group)
        .bind(id)
        .execute(&mut *connection)
        .await
        .map_err(|error| named(error, name))?;
    if old.as_deref() != provider_group {
        for statement in [
            "DELETE FROM team_members WHERE team_id = $1 AND by_hand = 0",
            "UPDATE team_members SET from_provider = 0 WHERE team_id = $1",
        ] {
            sqlx::query(statement)
                .bind(id)
                .execute(&mut *connection)
                .await
                .map_err(database)?;
        }
    }
    Ok(provider_group.map(str::to_owned))
}

/// Deletes the team of `project` and returns its name. It is refused while a flag has no
/// other owner.
pub async fn delete(
    connection: &mut AnyConnection,
    project: &str,
    id: i64,
) -> Result<String, Error> {
    let party = Party {
        kind: Kind::Team,
        id,
    };
    let name: Option<String> =
        sqlx::query_scalar("SELECT name FROM teams WHERE id = $1 AND project = $2")
            .bind(id)
            .bind(project)
            .fetch_optional(&mut *connection)
            .await
            .map_err(database)?;
    let name = name.ok_or(Error::NotFound(party))?;
    let flags: Vec<String> = sqlx::query_scalar(
        "SELECT flag FROM flag_owners o WHERE kind = 'team' AND owner_id = $1
         AND NOT EXISTS (SELECT 1 FROM flag_owners other
                         WHERE other.project = o.project AND other.flag = o.flag
                         AND NOT (other.kind = 'team' AND other.owner_id = o.owner_id))
         ORDER BY flag",
    )
    .bind(id)
    .fetch_all(&mut *connection)
    .await
    .map_err(database)?;
    if !flags.is_empty() {
        return Err(Error::Owns { team: name, flags });
    }
    for statement in [
        "DELETE FROM flag_owners WHERE kind = 'team' AND owner_id = $1",
        "DELETE FROM teams WHERE id = $1",
    ] {
        sqlx::query(statement)
            .bind(id)
            .execute(&mut *connection)
            .await
            .map_err(database)?;
    }
    Ok(name)
}

/// Replaces the members added by hand. Members the provider group gave stay.
pub async fn set_members(
    connection: &mut AnyConnection,
    project: &str,
    id: i64,
    members: &[Party],
) -> Result<(), Error> {
    exists(
        connection,
        project,
        Party {
            kind: Kind::Team,
            id,
        },
    )
    .await?;
    for member in members {
        if matches!(member.kind, Kind::Team | Kind::Plugin) {
            return Err(Error::TeamMember);
        }
        exists(connection, project, *member).await?;
    }
    for statement in [
        "DELETE FROM team_members WHERE team_id = $1 AND from_provider = 0",
        "UPDATE team_members SET by_hand = 0 WHERE team_id = $1",
    ] {
        sqlx::query(statement)
            .bind(id)
            .execute(&mut *connection)
            .await
            .map_err(database)?;
    }
    for member in members {
        sqlx::query(
            "INSERT INTO team_members (team_id, kind, member_id, by_hand, from_provider)
             VALUES ($1, $2, $3, 1, 0)
             ON CONFLICT (team_id, kind, member_id) DO UPDATE SET by_hand = 1",
        )
        .bind(id)
        .bind(member.kind.as_str())
        .bind(member.id)
        .execute(&mut *connection)
        .await
        .map_err(database)?;
    }
    Ok(())
}

/// At a sign-in, makes the person a member of every team of `project` linked to one of
/// `groups`, their groups at the provider, and takes them out of every other team of it they
/// were in only because of such a link. A sign-in syncs each project in a transaction of
/// its own, under that project's turn.
pub async fn sync_person(
    connection: &mut AnyConnection,
    person: i64,
    groups: &[String],
    project: &str,
) -> Result<(), sqlx::Error> {
    let groups = serde_json::to_string(groups).expect("names are JSON");
    for statement in [
        "DELETE FROM team_members WHERE kind = 'person' AND member_id = $1 AND by_hand = 0
         AND team_id IN (SELECT id FROM teams WHERE project = $3)
         AND team_id NOT IN (SELECT id FROM teams WHERE provider_group IN
                             (SELECT value FROM json_each($2)))",
        "UPDATE team_members SET from_provider = 0 WHERE kind = 'person' AND member_id = $1
         AND by_hand = 1
         AND team_id IN (SELECT id FROM teams WHERE project = $3)
         AND team_id NOT IN (SELECT id FROM teams WHERE provider_group IN
                             (SELECT value FROM json_each($2)))",
        "INSERT INTO team_members (team_id, kind, member_id, by_hand, from_provider)
         SELECT id, 'person', $1, 0, 1 FROM teams
         WHERE project = $3 AND provider_group IN (SELECT value FROM json_each($2))
         ON CONFLICT (team_id, kind, member_id) DO UPDATE SET from_provider = 1",
    ] {
        sqlx::query(statement)
            .bind(person)
            .bind(&groups)
            .bind(project)
            .execute(&mut *connection)
            .await?;
    }
    Ok(())
}

/// Whether the caller owns the flag, itself or through a team it is in.
pub async fn owns(
    connection: &mut AnyConnection,
    caller: &Caller,
    flag: &str,
) -> Result<bool, sqlx::Error> {
    Ok(owned(connection, caller)
        .await?
        .iter()
        .any(|owned| owned == flag))
}

/// The flags of the caller's project that it owns, itself or through a team it is in.
pub async fn owned(
    connection: &mut AnyConnection,
    caller: &Caller,
) -> Result<Vec<String>, sqlx::Error> {
    let kind = match caller.holder {
        Holder::Key => Kind::Key,
        Holder::Person => Kind::Person,
        Holder::Plugin => Kind::Plugin,
    };
    sqlx::query_scalar(
        "SELECT DISTINCT flag FROM flag_owners
         WHERE project = $3 AND ((kind = $1 AND owner_id = $2)
            OR (kind = 'team' AND owner_id IN
                (SELECT team_id FROM team_members WHERE kind = $1 AND member_id = $2)))",
    )
    .bind(kind.as_str())
    .bind(caller.id)
    .bind(&caller.project)
    .fetch_all(connection)
    .await
}

/// The owners of every flag of `project`, as pairs of the flag and the owner.
pub async fn owners(
    connection: &mut AnyConnection,
    project: &str,
) -> Result<Vec<(String, Owner)>, sqlx::Error> {
    let rows: Vec<(String, String, i64, String)> = sqlx::query_as(
        "SELECT o.flag, o.kind, o.owner_id, coalesce(k.name, p.name, t.name, g.name, '')
         FROM flag_owners o
         LEFT JOIN api_keys k ON o.kind = 'key' AND k.id = o.owner_id
         LEFT JOIN people p ON o.kind = 'person' AND p.id = o.owner_id
         LEFT JOIN teams t ON o.kind = 'team' AND t.id = o.owner_id
         LEFT JOIN plugins g ON o.kind = 'plugin' AND g.id = o.owner_id
         WHERE o.project = $1
         ORDER BY o.kind, o.owner_id",
    )
    .bind(project)
    .fetch_all(connection)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(flag, kind, id, name)| {
            let kind = Kind::parse(&kind);
            (flag, Owner { kind, id, name })
        })
        .collect())
}

/// Makes `owner` an owner of the flag, which exists. Adding an owner again changes nothing.
pub async fn add_owner(
    connection: &mut AnyConnection,
    project: &str,
    flag: &str,
    owner: Party,
) -> Result<(), Error> {
    exists(connection, project, owner).await?;
    sqlx::query(
        "INSERT INTO flag_owners (project, flag, kind, owner_id) VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING",
    )
    .bind(project)
    .bind(flag)
    .bind(owner.kind.as_str())
    .bind(owner.id)
    .execute(connection)
    .await
    .map_err(database)?;
    Ok(())
}

/// Takes `owner` off the flag's owners.
pub async fn remove_owner(
    connection: &mut AnyConnection,
    project: &str,
    flag: &str,
    owner: Party,
) -> Result<(), Error> {
    let removed = sqlx::query(
        "DELETE FROM flag_owners WHERE project = $1 AND flag = $2 AND kind = $3 AND owner_id = $4",
    )
    .bind(project)
    .bind(flag)
    .bind(owner.kind.as_str())
    .bind(owner.id)
    .execute(connection)
    .await
    .map_err(database)?;
    if removed.rows_affected() == 0 {
        return Err(Error::NotAnOwner {
            flag: flag.to_owned(),
            owner,
        });
    }
    Ok(())
}
