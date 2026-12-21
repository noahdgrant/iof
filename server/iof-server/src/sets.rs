//! A check-in and the flag set it returns. See "What happens at a check-in" in
//! `design/server.md`.
//!
//! A set is built and signed only when the content resolution gives differs from the
//! content of the last set built for the device, or when a full report is requested and
//! that set cannot deliver it (IOF-19, IOF-126). The last set is returned at each
//! check-in until the device reports holding or refusing it (IOF-113). A set signed with
//! a key the device's report leaves out is signed again with one it holds (IOF-135).
//!
//! A set is written in the protocol version the device last reported, `[1, 0]` before any
//! report: names for version 1, identifiers for version 2 (IOF-252), and range ends of any
//! number of numbers from `[2, 1]` (IOF-98). See
//! `design/protocol/decisions/2026-12-09-flag-identifiers.md` and
//! `requirements/iof/decisions/2026-12-16-dotted-versions.md`.

use std::collections::{HashMap, HashSet};

use sha2::{Digest, Sha256};
use sqlx::{AnyConnection, AnyPool, Row};

use iof_protocol::flag_set::{self, FlagSet, Limit, Protocol, Version};
use iof_protocol::report::{RefusalReason, Report};

use crate::connector_fields;
use crate::database::Bit;
use crate::field_source::{self, Answer, Call};
use crate::made_groups::{self, Through};
use crate::must_know;
use crate::plugins::{FieldSource, Plugins};
use crate::reports::{self, ApplyError, Device};
use crate::resolve::{Inputs, Resolution, closed, group_setting_for, resolve, setting_for};
use crate::signer::Signer;
use crate::standing;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckInError {
    /// The report can never be applied, such as one naming another device. The connector
    /// drops it.
    Invalid(String),
    Database(String),
}

impl From<ApplyError> for CheckInError {
    fn from(error: ApplyError) -> Self {
        match error {
            ApplyError::Invalid(message) => Self::Invalid(message),
            ApplyError::Database(message) => Self::Database(message),
        }
    }
}

impl From<sqlx::Error> for CheckInError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error.to_string())
    }
}

/// The last set built for a device.
struct Stored {
    number: i64,
    /// The hash of the set as built, numbered 0: see `content_hash`.
    content_hash: Vec<u8>,
    bytes: Vec<u8>,
    key_id: i64,
    /// Refused for a reason other than its signature. A refusal on signature names set 0,
    /// which anyone who can write to the device link can cause, so it does not stop the
    /// set being offered.
    refused: bool,
}

/// The hash `device_sets` keeps of a set: SHA-256 of its payload numbered 0, in the
/// protocol version it was built in. The request for a full report is in it, so comparing the hashes of the same content with and
/// without the request tells both whether the content changed and whether the stored set
/// asks for a full report.
fn content_hash(set: &FlagSet, protocol: Protocol, full_report: bool) -> Vec<u8> {
    let unnumbered = FlagSet {
        protocol,
        number: 0,
        full_report,
        ..set.clone()
    };
    Sha256::digest(flag_set::encode(&unnumbered)).to_vec()
}

/// The protocol versions before `protocol`, every one of which its agent reads.
fn earlier(protocol: Protocol) -> &'static [Protocol] {
    match protocol {
        Protocol::V1 => &[],
        Protocol::V2 => &[Protocol::V1],
        Protocol::V2_1 => &[Protocol::V1, Protocol::V2],
    }
}

impl Stored {
    /// Whether the device reported its keys and they leave out the one this set is signed
    /// with, so it would refuse the set on signature (IOF-135).
    fn signed_with_a_key_not_held(&self, device: &Device) -> bool {
        device
            .key_ids
            .as_ref()
            .is_some_and(|held| !held.iter().any(|&id| id as i64 == self.key_id))
    }
}

/// The set to return: the stored one, unless the device reported holding or refusing it,
/// or it is signed with a key the device does not hold.
fn offered(stored: Option<Stored>, device: &Device) -> Option<Vec<u8>> {
    stored.and_then(|stored| {
        let held = device.held_set == Some(stored.number as u64);
        let sendable = !held && !stored.refused && !stored.signed_with_a_key_not_held(device);
        sendable.then_some(stored.bytes)
    })
}

/// A set to sign: decided and numbered, with no signature yet.
struct Pending {
    set: FlagSet,
    hash: Vec<u8>,
    key_ids: Option<Vec<u64>>,
}

