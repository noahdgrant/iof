//! What a copy of the server remembers of each project for its check-ins, and whether it is
//! still so. See "What a copy remembers" in `design/server.md`.
//!
//! `projects.settings_version` names one state of what is remembered. Triggers in the
//! database give the project a new one in the transaction of every write that changes it,
//! so a check-in that reads the version it remembered under may use what it remembered.
//! What belongs to one device is not here: [`Own`] reads it at each check-in.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use sqlx::AnyConnection;

use crate::conditions::{Condition, FIRMWARE_VERSION};
use crate::database::Bit;
use crate::resolve::{self, Outcome, closed};
use iof_protocol::flag_set::{Limit, Version};

/// A connector key as a check-in needs it. A project's settings hold its live ones, by
/// fingerprint, so a revoked key is gone from the version that follows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ConnectorKey {
    pub id: i64,
    pub name: String,
}

/// A flag with everything of it that is the same for every device.
#[derive(Debug)]
pub(crate) struct Flag {
    pub name: String,
    pub closed: Option<Outcome>,
    pub disabled: bool,
    /// The number of its freeze, when it is frozen.
    pub frozen: Option<i64>,
    pub hardware: Vec<String>,
    pub firmware: Vec<Limit>,
    /// Its setting for all devices, as stored.
    pub all_devices: Option<String>,
    /// Its setting for each group that has one, as stored.
    pub groups: Vec<(String, String)>,
}

/// How a group is defined by fields. The devices it lists are each device's to read.
#[derive(Debug, Default)]
struct Group {
    any: bool,
    /// `None` for a stored row that is no condition, which nobody meets.
    conditions: Vec<Option<Condition>>,
}

impl Group {
    /// Whether the conditions hold `own`'s device, as the view `group_members` says. A group
    /// with none holds nobody by them.
    fn met_by(&self, own: &Own, firmware: Option<&str>) -> bool {
        let met = |condition: &Option<Condition>| {
            condition.as_ref().is_some_and(|condition| {
                let value = if condition.field == FIRMWARE_VERSION {
                    firmware
                } else {
                    own.fields.get(&condition.field).map(String::as_str)
                };
                value.is_some_and(|value| condition.test.met_by(value))
            })
        };
        if self.any {
            self.conditions.iter().any(met)
        } else {
            !self.conditions.is_empty() && self.conditions.iter().all(met)
        }
    }
}

/// What a check-in reads that belongs to its project and not to its device, as it was at
/// one version.
#[derive(Debug)]
pub(crate) struct ProjectSettings {
    version: String,
    /// Whether it is the default project, which signs with `[signer]`.
    pub default: bool,
    keys: HashMap<Vec<u8>, ConnectorKey>,
    /// By name.
    pub flags: Vec<Flag>,
    /// The groups a flag has a setting for or that are standing exclusions, and no others:
    /// a group nothing uses changes no set.
    groups: HashMap<String, Group>,
    standing: Vec<String>,
    /// The device fields that must be known.
    must_be_known: HashSet<String>,
    /// The device fields the connector sets, by name.
    pub connector_fields: Vec<String>,
    /// The device fields a plugin sets, by name.
    pub plugin_fields: Vec<String>,
    /// Whether a device field makes groups from its values.
    pub makes_groups: bool,
}

/// A row of `flag_limits`: flag, kind, value, range start and range end.
type LimitRow = (
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
);

/// The version of `project`'s settings now, or `None` when no project has the name.
async fn version(
    connection: &mut AnyConnection,
    project: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT settings_version FROM projects WHERE name = $1")
        .bind(project)
        .fetch_optional(connection)
        .await
}

