//! Setting one setting on many flags in one change (IOF-389, IOF-390), and counting what it
//! would do before it is made (IOF-320). See "Setting many flags" in `design/server.md`.
//!
//! The flags are chosen as a narrowing chooses them. A change that can turn a device on is
//! put to the decision hooks flag by flag, as an import's changes are (IOF-224).

use axum::extract::{Extension, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::post;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{Any, Transaction};
use tokio::time::Instant;

use super::hooks::{self, Needs, Proposed, Reach};
use super::moves::{self, Moves, Regrouped};
use super::narrow_many::{Selector, quoted};
use super::{
    Answer, Api, Arrived, Body, Error, SettingValue, group_exists, reached_devices, write_setting,
};
use crate::keys::Caller;
use crate::resolve;
use crate::roles::{self, Permission};

/// The change log's action for a setting made on many flags, whose entry names each flag.
pub(super) const LOGGED: &str = "set_settings";

pub(super) fn routes() -> Router<Api> {
    Router::new()
        .route("/v1/flag-settings", post(set))
        .route("/v1/flag-settings/preview", post(preview))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Setting {
    flags: Selector,
    value: SettingValue,
    /// For this group, or with `device` for one device, and else for all devices.
    #[serde(default)]
    group: Option<String>,
    #[serde(default)]
    device: Option<String>,
    /// Leave out each chosen flag that has a setting of its own for the target.
    #[serde(default)]
    skip_set: bool,
}

impl Setting {
    /// The scope and its ID, which is empty for all devices.
    fn target(&self) -> Result<(&'static str, &str), Error> {
        match (&self.group, &self.device) {
            (Some(_), Some(_)) => Err(Error::BadRequest(
                "a setting is for a group or a device, not both".to_owned(),
            )),
            (None, Some(device)) if device.is_empty() => {
                Err(Error::BadRequest("a device ID cannot be empty".to_owned()))
            }
            (Some(group), None) => Ok(("group", group)),
            (None, Some(device)) => Ok(("device", device)),
            (None, None) => Ok(("all", "")),
        }
    }

    /// What the change needs of its caller for every flag, as `may_set` asks of one.
    fn needs(&self) -> Result<Needs<'_>, Error> {
        let (scope, id) = self.target()?;
        let (permissions, reach): (&'static [Permission], _) = match scope {
            "group" => (&[Permission::FlagsSet], Reach::Group(id)),
            "device" => (&[Permission::FlagsSet], Reach::Device(id)),
            _ => (&[Permission::FlagsSetAll], Reach::Unlimited),
        };
        Ok(Needs {
            permissions,
            reach,
            flag: None,
        })
    }

    /// The detail of the change log entry of one flag's setting, as setting it alone logs.
    fn detail(&self, flag: &str) -> Value {
        let (scope, id) = self.target().expect("the target was checked");
        let mut detail = json!({"flag": flag, "scope": scope, "value": self.shown()});
        match scope {
            "group" => detail["group"] = json!(id),
            "device" => detail["device"] = json!(id),
            _ => {}
        }
        detail
    }

    /// The setting as the API names it.
    fn shown(&self) -> String {
        self.value.stored().unwrap_or_else(|| "unset".to_owned())
    }
}

/// One chosen flag, as it is and with its setting for the target before.
struct Changed {
    flag: String,
    before: moves::Flag,
    /// The flag's setting for the target, if it has one.
    was: Option<String>,
}

/// What the change does: the flags it sets, and those it leaves with the setting each has.
struct Plan {
    changed: Vec<Changed>,
    skipped: Vec<(String, String)>,
}

impl Plan {
    /// Whether it sets the same flags from the same settings, and skips the same, as `other`.
    fn does_as(&self, other: &Plan) -> bool {
        let sets = |plan: &Plan| -> Vec<(String, Option<String>)> {
            let changed = plan.changed.iter();
            changed
                .map(|one| (one.flag.clone(), one.was.clone()))
                .collect()
        };
        sets(self) == sets(other) && self.skipped == other.skipped
    }

    fn shown(&self, setting: &Setting) -> (Vec<Value>, Vec<Value>) {
        let after = setting.shown();
        let changed = self
            .changed
            .iter()
            .map(|one| {
                let before = one.was.as_deref().unwrap_or("unset");
                json!({"flag": one.flag, "before": before, "after": after})
            })
            .collect();
        let skipped = self
            .skipped
            .iter()
            .map(|(flag, setting)| json!({"flag": flag, "setting": setting}))
            .collect();
        (changed, skipped)
    }
}

/// Refuses what the change would be refused for before a hook is asked, and says what it
/// does to each flag it chooses.
async fn planned(
    transaction: &mut Transaction<'static, Any>,
    caller: &Caller,
    setting: &Setting,
) -> Result<Plan, Error> {
    let (scope, id) = setting.target()?;
    setting.needs()?.access(transaction, caller).await?;
    if scope == "device" && matches!(setting.value, SettingValue::Percentage(_)) {
        return Err(Error::BadRequest(
            "a percentage is for all devices or a group, not for one device".to_owned(),
        ));
    }
    if setting.skip_set && matches!(setting.value, SettingValue::Unset) {
        return Err(Error::BadRequest(
            "skip_set leaves every flag with a setting as it is, so unsetting would change \
             nothing"
                .to_owned(),
        ));
    }
    if scope == "group" {
        group_exists(transaction, &caller.project, id).await?;
    }
    let chosen = setting.flags.chosen(transaction, caller).await?;
    let mut closed = Vec::new();
    let mut changed = Vec::with_capacity(chosen.len());
    let mut skipped = Vec::new();
    for flag in chosen {
        let before = moves::stored(transaction, &caller.project, &flag).await?;
        if resolve::closed(&before.state).is_some() {
            closed.push(flag);
            continue;
        }
        let was = before
            .settings
            .get(&(scope.to_owned(), id.to_owned()))
            .cloned();
        match was {
            Some(was) if setting.skip_set => skipped.push((flag, was)),
            was => changed.push(Changed { flag, before, was }),
        }
    }
    if !closed.is_empty() {
        let message = format!(
            "nothing was set: the flags {} are closed, and a closed flag takes no setting \
             until it is reopened; choose the active flags with \"state\": \"active\"",
            quoted(&closed)
        );
        return Err(Error::Flags(StatusCode::CONFLICT, message, closed));
    }
    Ok(Plan { changed, skipped })
}

/// Sets the setting on every chosen flag in one transaction, once the decision hooks have
/// allowed what can turn a device on, and answers each flag with its setting before and
/// after, and each it skipped.
async fn set(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    Extension(Arrived(arrived)): Extension<Arrived>,
    Body(setting): Body<Setting>,
) -> Answer {
    let begun = Instant::now();
    let (scope, id) = setting.target()?;
    let mut transaction = api.begin().await?;
    let plan = planned(&mut transaction, &caller, &setting).await?;
    let text = setting.value.stored();
    let mut asking = Vec::with_capacity(plan.changed.len());
    for one in &plan.changed {
        let target = (scope, id);
        let project = &caller.project;
        let change = hooks::setting_change(
            &mut transaction,
            project,
            &one.flag,
            target,
            text.as_deref(),
        )
        .await?;
        let detail = setting.detail(&one.flag);
        asking.push(Proposed::new(&one.flag, "set_setting", detail, change));
    }
    // What is left once the hooks have decided is for planning again and writing.
    let until = api
        .hooks
        .request_timeout
        .map(|whole| arrived + whole.saturating_sub(2 * begun.elapsed()));
    let needs = setting.needs()?;
    let (mut transaction, caller) = api
        .decided_by(transaction, &caller, needs, asking, until)
        .await?;
    // The hooks were asked about what `plan` does, and the change must do no more.
    if !planned(&mut transaction, &caller, &setting)
        .await?
        .does_as(&plan)
    {
        return Err(Error::Conflict(
            "the flags chosen changed while the decision hooks decided; nothing was set: try \
             again"
                .to_owned(),
        ));
    }
    for one in &plan.changed {
        let target = (scope, id);
        write_setting(
            &mut transaction,
            &caller.project,
            &one.flag,
            target,
            text.as_deref(),
        )
        .await?;
        // Each flag's setting is set, as a change to that flag alone would tell.
        api.tell(
            &mut transaction,
            &caller,
            "set_setting",
            &setting.detail(&one.flag),
        )
        .await?;
    }
    let (changes, skipped) = plan.shown(&setting);
    if !changes.is_empty() {
        let flags: Vec<&str> = plan.changed.iter().map(|one| one.flag.as_str()).collect();
        let mut detail = setting.detail("");
        if let Some(detail) = detail.as_object_mut() {
            detail.remove("flag");
        }
        detail["flags"] = json!(flags);
        detail["changes"] = json!(changes);
        detail["skipped"] = json!(skipped);
        api.log(&mut transaction, &caller, LOGGED, detail).await?;
    }
    transaction.commit().await?;
    Ok(Json(json!({"flags": changes, "skipped": skipped})).into_response())
}

/// Refuses what the change would refuse but for a hook's denial, and counts what it would do
/// to devices, flag by flag, as the preview of one flag's setting does. It changes and logs
/// nothing and asks no hook.
async fn preview(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    Body(setting): Body<Setting>,
) -> Answer {
    let answer = api
        .plugins
        .snapshots()
        .read(async move |transaction| {
            let (scope, id) = setting.target()?;
            let plan = planned(transaction, &caller, &setting).await?;
            let (mut flags, skipped) = plan.shown(&setting);
            if !roles::has(&caller, Permission::DevicesRead) {
                return Ok::<_, Error>(json!({"flags": flags, "skipped": skipped}));
            }
            let key = (scope.to_owned(), id.to_owned());
            let afters: Vec<moves::Flag> = plan
                .changed
                .iter()
                .map(|one| {
                    let mut after = one.before.clone();
                    match setting.value.stored() {
                        Some(value) => drop(after.settings.insert(key.clone(), value)),
                        None => drop(after.settings.remove(&key)),
                    }
                    after
                })
                .collect();
            let sides: Vec<(&str, Option<&moves::Flag>, Option<&moves::Flag>)> = plan
                .changed
                .iter()
                .zip(&afters)
                .map(|(one, after)| (one.flag.as_str(), Some(&one.before), Some(after)))
                .collect();
            let mut moves = Moves::of(&caller.project, &sides, Regrouped::default());
            let reached = reached_devices(transaction, &caller).await?;
            let devices = reached.len();
            // A caller limited to groups is told only of the devices it reaches.
            if caller.groups.is_some() {
                moves = moves.only(reached);
            }
            while moves.slice(transaction).await? {}
            for ((_, effect, _), shown) in moves.found().zip(&mut flags) {
                shown["effect"] = json!(effect);
            }
            Ok(json!({"devices": devices, "flags": flags, "skipped": skipped}))
        })
        .await?;
    Ok(Json(answer).into_response())
}