/// Serves one check-in from `device_id` of `project`, which the connector's key decides, at `now` (Unix milliseconds), with the report it
/// carries: applies the report, resolves the device, builds and signs a set if the
/// content changed or a full report is requested that the stored set cannot deliver, and
/// returns the device's set unless it reported holding or refusing it.
///
/// A connection is taken from the pool only to read and write the database, never while the signer is called,
/// so a slow or failing signer does not hold up other requests. Applying the report,
/// deciding and numbering the set is one transaction; storing the signed set is another,
/// which keeps the device's set as it is if another check-in decided later and stored a
/// set meanwhile.
///
/// `signer` is the project's own, since no two projects share a key (IOF-190). A project
/// with none configured builds no set, and its devices keep their flags.
///
/// When the signer fails, the report is still recorded and the last set built is served
/// as if nothing had changed; the change waits for a later check-in. The failure is
/// written on stderr. A number reserved for the set that was not built is skipped.
pub async fn check_in(
    database: &AnyPool,
    signer: Option<&Signer>,
    project: &str,
    device_id: &str,
    report: Option<&Report>,
    now: i64,
) -> Result<Option<Vec<u8>>, CheckInError> {
    let through = Through::UNNAMED;
    check_in_with_fields(
        database, None, signer, project, device_id, report, None, through, now,
    )
    .await
}

/// Serves a check-in as `check_in` does, which also carries `fields`, the values the
/// connector gives for the fields it sets (IOF-348). They are applied with the report,
/// whether or not it is applied as new, and before the set is decided, so the set follows
/// them. `None` keeps the device's values. The groups the device's values of a field that
/// makes groups need are made then too, and the change log names `through` for them.
///
/// With `plugins`, a project whose field source is on and that has fields a plugin sets
/// has the source asked for them (IOF-339): the report and the connector's values are
/// applied, the database is let go while the plugin answers, and the answer is stored in
/// the transaction that decides the set, so the set follows it. A device removed meanwhile
/// drops the answer. No answer keeps the device's values (IOF-342).
#[allow(clippy::too_many_arguments)]
pub async fn check_in_with_fields(
    database: &AnyPool,
    plugins: Option<&Plugins>,
    signer: Option<&Signer>,
    project: &str,
    device_id: &str,
    report: Option<&Report>,
    fields: Option<&serde_json::Value>,
    through: Through<'_>,
    now: i64,
) -> Result<Option<Vec<u8>>, CheckInError> {
    let mut supplying = match plugins {
        Some(plugins) => Supplying::Ask(plugins.calls().begin(device_id, now)),
        None => Supplying::Done,
    };
    let mut attempt = 1;
    loop {
        let decided = {
            let mut connection = acquire(database).await?;
            let given = Given {
                report,
                fields,
                through,
            };
            decide(
                &mut connection,
                project,
                device_id,
                given,
                &mut supplying,
                now,
            )
            .await?
        };
        let Some((stored, device, pending)) = decided else {
            // The database is let go while the field source answers.
            let asking = std::mem::replace(&mut supplying, Supplying::Done);
            if let (Supplying::Asking(source, question, call), Some(plugins)) = (asking, plugins) {
                let answer = field_source::ask(plugins, source, project, question, call).await;
                supplying = Supplying::Answered(answer);
            }
            continue;
        };
        let Some(pending) = pending else {
            return Ok(offered(stored, &device));
        };
        let signed = match signer {
            Some(signer) => sign(signer, &pending).await,
            None => Err(format!("the project {project:?} has no signer configured")),
        };
        let signed = match signed {
            Ok(signed) => signed,
            Err(error) => {
                eprintln!(
                    "iof-server: cannot build a flag set for device {device_id:?} of project \
                     {project:?}: {error}"
                );
                return Ok(offered(stored, &device));
            }
        };
        let mut connection = acquire(database).await?;
        if store(&mut connection, project, &pending, &signed).await? {
            return Ok(Some(signed.0));
        }
        let stored = self::stored(&mut connection, project, device_id).await?;
        let overtaken = stored
            .as_ref()
            .is_some_and(|stored| stored.number > pending.set.number as i64);
        if !overtaken && attempt < ATTEMPTS {
            // A flag was frozen after this set was decided, so it may turn the flag on for a
            // device the freeze leaves out: decide again.
            attempt += 1;
            continue;
        }
        // Another check-in decided later and stored its set: offer that one.
        let device = reports::device(&mut connection, project, device_id)
            .await
            .map_err(CheckInError::Database)?;
        return Ok(device.and_then(|device| offered(stored, &device)));
    }
}