impl ProjectSettings {
    /// Reads the settings of `project`, whose version was read as `version` before. Every
    /// table read here is one the triggers watch, which this module's tests hold it to.
    async fn read(
        connection: &mut AnyConnection,
        project: &str,
        version: String,
    ) -> Result<Self, sqlx::Error> {
        let default = crate::projects::is_default(connection, project).await?;
        let keys: Vec<(Vec<u8>, i64, String)> = sqlx::query_as(
            "SELECT fingerprint, id, name FROM api_keys
             WHERE project = $1 AND kind = 'connector' AND revoked_at IS NULL",
        )
        .bind(project)
        .fetch_all(&mut *connection)
        .await?;
        let rows: Vec<(String, String, Bit, Option<i64>)> = sqlx::query_as(
            "SELECT f.name, f.state, k.flag IS NOT NULL, z.number
             FROM flags f
             LEFT JOIN disabled_flags k ON k.project = f.project AND k.flag = f.name
             LEFT JOIN frozen_flags z ON z.project = f.project AND z.flag = f.name
             WHERE f.project = $1
             ORDER BY f.name",
        )
        .bind(project)
        .fetch_all(&mut *connection)
        .await?;
        let mut flags: Vec<Flag> = rows
            .into_iter()
            .map(|(name, state, Bit(disabled), frozen)| Flag {
                name,
                closed: closed(&state),
                disabled,
                frozen,
                hardware: Vec::new(),
                firmware: Vec::new(),
                all_devices: None,
                groups: Vec::new(),
            })
            .collect();
        let at: HashMap<String, usize> = flags
            .iter()
            .enumerate()
            .map(|(index, flag)| (flag.name.clone(), index))
            .collect();
        let limits: Vec<LimitRow> = sqlx::query_as(
            "SELECT flag, kind, value, range_min, range_max FROM flag_limits
             WHERE project = $1 ORDER BY id",
        )
        .bind(project)
        .fetch_all(&mut *connection)
        .await?;
        for (name, kind, value, min, max) in limits {
            let Some(&index) = at.get(&name) else {
                continue;
            };
            let flag = &mut flags[index];
            match kind.as_str() {
                "hardware" => flag.hardware.push(value.unwrap_or_default()),
                "firmware_exact" => flag.firmware.push(Limit::Exact(value.unwrap_or_default())),
                _ => flag.firmware.push(Limit::Range {
                    min: end(&name, min)?,
                    max: end(&name, max)?,
                }),
            }
        }
        let settings: Vec<(String, String, String, String)> = sqlx::query_as(
            "SELECT flag, scope, scope_id, value FROM settings
             WHERE project = $1 AND scope <> 'device'",
        )
        .bind(project)
        .fetch_all(&mut *connection)
        .await?;
        for (name, scope, group, value) in settings {
            let Some(&index) = at.get(&name) else {
                continue;
            };
            if scope == "all" {
                flags[index].all_devices = Some(value);
            } else {
                flags[index].groups.push((group, value));
            }
        }
        let standing: Vec<String> =
            sqlx::query_scalar("SELECT group_name FROM standing_exclusions WHERE project = $1")
                .bind(project)
                .fetch_all(&mut *connection)
                .await?;
        let conditions: Vec<(String, Bit, Option<String>, String, String)> = sqlx::query_as(
            "SELECT g.name, g.match_any, c.name, c.op, c.operands
             FROM groups g
             JOIN group_conditions c ON c.project = g.project AND c.group_name = g.name
             WHERE g.project = $1 AND (
                 g.name IN (SELECT scope_id FROM settings WHERE project = $1 AND scope = 'group')
                 OR g.name IN (SELECT group_name FROM standing_exclusions WHERE project = $1))",
        )
        .bind(project)
        .fetch_all(&mut *connection)
        .await?;
        let mut groups: HashMap<String, Group> = HashMap::new();
        for (name, Bit(any), field, op, operands) in conditions {
            let group = groups.entry(name).or_default();
            group.any = any;
            group
                .conditions
                .push(Condition::stored(field, &op, &operands));
        }
        let fields: Vec<(String, Bit, Bit, Bit, Bit)> = sqlx::query_as(
            "SELECT name, must_be_known, connector, plugin, makes_groups FROM field_definitions
             WHERE project = $1 AND target = 'device' ORDER BY name",
        )
        .bind(project)
        .fetch_all(&mut *connection)
        .await?;
        let mut settings = Self {
            version,
            default,
            keys: keys
                .into_iter()
                .map(|(fingerprint, id, name)| (fingerprint, ConnectorKey { id, name }))
                .collect(),
            flags,
            groups,
            standing,
            must_be_known: HashSet::new(),
            connector_fields: Vec::new(),
            plugin_fields: Vec::new(),
            makes_groups: false,
        };
        for (name, Bit(must_be_known), Bit(connector), Bit(plugin), Bit(makes_groups)) in fields {
            settings.makes_groups |= makes_groups;
            if connector {
                settings.connector_fields.push(name.clone());
            }
            if plugin {
                settings.plugin_fields.push(name.clone());
            }
            if must_be_known {
                settings.must_be_known.insert(name);
            }
        }
        Ok(settings)
    }

