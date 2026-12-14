//! One flag, and its state across the devices the caller reaches (IOF-319). See "A flag's
//! state across devices" in `design/server.md`.

use std::collections::HashMap;

use iof_protocol::report::{FlagState, RevertReason};

use super::*;

pub(super) fn routes() -> Router<Api> {
    Router::new().route("/v1/flags/{name}/status", get(flag_status))
}

/// One flag, as the list has it.
pub(super) async fn show_flag(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
) -> Answer {
    let Path(name) = name?;
    allowed(roles::any(&caller))?;
    let mut connection = api.pool.acquire().await?;
    let flag = listed(&mut connection, &caller, &listing::Page::one(&name))
        .await?
        .pop()
        .ok_or_else(|| Error::NotFound(format!("no flag is named \"{name}\"")))?;
    Ok(Json(flag).into_response())
}

/// How many devices the flag is on for, and how many report it in each state.
#[derive(Default, Serialize)]
struct Counts {
    /// Devices that resolution turns it on for.
    on_for: u64,
    on_trial: u64,
    confirmed: u64,
    reverted: Reverted,
    /// Devices it is on for whose reports have it neither on nor reverted.
    not_yet_reported: u64,
}

/// Devices that report the flag reverted. A report need not say why, so the reasons can
/// add up to less than `devices`.
#[derive(Default, Serialize)]
struct Reverted {
    devices: u64,
    reset: u64,
    failure: u64,
    lost_contact: u64,
}

impl Counts {
    fn add(&mut self, on: bool, reported: Option<&DeviceFlag>) {
        self.on_for += u64::from(on);
        match reported.map(|flag| (flag.state, flag.revert_reason)) {
            Some((FlagState::OnTrial, _)) => self.on_trial += 1,
            Some((FlagState::Confirmed, _)) => self.confirmed += 1,
            Some((FlagState::Reverted, reason)) => {
                self.reverted.devices += 1;
                match reason {
                    Some(RevertReason::Reset) => self.reverted.reset += 1,
                    Some(RevertReason::Failure) => self.reverted.failure += 1,
                    Some(RevertReason::LostContact) => self.reverted.lost_contact += 1,
                    None => {}
                }
            }
            Some((FlagState::Off, _)) | None => self.not_yet_reported += u64::from(on),
        }
    }
}

async fn flag_status(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
) -> Answer {
    let Path(name) = name?;
    allowed(roles::permission(&caller, Permission::DevicesRead))?;
    let counts = api
        .plugins
        .snapshots()
        .read(async move |transaction| count(transaction, &caller, &name).await)
        .await?;
    Ok(Json(counts).into_response())
}

/// Counts on each read, resolving the flag for every device the caller reaches. See
/// `design/server/decisions/2026-12-12-count-flag-status-on-read.md`.
async fn count(
    transaction: &mut Transaction<'static, Any>,
    caller: &Caller,
    name: &str,
) -> Result<Counts, Error> {
    flag_exists(transaction, &caller.project, name).await?;

    let state = lifecycle::state_of(transaction, &caller.project, name).await?;
    let killed: Option<String> =
        sqlx::query_scalar("SELECT flag FROM kills WHERE project = $1 AND flag = $2")
            .bind(&caller.project)
            .bind(name)
            .fetch_optional(&mut **transaction)
            .await?;
    let mut flag = resolve::Inputs {
        retired: state.as_deref() == Some(lifecycle::RETIRED),
        killed: killed.is_some(),
        ..resolve::Inputs::default()
    };
    let limits: Vec<StoredLimit> = sqlx::query_as(
        "SELECT flag, kind, value, range_min, range_max FROM flag_limits
         WHERE project = $1 AND flag = $2 ORDER BY id",
    )
    .bind(&caller.project)
    .bind(name)
    .fetch_all(&mut **transaction)
    .await?;
    for limit in limits {
        add_limit(&mut flag, limit);
    }

    let mut all_devices = None;
    let mut own: HashMap<String, String> = HashMap::new();
    let settings: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT scope, scope_id, value FROM settings
         WHERE project = $1 AND flag = $2 AND scope != 'group'",
    )
    .bind(&caller.project)
    .bind(name)
    .fetch_all(&mut **transaction)
    .await?;
    for (scope, device, value) in settings {
        match scope.as_str() {
            "all" => all_devices = Some(value),
            _ => {
                own.insert(device, value);
            }
        }
    }
    let mut grouped: HashMap<String, Vec<String>> = HashMap::new();
    let members: Vec<(String, String)> = sqlx::query_as(
        "SELECT m.device_id, s.value FROM settings s
         JOIN group_members m ON m.project = s.project AND m.group_name = s.scope_id
         WHERE s.project = $1 AND s.flag = $2 AND s.scope = 'group'",
    )
    .bind(&caller.project)
    .bind(name)
    .fetch_all(&mut **transaction)
    .await?;
    for (device, value) in members {
        grouped.entry(device).or_default().push(value);
    }

    let reported = reports::flag_on_devices(transaction, &caller.project, name).await?;
    let reached = roles::reached(transaction, caller).await?;
    let mut counts = Counts::default();
    for device in lifecycle::declarations(transaction, &caller.project).await? {
        if reached
            .as_ref()
            .is_some_and(|ids| !ids.contains(&device.id))
        {
            continue;
        }
        let reported = reported.get(&device.id);
        let setting = |value: &String| resolve::setting_for(value, name, &device.id);
        let inputs = resolve::Inputs {
            declared: device.flags.iter().any(|flag| flag == name),
            reverted_without_retry: reported.is_some_and(|flag| flag.reverted_without_retry),
            device_setting: own.get(&device.id).map(setting),
            group_settings: grouped
                .get(&device.id)
                .into_iter()
                .flatten()
                .map(setting)
                .collect(),
            all_devices_setting: all_devices.as_ref().map(setting),
            hardware_revision: device.hardware_revision,
            firmware_version: device.firmware_version,
            ..flag.clone()
        };
        counts.add(resolve::resolve(&inputs).is_on(), reported);
    }
    Ok(counts)
}