/// What a check-in carries: the device's report and the connector's field values.
#[derive(Clone, Copy)]
struct Given<'a> {
    report: Option<&'a Report>,
    fields: Option<&'a serde_json::Value>,
    through: Through<'a>,
}

/// Where a check-in is with its project's field source.
enum Supplying {
    /// To be asked, if the project has one, once the report and the connector's values are
    /// applied.
    Ask(Call),
    /// To be asked now, with this question, the report and the connector's values applied
    /// and the database let go.
    Asking(FieldSource, (String, i64), Call),
    /// It answered, about the device as it was then.
    Answered(Answer),
    /// Nothing to ask, or the answer was dropped: each later attempt applies the report as
    /// a check-in with no field source does.
    Done,
}

/// Applies the report and the connector's values of a check-in.
async fn apply(
    connection: &mut AnyConnection,
    project: &str,
    device_id: &str,
    given: Given<'_>,
    now: i64,
) -> Result<(), CheckInError> {
    reports::apply(connection, project, device_id, given.report, now).await?;
    if let Some(fields) = given.fields {
        connector_fields::apply(connection, project, device_id, fields, now).await?;
    }
    Ok(())
}

/// How many times a check-in decides a set while flags are being frozen. After that the
/// device gets the set stored for it before, and a new one at a later check-in.
const ATTEMPTS: u32 = 5;

async fn acquire(
    database: &AnyPool,
) -> Result<sqlx::pool::PoolConnection<sqlx::Any>, CheckInError> {
    database
        .acquire()
        .await
        .map_err(|error| CheckInError::Database(error.to_string()))
}

