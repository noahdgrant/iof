//! Freezing a flag, so that no new device gets it, and returning it to its settings
//! (IOF-269 to IOF-274). See `design/freezing.md`.

use axum::extract::rejection::PathRejection;
use axum::extract::{Extension, Path, State};
use axum::response::IntoResponse;
use axum::routing::put;
use axum::{Json, Router};
use serde_json::json;
use sqlx::{Any, Transaction};

use super::hooks::{Needs, Proposed};
use super::lifecycle::{self, Takes};
use super::{Answer, Api, Error, may_change, may_own, needs, no_content};
use crate::decision_hooks::Change;
use crate::freezes;
use crate::keys::Caller;
use crate::resolve;
use crate::roles::Permission;

pub(super) fn routes() -> Router<Api> {
    Router::new().route("/v1/flags/{name}/freeze", put(freeze).delete(unfreeze))
}

/// Why a flag in the stored state `state` that is not frozen can't be, or nothing.
pub(super) fn takes_freeze(flag: &str, state: &str, disabled: bool) -> Result<(), String> {
    if resolve::closed(state).is_some() {
        return Err(format!(
            "the flag \"{flag}\" is closed as {state}, and a closed flag takes no freeze: reopen \
             it first"
        ));
    }
    if disabled {
        return Err(format!(
            "the flag \"{flag}\" is disabled, so there is no device to keep it on: enable it \
             before you freeze it"
        ));
    }
    Ok(())
}

/// Refuses whatever freezing the flag would be refused for, and gives the freeze it is
/// under when it is frozen already.
pub(super) async fn may_freeze(
    transaction: &mut Transaction<'static, Any>,
    caller: &Caller,
    flag: &str,
) -> Result<Option<i64>, Error> {
    needs(caller, Permission::FlagsDisable)?;
    may_own(transaction, caller, flag).await?;
    let project = &caller.project;
    let current = freezes::current(transaction, project, flag).await?;
    if current.is_none() {
        let state = lifecycle::state_of(transaction, project, flag).await?;
        let disabled = super::is_disabled(transaction, project, flag).await?;
        takes_freeze(flag, &state.unwrap_or_default(), disabled).map_err(Error::Conflict)?;
    }
    Ok(current)
}

/// Freezes the flag, and answers how many devices it stays on. Freezing a frozen flag
/// changes nothing: the devices stay those of the first freeze.
///
/// Decision hooks are never asked, since a freeze gives no device the flag (IOF-273). The
/// database is let go between one part of the fleet and the next, so check-ins go on.
async fn freeze(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
) -> Answer {
    let Path(name) = name?;
    let project = caller.project.clone();
    let mut transaction = api.begin(&caller).await?;
    if let Some(current) = may_freeze(&mut transaction, &caller, &name).await? {
        let devices = freezes::count(&mut transaction, &project, &name, current).await?;
        return Ok(Json(json!({"devices": devices})).into_response());
    }
    let freeze = freezes::begin(&mut transaction, &project, &name, (api.clock)()).await?;
    transaction.commit().await?;

    let written = write(&api, &caller, &name, freeze).await;
    if written.is_err() {
        let mut transaction = api.begin(&caller).await?;
        freezes::abandon(&mut transaction, freeze).await?;
        transaction.commit().await?;
    }
    api.clear_freezes();
    Ok(Json(json!({"devices": written?})).into_response())
}

/// Writes the devices that `freeze`, which has begun, keeps, puts it in effect, and gives how
/// many they are. When the flag was frozen meanwhile, they are those of that freeze.
async fn write(api: &Api, caller: &Caller, name: &str, freeze: i64) -> Result<i64, Error> {
    let project = &caller.project;
    let mut after = Some(String::new());
    while let Some(from) = after {
        let (project, flag) = (project.clone(), name.to_owned());
        let slice = api
            .plugins
            .snapshots()
            .read(async move |transaction| {
                freezes::slice(transaction, &project, &flag, &from).await
            })
            .await?;
        let mut transaction = api.begin(caller).await?;
        freezes::add(&mut transaction, &caller.project, name, freeze, &slice.on).await?;
        transaction.commit().await?;
        after = slice.next;
    }

    // Outside the step's transaction, so its lock on the table ends with it.
    freezes::sample(&api.pool).await?;
    let mut transaction = api.begin(caller).await?;
    // Both may have changed while the devices were written.
    let caller = api.current(&mut transaction, caller).await?;
    if let Some(current) = may_freeze(&mut transaction, &caller, name).await? {
        let devices = freezes::count(&mut transaction, project, name, current).await?;
        freezes::abandon(&mut transaction, freeze).await?;
        transaction.commit().await?;
        return Ok(devices);
    }
    let now = (api.clock)();
    let by = (caller.name.as_str(), now);
    let devices = freezes::take_effect(&mut transaction, project, name, freeze, by).await?;
    let detail = json!({"flag": name, "devices": devices});
    api.log(&mut transaction, &caller, "freeze_flag", detail)
        .await?;
    transaction.commit().await?;
    Ok(devices)
}

/// Refuses whatever unfreezing the flag would be refused for before a hook is asked, and
/// returns what the change needs.
pub(super) async fn may_unfreeze<'a>(
    transaction: &mut Transaction<'static, Any>,
    caller: &Caller,
    flag: &'a str,
) -> Result<Needs<'a>, Error> {
    const PERMISSIONS: &[Permission] = &[Permission::FlagsSetAll];
    let needs = Needs::of_flag(PERMISSIONS, None, flag, Takes::Any);
    needs.access(caller)?;
    may_change(transaction, caller, flag, Takes::Any).await?;
    if freezes::current(transaction, &caller.project, flag)
        .await?
        .is_none()
    {
        return Err(Error::Conflict(format!(
            "the flag \"{flag}\" is not frozen"
        )));
    }
    Ok(needs)
}

/// Returns the flag to its settings (IOF-271), once the decision hooks allow it (IOF-273).
async fn unfreeze(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
) -> Answer {
    let Path(name) = name?;
    let mut transaction = api.begin(&caller).await?;
    let needs = may_unfreeze(&mut transaction, &caller, &name).await?;
    let detail = json!({"flag": name});
    let asking = Proposed::new(&name, "unfreeze_flag", detail.clone(), Change::Unfreeze);
    let (mut transaction, caller) = api
        .decided(transaction, &caller, needs, vec![asking])
        .await?;
    freezes::end(&mut transaction, &caller.project, &name, (api.clock)()).await?;
    api.log(&mut transaction, &caller, "unfreeze_flag", detail)
        .await?;
    transaction.commit().await?;
    api.clear_freezes();
    no_content()
}

impl Api {
    /// Clears the devices of freezes that have ended, after the answer: they count for
    /// nothing any more, and there can be a fleet of them.
    pub(super) fn clear_freezes(&self) {
        let (pool, now) = (self.pool.clone(), (self.clock)());
        tokio::spawn(async move {
            // What is left is cleared after the next freeze.
            if let Err(error) = freezes::clear(&pool, now).await {
                eprintln!("iof-server: cannot clear the devices of an ended freeze: {error}");
            }
        });
    }
}
