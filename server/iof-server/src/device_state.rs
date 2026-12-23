//! What a check-in reads that belongs to its device, all in one statement, and so as it was
//! at one moment. See "What happens at a check-in" in `design/server.md`.
//!
//! A project may have as much of it as it has devices, so no copy remembers it. The version
//! of the project's settings is read with it, so a copy that remembers the settings of that
//! version has all that decides the device's flag set, as it was at that moment.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use sqlx::{AnyConnection, Row};

use iof_protocol::flag_set::Protocol;
use iof_protocol::report::RefusalReason;

use crate::database::{self, Bit, Pool, is_postgres};
use crate::reports;

/// A device as a check-in reads it.
#[derive(Debug)]
pub(crate) struct DeviceState {
    pub id: String,
    /// The version of its project's settings.
    pub settings_version: String,
    /// The digest of the report last recorded.
    pub report_digest: Option<Vec<u8>>,
    /// Whether a report of it is on record.
    pub has_reported: bool,
    pub firmware_version: Option<String>,
    pub hardware_revision: Option<String>,
    /// The protocol version it last reported, or the first before any report.
    pub protocol: Protocol,
    pub key_ids: Option<Vec<u64>>,
    pub held_set: Option<u64>,
    /// The names of the flags it declares.
    pub declared: HashSet<String>,
    /// IoF asks it for a full report in its next flag set.
    pub full_report_requested: bool,
    /// The last set built for it.
    pub set: Option<Stored>,
    pub own: Own,
}

/// The last set built for a device.
#[derive(Debug)]
pub(crate) struct Stored {
    pub number: i64,
    /// The hash of the set as built, numbered 0.
    pub content_hash: Vec<u8>,
    pub bytes: Vec<u8>,
    pub key_id: i64,
    pub refusal: Option<String>,
}

impl Stored {
    /// Refused for a reason other than its signature. A refusal on signature names set 0,
    /// which anyone who can write to the device link can cause, so it does not stop the
    /// set being offered.
    pub(crate) fn refused(&self) -> bool {
        self.refusal
            .as_deref()
            .is_some_and(|reason| reason != reports::refusal_text(RefusalReason::Signature))
    }
}

/// What of the project's settings, and of the flags' states, is the device's own.
#[derive(Debug, Default)]
pub(crate) struct Own {
    /// Its own setting for each flag that has one, as stored.
    pub settings: HashMap<String, String>,
    /// Its values of custom fields.
    pub fields: HashMap<String, String>,
    /// Those of its fields whose value someone other than the field's source gave.
    pub given: HashSet<String>,
    /// Those of its fields that made the group named for the value it has.
    pub made: HashSet<String>,
    /// The groups that list it.
    pub listed: HashSet<String>,
    /// The freezes that keep it, each by its flag and number.
    pub kept: HashSet<(String, i64)>,
    /// The flags IoF knows it reverted or an operator retries on it, each with the revert
    /// number the retry clears, if there is a retry.
    pub reverted: HashMap<String, Option<u64>>,
}

/// A row of what is the device's own: its kind, a name, and a value and a number of some.
type OwnRow = (String, String, Option<String>, Option<i64>);

impl Own {
    fn of(rows: Vec<OwnRow>) -> Self {
        let mut own = Self::default();
        for (kind, name, value, number) in rows {
            match (kind.as_str(), value) {
                ("setting", Some(value)) => {
                    own.settings.insert(name, value);
                }
                ("field", Some(value)) => {
                    if number == Some(1) {
                        own.given.insert(name.clone());
                    }
                    own.fields.insert(name, value);
                }
                ("made", _) => {
                    own.made.insert(name);
                }
                ("listed", _) => {
                    own.listed.insert(name);
                }
                ("kept", _) => own.kept.extend(number.map(|number| (name, number))),
                ("reverted", _) => {
                    own.reverted
                        .insert(name, number.map(|number| number as u64));
                }
                (kind, _) => unreachable!("the statement gives no row of kind {kind:?}"),
            }
        }
        own
    }
}