/// Applies the report and decides, in one transaction, whether the device needs a new
/// set. Returns the stored set, the device's record, and the set to sign if one is
/// needed, numbered. A stored set signed with a key the device does not hold is built
/// again, so it is signed with one the device holds.
///
/// While `supplying` is to ask, a project whose field source is on and that has fields a
/// plugin sets ends the transaction once the report is applied, leaves `supplying` asking
/// that source and returns `None` (IOF-339), in the same transaction that finds it has none. Once it answered, the answer
/// is stored in place of applying the report again, unless the device was removed since,
/// which drops it for this attempt and every later one.
async fn decide(
    connection: &mut AnyConnection,
    project: &str,
    device_id: &str,
    given: Given<'_>,
    supplying: &mut Supplying,
    now: i64,
) -> Result<Option<(Option<Stored>, Device, Option<Pending>)>, CheckInError> {
    // IMMEDIATE takes the write lock at once, so two check-ins cannot both read the last
    // set number and issue the same one.
    let mut transaction = crate::database::begin_write(connection).await?;
    match std::mem::replace(supplying, Supplying::Done) {
        Supplying::Ask(call) => {
            apply(&mut transaction, project, device_id, given, now).await?;
            if let Some((source, fields)) =
                field_source::of_project(&mut transaction, project).await?
            {
                let question =
                    field_source::question(&mut transaction, project, device_id, &fields).await?;
                transaction.commit().await?;
                *supplying = Supplying::Asking(source, question, call);
                return Ok(None);
            }
        }
        // The report and the connector's values were applied before the field source was
        // asked. A device removed since starts again, and the answer about it is dropped.
        Supplying::Answered(answer) => {
            let since: Option<i64> = sqlx::query_scalar(
                "SELECT first_check_in FROM devices WHERE project = $1 AND id = $2",
            )
            .bind(project)
            .bind(device_id)
            .fetch_optional(&mut *transaction)
            .await?;
            if since == Some(answer.since) {
                field_source::store(&mut transaction, project, device_id, &answer, now).await?;
                *supplying = Supplying::Answered(answer);
            } else {
                apply(&mut transaction, project, device_id, given, now).await?;
            }
        }
        Supplying::Asking(..) | Supplying::Done => {
            apply(&mut transaction, project, device_id, given, now).await?;
        }
    }
    made_groups::make(&mut transaction, project, device_id, given.through, now).await?;
    let device = reports::device(&mut transaction, project, device_id)
        .await
        .map_err(CheckInError::Database)?
        .expect("apply creates the device");
    let protocol = Protocol::of_reported(device.protocol_version);
    let (flags, disabled) = content(&mut transaction, project, &device, protocol).await?;
    let requested = device.full_report_requested;
    let mut set = FlagSet {
        protocol,
        device_id: device_id.to_owned(),
        number: 0,
        flags,
        disabled,
        full_report: requested,
    };
    let carrying = content_hash(&set, protocol, true);
    let without = content_hash(&set, protocol, false);
    let stored = stored(&mut transaction, project, device_id).await?;
    let unchanged = stored.as_ref().is_some_and(|stored| {
        // The stored set has this content if it is it in the device's version, or in an
        // earlier one, which the device's agent reads too: one that now reads identifiers,
        // or range ends of any length, needs no message for that alone (IOF-19). Not so
        // once it refused the earlier set, as the same flags by identifier, or with ends
        // that are not padded, take fewer bytes.
        let has_content = |full_report| {
            stored.content_hash == content_hash(&set, protocol, full_report)
                || !stored.refused
                    && earlier(protocol).iter().any(|&earlier| {
                        stored.content_hash == content_hash(&set, earlier, full_report)
                    })
        };
        // An offered set signed with a key the device does not hold is signed again. A
        // set refused for its content is not: it would be refused again whatever the key.
        let unchanged_content = if requested {
            // The stored set delivers the request until the device holds it. A refused
            // set is not built again with the same content, which would be refused
            // again: the request waits for the next set the content needs.
            let held = device.held_set == Some(stored.number as u64);
            has_content(true) && !held
        } else {
            // Without a request, a stored set that asks for one is still current: the
            // device's next full report answers it at no cost.
            has_content(true) || has_content(false)
        };
        unchanged_content && (stored.refused || !stored.signed_with_a_key_not_held(&device))
    });
    let pending = if unchanged {
        None
    } else {
        let last: i64 = sqlx::query_scalar("SELECT last_set_number FROM meta")
            .fetch_one(&mut *transaction)
            .await?;
        // Numbers only increase, and keep rising after a restore while the clock is right.
        let number = (last + 1).max(now);
        sqlx::query("UPDATE meta SET last_set_number = $1")
            .bind(number)
            .execute(&mut *transaction)
            .await?;
        set.number = number as u64;
        Some(Pending {
            set,
            hash: if requested { carrying } else { without },
            key_ids: device.key_ids.clone(),
        })
    };
    transaction.commit().await?;
    Ok(Some((stored, device, pending)))
}

/// Picks the key and signs `pending`, giving the COSE_Sign1 message and the key ID.
async fn sign(signer: &Signer, pending: &Pending) -> Result<(Vec<u8>, i64), String> {
    let key_id = signer.key_for(pending.key_ids.as_deref()).await?;
    let key =
        i64::try_from(key_id).map_err(|_| format!("the key ID {key_id} is too large to store"))?;
    let payload = flag_set::encode(&pending.set);
    let header = flag_set::protected(key_id);
    let signature = signer
        .sign(key_id, &flag_set::to_be_signed(&header, &payload))
        .await?;
    Ok((flag_set::envelope(&header, &payload, &signature), key))
}

/// Stores the signed set as the device's last set unless a set with a higher number is
/// stored, or a flag was frozen after the set was decided. Returns whether it was stored.
async fn store(
    connection: &mut AnyConnection,
    project: &str,
    pending: &Pending,
    (bytes, key): &(Vec<u8>, i64),
) -> Result<bool, CheckInError> {
    // Sets are decided one at a time, so the higher number is the later decision and its
    // content is at least as new: it wins whichever signature comes back first.
    let done = sqlx::query(
        "INSERT INTO device_sets
             (device_id, number, content_hash, bytes, key_id, refusal_reason, project)
         SELECT $1, $2, $3, $4, $5, NULL, $6 FROM meta WHERE $2 > outdated_through
         ON CONFLICT (project, device_id) DO UPDATE SET number = excluded.number,
             content_hash = excluded.content_hash, bytes = excluded.bytes,
             key_id = excluded.key_id, refusal_reason = NULL
         WHERE excluded.number > device_sets.number",
    )
    .bind(&pending.set.device_id)
    .bind(pending.set.number as i64)
    .bind(&pending.hash)
    .bind(bytes)
    .bind(key)
    .bind(project)
    .execute(connection)
    .await?;
    Ok(done.rows_affected() == 1)
}