    /// The live connector key with this fingerprint.
    pub(crate) fn key(&self, fingerprint: &[u8]) -> Option<&ConnectorKey> {
        self.keys.get(fingerprint)
    }

    /// Those of the groups used here that hold the device: the ones that list it and the
    /// ones whose conditions it meets.
    pub(crate) fn holding<'a>(&'a self, own: &'a Own, firmware: Option<&str>) -> HashSet<&'a str> {
        let met = self
            .groups
            .iter()
            .filter(|(_, group)| group.met_by(own, firmware))
            .map(|(name, _)| name.as_str());
        met.chain(own.listed.iter().map(String::as_str)).collect()
    }

    /// Whether a standing exclusion is one of the groups `holding` a device (IOF-400).
    pub(crate) fn excluded(&self, holding: &HashSet<&str>) -> bool {
        self.standing
            .iter()
            .any(|group| holding.contains(group.as_str()))
    }

    /// Whether `flag` is off on the device as it has no value for a field that must be
    /// known, which a group that keeps some devices off uses (IOF-343).
    pub(crate) fn missing_field(&self, flag: &Flag, own: &Own) -> bool {
        !self.must_be_known.is_empty()
            && flag.groups.iter().any(|(group, value)| {
                resolve::keeps_some_off(value)
                    && self.groups.get(group).is_some_and(|group| {
                        group.conditions.iter().flatten().any(|condition| {
                            self.must_be_known.contains(&condition.field)
                                && !own.fields.contains_key(&condition.field)
                        })
                    })
            })
    }
}

/// One end of a stored firmware range. An end that is not a version is refused rather than
/// read as open, which would widen the range.
fn end(flag: &str, text: Option<String>) -> Result<Option<Version>, sqlx::Error> {
    text.map(|text| {
        Version::parse(&text).ok_or_else(|| {
            sqlx::Error::Protocol(format!(
                "flag {flag:?} has the firmware range end {text:?}, which is not a version"
            ))
        })
    })
    .transpose()
}

/// What of the project's settings belongs to one device, read at each of its check-ins: a
/// project may have as much of it as it has devices, so no copy remembers it.
#[derive(Debug, Default)]
pub(crate) struct Own {
    /// Its own setting for each flag that has one, as stored.
    pub settings: HashMap<String, String>,
    /// Its values of custom fields.
    fields: HashMap<String, String>,
    /// The groups that list it.
    listed: HashSet<String>,
    /// The freezes that keep it, each by its flag and number.
    kept: HashSet<(String, i64)>,
}

impl Own {
    pub(crate) async fn read(
        connection: &mut AnyConnection,
        project: &str,
        device_id: &str,
    ) -> Result<Self, sqlx::Error> {
        let rows: Vec<(String, String, Option<String>, Option<i64>)> = sqlx::query_as(
            "SELECT 'setting' AS kind, flag AS name, value AS value,
                 CAST(NULL AS BIGINT) AS number
             FROM settings WHERE project = $1 AND scope = 'device' AND scope_id = $2
             UNION ALL SELECT 'field', name, value, NULL
             FROM device_fields WHERE project = $1 AND device_id = $2
             UNION ALL SELECT 'group', group_name, NULL, NULL
             FROM group_devices WHERE project = $1 AND device_id = $2
             UNION ALL SELECT 'kept', flag, NULL, number
             FROM frozen_devices WHERE project = $1 AND device_id = $2",
        )
        .bind(project)
        .bind(device_id)
        .fetch_all(connection)
        .await?;
        let mut own = Self::default();
        for (kind, name, value, number) in rows {
            match (kind.as_str(), value, number) {
                ("setting", Some(value), _) => {
                    own.settings.insert(name, value);
                }
                ("field", Some(value), _) => {
                    own.fields.insert(name, value);
                }
                ("group", ..) => {
                    own.listed.insert(name);
                }
                (_, _, Some(number)) => {
                    own.kept.insert((name, number));
                }
                _ => {}
            }
        }
        Ok(own)
    }

    /// For a frozen flag, whether its freeze keeps the device.
    pub(crate) fn frozen(&self, flag: &Flag) -> Option<bool> {
        flag.frozen
            .map(|number| self.kept.contains(&(flag.name.clone(), number)))
    }
}

/// A connector key this copy remembers, with the project it is of.
#[derive(Debug, Clone)]
pub(crate) struct RememberedKey {
    pub project: String,
    pub key: ConnectorKey,
    pub default: bool,
}