/// The statement, on SQLite and on PostgreSQL. The rows of what is the device's own come as
/// one JSON list, so its record and its set, whose bytes may be long, come once.
static STATEMENTS: LazyLock<[String; 2]> = LazyLock::new(|| {
    [
        "json_group_array(json_array(kind, name, value, number))",
        "json_agg(json_build_array(kind, name, value, number))::text",
    ]
    .map(|list| {
        format!(
            "SELECT p.settings_version, d.report_digest, d.report_sequence, d.firmware_version,
                 d.hardware_revision, d.protocol_major, d.protocol_minor, d.key_ids, d.held_set,
                 d.declared_flags, d.full_report_requested,
                 s.number, s.content_hash, s.bytes, s.key_id, s.refusal_reason,
                 (SELECT {list} FROM (
                     SELECT 'setting' AS kind, flag AS name, value AS value,
                         CAST(NULL AS BIGINT) AS number
                     FROM settings WHERE project = $1 AND scope = 'device' AND scope_id = $2
                     UNION ALL SELECT 'field', name, value,
                         CASE WHEN given_by IS NULL THEN 0 ELSE 1 END
                     FROM device_fields WHERE project = $1 AND device_id = $2
                     UNION ALL SELECT 'made', f.name, NULL, NULL
                     FROM device_fields f
                     JOIN groups g ON g.project = f.project AND g.made_by = f.name
                         AND g.name = f.name || '=' || f.value
                     WHERE f.project = $1 AND f.device_id = $2
                     UNION ALL SELECT 'listed', group_name, NULL, NULL
                     FROM group_devices WHERE project = $1 AND device_id = $2
                     UNION ALL SELECT 'kept', flag, NULL, number
                     FROM frozen_devices WHERE project = $1 AND device_id = $2
                     UNION ALL SELECT 'reverted', f.flag, NULL, r.revert_number
                     FROM device_flags f
                     LEFT JOIN retries r ON r.project = f.project
                         AND r.device_id = f.device_id AND r.flag = f.flag
                     WHERE f.project = $1 AND f.device_id = $2 AND (f.state = 'reverted'
                         OR f.revert_number IS NOT NULL OR r.revert_number IS NOT NULL)
                 ) own) AS own
             FROM projects p
             JOIN devices d ON d.project = p.name
             LEFT JOIN device_sets s ON s.project = d.project AND s.device_id = d.id
             WHERE p.name = $1 AND d.id = $2"
        )
    })
});

/// Reads `device_id` of `project`, or `None` when the project has no such device.
pub(crate) async fn read(
    connection: &mut AnyConnection,
    project: &str,
    device_id: &str,
) -> Result<Option<DeviceState>, sqlx::Error> {
    let statement: &'static str = &STATEMENTS[usize::from(is_postgres(connection))];
    let Some(row) = sqlx::query(statement)
        .bind(project)
        .bind(device_id)
        .fetch_optional(connection)
        .await?
    else {
        return Ok(None);
    };
    let major: Option<i64> = row.get("protocol_major");
    let minor: Option<i64> = row.get("protocol_minor");
    let key_ids: Option<String> = row.get("key_ids");
    let declared: Option<String> = row.get("declared_flags");
    let declared: Vec<(String, bool)> = declared.map_or_else(Vec::new, |text| {
        serde_json::from_str(&text).expect("declared flags are JSON")
    });
    let own: Option<String> = row.get("own");
    let own = own.map_or_else(Vec::new, |text| {
        serde_json::from_str(&text).expect("the statement gives JSON")
    });
    let number: Option<i64> = row.get("number");
    Ok(Some(DeviceState {
        id: device_id.to_owned(),
        settings_version: row.get("settings_version"),
        report_digest: row.get("report_digest"),
        has_reported: row.get::<Option<i64>, _>("report_sequence").is_some(),
        firmware_version: row.get("firmware_version"),
        hardware_revision: row.get("hardware_revision"),
        protocol: Protocol::of_reported(major.zip(minor).map(|(a, b)| (a as u64, b as u64))),
        key_ids: key_ids.map(|text| serde_json::from_str(&text).expect("key IDs are JSON")),
        held_set: row.get::<Option<i64>, _>("held_set").map(|n| n as u64),
        declared: declared.into_iter().map(|(name, _)| name).collect(),
        full_report_requested: row.get::<Bit, _>("full_report_requested").0,
        set: number.map(|number| Stored {
            number,
            content_hash: row.get("content_hash"),
            bytes: row.get("bytes"),
            key_id: row.get("key_id"),
            refusal: row.get("refusal_reason"),
        }),
        own: Own::of(own),
    }))
}

/// As [`read`], outside a transaction, on a connection of [`Pool::reading`] within the
/// request's budget: one statement, and no other round trip for the caller to wait for.
///
/// Outside a transaction no `statement_timeout` bounds a statement, and setting one would
/// take another. So past the budget this stops waiting, and the connection is lent again
/// only once the statement has ended. A connection found broken is put aside and the read
/// made on another, as a transaction is begun again.
pub(crate) async fn read_alone(
    pool: &Pool,
    project: &str,
    device_id: &str,
) -> Result<Option<DeviceState>, sqlx::Error> {
    let mut tries = pool.serving_tries();
    loop {
        let mut connection = pool.reading().await?;
        match database::bounded(read(&mut connection, project, device_id)).await {
            Err(error) if tries > 0 && database::is_broken(&error) => tries -= 1,
            read => return read,
        }
    }
}