async fn stored(
    connection: &mut AnyConnection,
    project: &str,
    device_id: &str,
) -> Result<Option<Stored>, CheckInError> {
    let row = sqlx::query(
        "SELECT number, content_hash, bytes, key_id,
             refusal_reason IS NOT NULL AND refusal_reason <> $1 AS refused
         FROM device_sets WHERE project = $2 AND device_id = $3",
    )
    .bind(reports::refusal_text(RefusalReason::Signature))
    .bind(project)
    .bind(device_id)
    .fetch_optional(connection)
    .await?;
    Ok(row.map(|row| Stored {
        number: row.get("number"),
        content_hash: row.get("content_hash"),
        bytes: row.get("bytes"),
        key_id: row.get("key_id"),
        refused: row.get::<Bit, _>("refused").0,
    }))
}

/// The desired content of the device's set: the flags listed on, ordered by name, and
/// the names of disabled flags. Only flags the device declared and IoF has are resolved.
/// A flag whose firmware limits an agent of `protocol` can't be told is left out, which
/// keeps it off there (IOF-98).
async fn content(
    connection: &mut AnyConnection,
    project: &str,
    device: &Device,
    protocol: Protocol,
) -> Result<(Vec<flag_set::Flag>, Vec<String>), CheckInError> {
    let declared: HashSet<&str> = device
        .declared
        .iter()
        .flatten()
        .map(|flag| flag.name.as_str())
        .collect();
    let flags: Vec<(String, String, Bit, Bit, Bit)> = sqlx::query_as(
        "SELECT f.name, f.state, k.flag IS NOT NULL, z.flag IS NOT NULL, y.flag IS NOT NULL
         FROM flags f
         LEFT JOIN disabled_flags k ON k.project = f.project AND k.flag = f.name
         LEFT JOIN frozen_flags z ON z.project = f.project AND z.flag = f.name
         LEFT JOIN frozen_devices y ON y.project = z.project AND y.flag = z.flag
             AND y.number = z.number AND y.device_id = $2
         WHERE f.project = $1
         ORDER BY f.name",
    )
    .bind(project)
    .bind(&device.id)
    .fetch_all(&mut *connection)
    .await?;
    let mut hardware: HashMap<String, Vec<String>> = HashMap::new();
    let mut firmware: HashMap<String, Vec<Limit>> = HashMap::new();
    let limits: Vec<LimitRow> = sqlx::query_as(
        "SELECT flag, kind, value, range_min, range_max FROM flag_limits
         WHERE project = $1 ORDER BY id",
    )
    .bind(project)
    .fetch_all(&mut *connection)
    .await?;
    for (flag, kind, value, min, max) in limits {
        match kind.as_str() {
            "hardware" => hardware
                .entry(flag)
                .or_default()
                .push(value.unwrap_or_default()),
            "firmware_exact" => firmware
                .entry(flag)
                .or_default()
                .push(Limit::Exact(value.unwrap_or_default())),
            _ => {
                let range = Limit::Range {
                    min: end(&flag, min)?,
                    max: end(&flag, max)?,
                };
                firmware.entry(flag).or_default().push(range);
            }
        }
    }
    let mut settings: HashMap<String, Inputs> = HashMap::new();
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT flag, scope, value FROM settings
         WHERE project = $2 AND (scope = 'all' OR (scope = 'device' AND scope_id = $1)
            OR (scope = 'group' AND scope_id IN
                (SELECT group_name FROM group_members WHERE project = $2 AND device_id = $1)))",
    )
    .bind(&device.id)
    .bind(project)
    .fetch_all(&mut *connection)
    .await?;
    let held = must_know::held(connection, project, &device.id).await?;
    let standing = standing::holding(connection, project, &device.id)
        .await?
        .is_some();
    for (flag, scope, value) in rows {
        let inputs = settings.entry(flag.clone()).or_default();
        match scope.as_str() {
            "all" => inputs.all_devices_setting = Some(setting_for(&value, &flag, &device.id)),
            "device" => inputs.device_setting = Some(setting_for(&value, &flag, &device.id)),
            _ => {
                let value = group_setting_for(&value, &flag, &device.id);
                inputs.group_settings.push(value);
            }
        }
    }
    let mut on = Vec::new();
    let mut disabled = Vec::new();
    for (name, state, Bit(is_disabled), Bit(is_frozen), Bit(keeps)) in flags {
        let reported = device.flags.iter().find(|flag| flag.name == name);
        let firmware_limits = firmware.remove(&name).unwrap_or_default();
        let inputs = Inputs {
            declared: declared.contains(name.as_str()),
            standing,
            closed: closed(&state),
            disabled: is_disabled,
            missing_field: held.contains(&name),
            frozen: is_frozen.then_some(keeps),
            hardware_limits: hardware.remove(&name).unwrap_or_default(),
            hardware_revision: device.hardware_revision.clone(),
            reverted_without_retry: reported.is_some_and(|flag| flag.reverted_without_retry),
            firmware_limits: firmware_limits.clone(),
            firmware_version: device.firmware_version.clone(),
            protocol,
            ..settings.remove(&name).unwrap_or_default()
        };
        let resolution = resolve(&inputs);
        if resolution == Resolution::Disabled {
            disabled.push(name);
        } else if resolution.listed_on() && protocol.carries(&firmware_limits) {
            on.push(flag_set::Flag {
                limits: firmware_limits,
                retry: reported.and_then(|flag| flag.retry),
                name,
            });
        }
    }
    Ok((on, disabled))
}