/// What one copy remembers: of each project whose devices checked in here, its settings at
/// the last version read, and no other. So it holds at most one state of each project.
#[derive(Default)]
pub(crate) struct Remembered(Mutex<HashMap<String, Arc<ProjectSettings>>>);

impl Remembered {
    fn projects(&self) -> MutexGuard<'_, HashMap<String, Arc<ProjectSettings>>> {
        // Each use makes one change to the map, so a panic leaves it whole.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The settings of `project` as remembered, which hold only while its version, read now,
    /// is theirs: [`Self::current`] says.
    pub(crate) fn last(&self, project: &str) -> Option<Arc<ProjectSettings>> {
        self.projects().get(project).cloned()
    }

    /// The connector key with this fingerprint as remembered. It is accepted only once
    /// [`Self::current`] gives settings of its project that still hold it.
    pub(crate) fn key(&self, fingerprint: &[u8]) -> Option<RememberedKey> {
        self.projects().iter().find_map(|(project, settings)| {
            settings.key(fingerprint).map(|key| RememberedKey {
                project: project.clone(),
                key: key.clone(),
                default: settings.default,
            })
        })
    }

    /// The settings of `project` as they stand on `connection`: those remembered when its
    /// version is still theirs, which one read says, and else read again and remembered.
    /// `None` when no project has the name.
    ///
    /// Call it in the check-in's own transaction, under the project's turn, which no change
    /// of the project runs beside. The version is read first, so what is read after it is
    /// never older than the version it is remembered under, and once more after, as a write
    /// that takes no turn, such as one made by hand, may come between: what was read then
    /// is used and not remembered.
    pub(crate) async fn current(
        &self,
        connection: &mut AnyConnection,
        project: &str,
    ) -> Result<Option<Arc<ProjectSettings>>, sqlx::Error> {
        let Some(now) = version(connection, project).await? else {
            self.projects().remove(project);
            return Ok(None);
        };
        if let Some(last) = self.last(project)
            && last.version == now
        {
            return Ok(Some(last));
        }
        let read = Arc::new(ProjectSettings::read(connection, project, now).await?);
        if version(connection, project).await?.as_ref() == Some(&read.version) {
            self.projects().insert(project.to_owned(), read.clone());
        }
        Ok(Some(read))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::database::{self, Location, Pool, Turn};

    /// The tables a project's settings are read from, each with the columns a write may
    /// change with no new version, since nothing here reads them.
    const WATCHED: &[(&str, &[&str])] = &[
        (
            "projects",
            &[
                "created_at",
                "templates_required",
                "outdated_through",
                "settings_version",
            ],
        ),
        (
            "flags",
            &[
                "description",
                "created_at",
                "state_since",
                "declared",
                "template",
            ],
        ),
        ("flag_limits", &[]),
        ("settings", &[]),
        ("disabled_flags", &[]),
        ("frozen_flags", &[]),
        ("groups", &[]),
        ("group_conditions", &[]),
        ("standing_exclusions", &[]),
        ("field_definitions", &[]),
        (
            "api_keys",
            &[
                "created_by",
                "created_at",
                "role",
                "system_admin",
                "last_used_at",
            ],
        ),
    ];

    /// A write of a watched table with no trigger, and why it changes no device's set.
    const NO_TRIGGER: &[(&str, &str)] = &[
        // No key or device can be in a project before it is there.
        ("projects", "delete"),
        // A group nothing uses, which no setting or standing exclusion can name yet.
        ("groups", "insert"),
    ];

    /// The tables of what belongs to one device, read at each check-in.
    const OF_A_DEVICE: &[&str] = &[
        "settings",
        "device_fields",
        "group_devices",
        "frozen_devices",
    ];

    /// A migrated database, on PostgreSQL when `IOF_TEST_POSTGRES` is set. This crate's own
    /// tests cannot use the support crate, whose `Pool` is another build's.
    async fn migrated(dir: &tempfile::TempDir) -> Location {
        let location = match std::env::var("IOF_TEST_POSTGRES") {
            Err(_) => Location::Sqlite(dir.path().join("iof.db")),
            Ok(server) => {
                let server = server.trim_end_matches('/');
                let name = dir.path().file_name().unwrap().to_str().unwrap();
                let name = format!("iof_{}", hex::encode(name));
                let admin = Location::Postgres(format!("{server}/postgres"));
                let mut admin = database::open(admin).await.unwrap();
                sqlx::raw_sql(sqlx::AssertSqlSafe(format!("CREATE DATABASE {name}")))
                    .execute(&mut admin)
                    .await
                    .unwrap();
                Location::Postgres(format!("{server}/{name}"))
            }
        };
        database::migrate(&location).await.unwrap();
        location
    }

    async fn run(connection: &mut AnyConnection, sql: &str) {
        let bytes = if database::is_postgres(connection) {
            "decode(repeat('00', 32), 'hex')"
        } else {
            "zeroblob(32)"
        };
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql.replace("BYTES", bytes)))
            .execute(connection)
            .await
            .unwrap_or_else(|error| panic!("{sql}: {error}"));
    }

    async fn now(connection: &mut AnyConnection, project: &str) -> String {
        version(connection, project).await.unwrap().unwrap()
    }

    /// The words after `FROM` and `JOIN` in this module's queries: a table read here that
    /// is in neither list fails, so nothing is remembered that no trigger watches.
    #[test]
    fn every_table_read_is_watched_or_a_devices_own() {
        let source = include_str!("project_settings.rs");
        let read = source.split("mod tests").next().unwrap();
        let (settings, own) = read.split_once("impl Own {").unwrap();
        let tables = |text: &'static str| -> BTreeSet<&'static str> {
            let words: Vec<&str> = text.split_whitespace().collect();
            words
                .windows(2)
                .filter(|pair| matches!(pair[0], "FROM" | "JOIN" | "\"FROM"))
                .map(|pair| pair[1])
                .collect()
        };
        let watched: BTreeSet<&str> = WATCHED.iter().map(|(table, _)| *table).collect();

        assert_eq!(tables(settings), watched);
        assert_eq!(tables(own), OF_A_DEVICE.iter().copied().collect());
    }

    /// A migration that makes a watched table again without its triggers, as SQLite's have
    /// to, or gives one a column no trigger watches, fails here.
    #[tokio::test]
    async fn every_write_of_a_watched_table_has_a_trigger_for_every_column() {
        let dir = tempfile::tempdir().unwrap();
        let mut connection = database::open(migrated(&dir).await).await.unwrap();
        let postgres = database::is_postgres(&connection);
        for (table, unread) in WATCHED {
            for operation in ["insert", "update", "delete"] {
                if NO_TRIGGER.contains(&(table, operation))
                    || (postgres && (*table, operation) == ("projects", "insert"))
                {
                    continue;
                }
                let trigger = format!("settings_version_{table}_{operation}");
                let found: Option<String> = sqlx::query_scalar(if postgres {
                    "SELECT pg_get_triggerdef(oid) FROM pg_trigger
                     WHERE tgname = $1 AND tgrelid = to_regclass($2)"
                } else {
                    "SELECT sql FROM sqlite_schema
                     WHERE type = 'trigger' AND name = $1 AND tbl_name = $2"
                })
                .bind(&trigger)
                .bind(*table)
                .fetch_optional(&mut connection)
                .await
                .unwrap();
                let definition = found.unwrap_or_else(|| panic!("{trigger} is missing"));
                if operation != "update" {
                    continue;
                }
                let columns: Vec<String> = sqlx::query_scalar(if postgres {
                    "SELECT column_name::text FROM information_schema.columns
                     WHERE table_schema = current_schema() AND table_name = $1"
                } else {
                    "SELECT name FROM pragma_table_info($1)"
                })
                .bind(*table)
                .fetch_all(&mut connection)
                .await
                .unwrap();
                // Without a list, every column's update fires it.
                let watched: Option<Vec<&str>> = definition
                    .split_once("UPDATE OF ")
                    .and_then(|(_, rest)| rest.split_once(" ON "))
                    .map(|(list, _)| list.split(", ").collect());
                for column in columns {
                    let is_watched = watched
                        .as_ref()
                        .is_none_or(|watched| watched.contains(&column.as_str()));
                    assert!(
                        is_watched || unread.contains(&column.as_str()),
                        "{table}.{column} is neither watched nor listed as not read"
                    );
                }
            }
        }
    }

    /// The rows the writes below start from.
    const BASE: &str = "
        INSERT INTO flags (name, created_at) VALUES ('f', 1), ('g', 1);
        INSERT INTO devices (id, first_check_in, last_check_in) VALUES ('d', 1, 1);
        INSERT INTO groups (name, created_at) VALUES ('used', 1), ('unused', 1);
        INSERT INTO field_definitions (project, target, name, created_at)
            VALUES ('default', 'device', 'site', 1);
        INSERT INTO settings (flag, scope, scope_id, value) VALUES ('f', 'group', 'used', 'on');
        INSERT INTO api_keys (name, kind, fingerprint, created_by, created_at)
            VALUES ('c', 'connector', BYTES, 'test', 1);";

    /// Each kind of write gives the project a new version, and none of what a check-in
    /// writes, or of what belongs to one device, does: check-ins would wait for each other.
    #[tokio::test]
    async fn a_write_gives_a_new_version_when_it_changes_what_is_remembered() {
        let dir = tempfile::tempdir().unwrap();
        let mut connection = database::open(migrated(&dir).await).await.unwrap();
        run(&mut connection, BASE).await;
        for (sql, changes) in [
            (
                "INSERT INTO disabled_flags (flag, disabled_by, disabled_at) VALUES ('f', 'a', 1)",
                true,
            ),
            ("DELETE FROM disabled_flags", true),
            (
                "INSERT INTO flag_limits (flag, kind, value) VALUES ('f', 'hardware', 'B')",
                true,
            ),
            ("UPDATE flag_limits SET value = 'C'", true),
            ("DELETE FROM flag_limits", true),
            (
                "INSERT INTO settings (flag, scope, scope_id, value) VALUES ('f', 'all', '', 'on')",
                true,
            ),
            (
                "UPDATE settings SET value = 'off' WHERE scope = 'all'",
                true,
            ),
            ("DELETE FROM settings WHERE scope = 'all'", true),
            (
                "INSERT INTO frozen_flags (project, flag, number, frozen_by, frozen_at)
                  VALUES ('default', 'f', 1, 'a', 1)",
                true,
            ),
            ("DELETE FROM frozen_flags", true),
            ("UPDATE flags SET state = 'kept' WHERE name = 'g'", true),
            (
                "INSERT INTO group_conditions (group_name, position, name, op, operands)
                  VALUES ('used', 1, 'site', 'equals', '[\"oslo\"]')",
                true,
            ),
            ("UPDATE group_conditions SET operands = '[\"rome\"]'", true),
            ("UPDATE groups SET match_any = 1 WHERE name = 'used'", true),
            ("DELETE FROM group_conditions", true),
            (
                "INSERT INTO standing_exclusions (project, group_name, why, added_by, added_at)
                  VALUES ('default', 'unused', 'w', 'a', 1)",
                true,
            ),
            ("DELETE FROM standing_exclusions", true),
            ("UPDATE field_definitions SET must_be_known = 1", true),
            ("UPDATE api_keys SET revoked_at = 1", true),
            // A flag's settings go with it.
            ("DELETE FROM flags WHERE name = 'f'", true),
            // What check-ins write.
            ("UPDATE flags SET declared = 1", false),
            ("UPDATE api_keys SET last_used_at = 1", false),
            (
                "INSERT INTO groups (name, created_at, made_by) VALUES ('site=x', 1, 'site')",
                false,
            ),
            (
                "INSERT INTO group_conditions (group_name, position, name, op, operands)
                  VALUES ('site=x', 1, 'site', 'equals', '[\"x\"]')",
                false,
            ),
            ("UPDATE devices SET last_check_in = 2", false),
            // What belongs to one device.
            (
                "INSERT INTO settings (flag, scope, scope_id, value) VALUES ('g', 'device', 'd', 'on')",
                false,
            ),
            ("DELETE FROM settings WHERE scope = 'device'", false),
            (
                "INSERT INTO group_devices (group_name, device_id) VALUES ('used', 'd')",
                false,
            ),
            (
                "INSERT INTO device_fields (device_id, name, value) VALUES ('d', 'site', 'x')",
                false,
            ),
        ] {
            let before = now(&mut connection, "default").await;
            run(&mut connection, sql).await;
            let after = now(&mut connection, "default").await;
            assert_eq!(before != after, changes, "{sql}");
        }
    }

    async fn pool() -> (tempfile::TempDir, Pool) {
        let dir = tempfile::tempdir().unwrap();
        let location = migrated(&dir).await;
        let mut connection = database::open(&location).await.unwrap();
        run(&mut connection, BASE).await;
        (dir, database::pool(&location).await.unwrap())
    }

    async fn current(pool: &Pool) -> Arc<ProjectSettings> {
        let mut transaction = pool.begin(Turn::Shared("default")).await.unwrap();
        pool.remembered()
            .current(&mut transaction, "default")
            .await
            .unwrap()
            .unwrap()
    }

    #[tokio::test]
    async fn unchanged_settings_are_not_read_again_and_a_change_is_read_once() {
        let (_dir, pool) = pool().await;
        let first = current(&pool).await;
        let again = current(&pool).await;
        let mut change = pool.begin(Turn::Change("default")).await.unwrap();
        run(&mut change, "UPDATE flags SET state = 'kept'").await;
        change.commit().await.unwrap();
        let changed = current(&pool).await;

        assert!(Arc::ptr_eq(&first, &again));
        assert_eq!(first.flags[0].closed, None);
        assert_eq!(changed.flags[0].closed, Some(Outcome::Kept));
        assert!(Arc::ptr_eq(&changed, &current(&pool).await));
    }

    /// Settings read in a transaction that is then rolled back were never the project's, and
    /// no later version is taken for theirs.
    #[tokio::test]
    async fn a_change_rolled_back_leaves_nothing_a_later_version_is_taken_for() {
        let (_dir, pool) = pool().await;
        let before = current(&pool).await;
        let mut change = pool.begin(Turn::Change("default")).await.unwrap();
        run(&mut change, "UPDATE flags SET state = 'kept'").await;
        let within = pool
            .remembered()
            .current(&mut change, "default")
            .await
            .unwrap()
            .unwrap();
        change.rollback().await.unwrap();
        let mut change = pool.begin(Turn::Change("default")).await.unwrap();
        run(&mut change, "UPDATE flags SET state = 'dropped'").await;
        change.commit().await.unwrap();

        let after = current(&pool).await;

        assert_eq!(before.flags[0].closed, None);
        assert_eq!(within.flags[0].closed, Some(Outcome::Kept));
        assert_eq!(after.flags[0].closed, Some(Outcome::Dropped));
    }

    /// Two savepoints of one transaction, the first rolled back: the second's change still
    /// gives a new version, which PostgreSQL gives once for each transaction.
    #[tokio::test]
    async fn a_change_after_a_savepoint_rolled_back_still_gives_a_new_version() {
        let (_dir, pool) = pool().await;
        let before = current(&pool).await;
        let mut change = pool.begin(Turn::Change("default")).await.unwrap();
        run(
            &mut change,
            "SAVEPOINT one; UPDATE flags SET state = 'kept'; ROLLBACK TO one;
             UPDATE flags SET state = 'dropped'",
        )
        .await;
        change.commit().await.unwrap();

        let after = current(&pool).await;

        assert_eq!(before.flags[0].closed, None);
        assert_eq!(after.flags[0].closed, Some(Outcome::Dropped));
    }

    /// Who the groups hold, which flags a missing field keeps off and whether a standing
    /// exclusion holds the device, as worked out here and as the database's views and the
    /// queries of the operator API say, over projects and devices made at random.
    #[tokio::test]
    async fn a_devices_groups_are_those_the_database_gives() {
        /// Numbers that differ from each other, the same in each run.
        struct Numbers(u64);
        impl Numbers {
            fn below(&mut self, end: usize) -> usize {
                self.0 = self
                    .0
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1);
                usize::try_from((self.0 >> 33) % end as u64).unwrap()
            }
            fn of<'a>(&mut self, list: &[&'a str]) -> &'a str {
                list[self.below(list.len())]
            }
        }
        const VALUES: &[&str] = &[
            "1.0.0",
            "1.2",
            "1.10.0",
            "2.0.0-rc.1",
            "2.0.0",
            "oslo",
            "osl",
            "Oslo",
            "1.0.0+b",
            "%",
        ];
        const VERSIONS: &[&str] = &["1.0.0", "1.2", "1.10.0", "2.0.0-rc.1", "2.0.0"];
        let mut numbers = Numbers(760);
        let dir = tempfile::tempdir().unwrap();
        let mut connection = database::open(migrated(&dir).await).await.unwrap();
        run(
            &mut connection,
            "INSERT INTO field_definitions (project, target, name, created_at, must_be_known)
                 VALUES ('default', 'device', 'a', 1, 1), ('default', 'device', 'b', 1, 0);
             INSERT INTO flags (name, created_at) VALUES ('f', 1), ('g', 1), ('h', 1)",
        )
        .await;
        for group in 0..40 {
            let any = numbers.below(2);
            let mut sql = format!(
                "INSERT INTO groups (name, created_at, match_any) VALUES ('g{group}', 1, {any});"
            );
            for position in 0..numbers.below(4) {
                let field = numbers.of(&["'a'", "'b'", "NULL"]);
                let op = if field == "NULL" {
                    numbers.of(&["at_least", "below", "range"])
                } else {
                    numbers.of(&[
                        "equals",
                        "not_equals",
                        "in",
                        "not_in",
                        "starts_with",
                        "at_least",
                        "below",
                        "range",
                    ])
                };
                let from = match op {
                    "at_least" | "below" | "range" => VERSIONS,
                    _ => VALUES,
                };
                let first = numbers.of(from);
                let operands = match op {
                    "in" | "not_in" | "starts_with" | "range" => {
                        format!("[\"{first}\",\"{}\"]", numbers.of(from))
                    }
                    _ => format!("[\"{first}\"]"),
                };
                sql += &format!(
                    "INSERT INTO group_conditions (group_name, position, name, op, operands)
                         VALUES ('g{group}', {position}, {field}, '{op}', '{operands}');"
                );
            }
            // Some groups are used by nothing.
            if group % 5 != 0 {
                let (flag, value) = (
                    numbers.of(&["f", "g", "h"]),
                    numbers.of(&["on", "off", "40%", "100%"]),
                );
                sql += &format!(
                    "INSERT INTO settings (flag, scope, scope_id, value)
                         VALUES ('{flag}', 'group', 'g{group}', '{value}');"
                );
            }
            if group % 20 == 1 {
                sql += &format!(
                    "INSERT INTO standing_exclusions (project, group_name, why, added_by, added_at)
                         VALUES ('default', 'g{group}', 'w', 'a', 1);"
                );
            }
            run(&mut connection, &sql).await;
        }
        let mut firmware = Vec::new();
        for device in 0..60 {
            let version = (numbers.below(5) > 0).then(|| numbers.of(VALUES));
            let quoted = version.map_or("NULL".to_owned(), |version| format!("'{version}'"));
            let mut sql = format!(
                "INSERT INTO devices (id, first_check_in, last_check_in, firmware_version)
                     VALUES ('d{device}', 1, 1, {quoted});"
            );
            for field in ["a", "b"] {
                if numbers.below(3) > 0 {
                    let value = numbers.of(VALUES);
                    sql += &format!(
                        "INSERT INTO device_fields (device_id, name, value)
                             VALUES ('d{device}', '{field}', '{value}');"
                    );
                }
            }
            sql += &format!(
                "INSERT INTO group_devices (group_name, device_id) VALUES ('g{}', 'd{device}');",
                numbers.below(40)
            );
            run(&mut connection, &sql).await;
            firmware.push(version);
        }
        let settings = Remembered::default()
            .current(&mut connection, "default")
            .await
            .unwrap()
            .unwrap();

        let mut held = 0;
        for (device, firmware) in firmware.into_iter().enumerate() {
            let device = format!("d{device}");
            let own = Own::read(&mut connection, "default", &device)
                .await
                .unwrap();
            let holding = settings.holding(&own, firmware);
            let used: Vec<String> = sqlx::query_scalar(
                "SELECT group_name FROM group_members WHERE project = 'default' AND device_id = $1
                     AND group_name IN (SELECT scope_id FROM settings WHERE scope = 'group'
                         UNION SELECT group_name FROM standing_exclusions)",
            )
            .bind(&device)
            .fetch_all(&mut connection)
            .await
            .unwrap();
            let used: BTreeSet<&str> = used.iter().map(String::as_str).collect();
            let uses = |group: &&str| {
                settings.standing.iter().any(|one| one == group)
                    || settings
                        .flags
                        .iter()
                        .any(|flag| flag.groups.iter().any(|(one, _)| one == group))
            };
            assert_eq!(
                holding
                    .iter()
                    .copied()
                    .filter(uses)
                    .collect::<BTreeSet<_>>(),
                used,
                "the groups of {device}"
            );
            held += used.len();
            let missing = crate::must_know::held(&mut connection, "default", &device)
                .await
                .unwrap();
            for flag in &settings.flags {
                assert_eq!(
                    settings.missing_field(flag, &own),
                    missing.contains(&flag.name),
                    "{} of {device}",
                    flag.name
                );
            }
            let standing = crate::standing::holding(&mut connection, "default", &device)
                .await
                .unwrap();
            assert_eq!(settings.excluded(&holding), standing.is_some(), "{device}");
        }
        assert!(held > 60, "only {held} memberships were compared");
    }
}