/// A row of `flag_limits`: flag, kind, value, range start and range end.
type LimitRow = (
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
);

/// One end of a stored firmware range. An end that is not a version is refused rather than
/// read as open, which would widen the range.
fn end(flag: &str, text: Option<String>) -> Result<Option<Version>, CheckInError> {
    text.map(|text| {
        Version::parse(&text).ok_or_else(|| {
            CheckInError::Database(format!(
                "flag {flag:?} has the firmware range end {text:?}, which is not a version"
            ))
        })
    })
    .transpose()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::{FieldSourceGrant, Supply};

    const NOW: i64 = 1_764_633_600_000;

    /// A device first checked in by this very check-in, removed while its call was held
    /// open and recorded again by the same check-in, has the same first check-in as the
    /// device asked about. A freeze has the check-in decide again, and the answer must stay
    /// dropped then too.
    #[tokio::test]
    async fn an_answer_dropped_for_a_removed_device_stays_dropped_when_the_set_is_decided_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("iof.db");
        crate::database::migrate(path.as_path()).await.unwrap();
        let pool = crate::database::pool(path.as_path()).await.unwrap();
        let mut connection = pool.acquire().await.unwrap();
        let grant = FieldSourceGrant {
            timeout_ms: 1000,
            max_concurrent: 1,
        };
        let grants = serde_json::json!({"projects": ["default"], "field_source": grant});
        sqlx::query(
            "INSERT INTO field_definitions (project, target, name, plugin, must_be_known,
                 created_at) VALUES ('default', 'device', 'channel', 1, 0, 1)",
        )
        .execute(&mut *connection)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO plugins (name, component, sha256, description, memory_bytes,
                 call_timeout_ms, enabled, grants, installed_at)
                 VALUES ('source', x'', '', '{}', 1, 1, 1, $1, 1)",
        )
        .bind(grants.to_string())
        .execute(&mut *connection)
        .await
        .unwrap();
        let given = Given {
            report: None,
            fields: None,
            through: Through::UNNAMED,
        };
        let mut supplying = Supplying::Done;
        decide(&mut connection, "default", "d1", given, &mut supplying, NOW)
            .await
            .unwrap();
        let source = crate::plugins::field_source(&mut connection, "default")
            .await
            .unwrap()
            .unwrap();
        let answer = Answer {
            supply: Supply::Values(vec![("channel".to_owned(), "beta".to_owned())]),
            source,
            call: field_source::Calls::default().begin("d1", NOW),
            since: NOW,
        };
        sqlx::query("DELETE FROM devices WHERE id = 'd1'")
            .execute(&mut *connection)
            .await
            .unwrap();

        let mut supplying = Supplying::Answered(answer);
        for attempt in 1..=2 {
            decide(&mut connection, "default", "d1", given, &mut supplying, NOW)
                .await
                .unwrap();
            let values: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM device_fields WHERE device_id = 'd1'")
                    .fetch_one(&mut *connection)
                    .await
                    .unwrap();
            assert_eq!(values, 0, "attempt {attempt}");
        }
    }
}
