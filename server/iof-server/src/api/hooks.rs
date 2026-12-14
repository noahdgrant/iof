//! The routes for decision hooks, and what a flag's change does with their answers. Each
//! route needs the admin role in the project, not limited to groups (IOF-221, IOF-240),
//! and none of them is ever asked about. See `design/decision-hooks.md`.

use axum::extract::rejection::PathRejection;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, put};
use axum::{Json, Router};
use serde_json::{Value, json};
use sqlx::{Any, AnyConnection, Transaction};
use tokio::task::JoinSet;

use super::{Answer, Api, Body, Clock, Error, allowed, may_change, no_content};
use crate::decision_hooks::{self, Change, Registration, Rule, Verdict};
use crate::keys::{self, Caller, Holder};
use crate::lined::Refusal;
use crate::plugins::{self, Plugins};
use crate::resolve::{self, Limit, Version};
use crate::roles::{self, Permission};
use crate::{people, webhooks};

pub(super) fn routes() -> Router<Api> {
    Router::new()
        .route("/v1/decision-hooks", get(list).post(create))
        .route("/v1/decision-hooks/{id}", put(update).delete(remove))
}

/// What of its target a caller must reach for a change.
#[derive(Debug, Clone, Copy)]
pub(super) enum Reach<'a> {
    /// Nothing: the change keeps to what the caller reaches by itself.
    Any,
    Unlimited,
    Group(&'a str),
    Device(&'a str),
}

/// What a change needs of its caller: checked before the hooks are asked, and again once
/// they have answered.
#[derive(Debug, Clone, Copy)]
pub(super) struct Needs<'a> {
    pub permission: Permission,
    pub reach: Reach<'a>,
    /// The flag the caller must be able to change, or `None` for a change to something else.
    pub flag: Option<&'a str>,
}

impl<'a> Needs<'a> {
    pub(super) fn of_flag(permission: Permission, reach: Reach<'a>, flag: &'a str) -> Self {
        Self {
            permission,
            reach,
            flag: Some(flag),
        }
    }

    /// Refuses a caller without the permission or the reach. The flag is checked apart, by
    /// `may_change`, once it is found.
    pub(super) async fn access(
        &self,
        connection: &mut AnyConnection,
        caller: &Caller,
    ) -> Result<(), Error> {
        allowed(roles::permission(caller, self.permission))?;
        match self.reach {
            Reach::Any => Ok(()),
            Reach::Unlimited => allowed(roles::unlimited(caller)),
            Reach::Group(group) => allowed(roles::group(caller, group)),
            Reach::Device(device) => allowed(roles::device(connection, caller, device).await?),
        }
    }
}

/// A change to a flag that a hook may be asked about, named as the change log will name it.
pub(super) struct Proposed {
    pub flag: String,
    action: &'static str,
    detail: Value,
    change: Change,
    /// The line of the file that asks for the change, for one of an import.
    line: Option<usize>,
}

impl Proposed {
    pub(super) fn new(flag: &str, action: &'static str, detail: Value, change: Change) -> Self {
        Self {
            flag: flag.to_owned(),
            action,
            detail,
            change,
            line: None,
        }
    }

    pub(super) fn on_line(self, line: usize) -> Self {
        Self {
            line: Some(line),
            ..self
        }
    }

    pub(super) fn can_turn_on(&self) -> bool {
        self.change.can_turn_on()
    }
}

/// The setting of `flag` at one target, as a share.
async fn setting_share(
    connection: &mut AnyConnection,
    project: &str,
    flag: &str,
    (scope, scope_id): (&str, &str),
) -> Result<Option<u8>, sqlx::Error> {
    let value: Option<String> = sqlx::query_scalar(
        "SELECT value FROM settings
         WHERE project = $1 AND flag = $2 AND scope = $3 AND scope_id = $4",
    )
    .bind(project)
    .bind(flag)
    .bind(scope)
    .bind(scope_id)
    .fetch_optional(connection)
    .await?;
    Ok(value.as_deref().map(decision_hooks::share))
}

/// 100 when the settings of `device`'s groups, or else of all devices, turn `flag` on for
/// it, and 0 otherwise: what it gets with no setting of its own.
async fn beneath_device(
    connection: &mut AnyConnection,
    project: &str,
    flag: &str,
    device: &str,
) -> Result<u8, sqlx::Error> {
    let groups: Vec<String> = sqlx::query_scalar(
        "SELECT value FROM settings
         WHERE project = $1 AND flag = $2 AND scope = 'group' AND scope_id IN
             (SELECT group_name FROM group_members WHERE project = $1 AND device_id = $3)",
    )
    .bind(project)
    .bind(flag)
    .bind(device)
    .fetch_all(&mut *connection)
    .await?;
    let all: Option<String> = sqlx::query_scalar(
        "SELECT value FROM settings WHERE project = $1 AND flag = $2 AND scope = 'all'",
    )
    .bind(project)
    .bind(flag)
    .fetch_optional(connection)
    .await?;
    let of_device = |value: &String| resolve::setting_for(value, flag, device);
    let resolved = resolve::resolve(&resolve::Inputs {
        declared: true,
        group_settings: groups.iter().map(of_device).collect(),
        all_devices_setting: all.as_ref().map(of_device),
        ..resolve::Inputs::default()
    });
    Ok(if resolved.is_on() { 100 } else { 0 })
}

/// What setting `flag` to `new` at `target`, or with `None` removing the setting there, does.
pub(super) async fn setting_change(
    connection: &mut AnyConnection,
    project: &str,
    flag: &str,
    target: (&str, &str),
    new: Option<&str>,
) -> Result<Change, sqlx::Error> {
    let current = setting_share(connection, project, flag, target).await?;
    let beneath = match target {
        ("device", device) => beneath_device(connection, project, flag, device).await?,
        ("group", group) => {
            let all = setting_share(connection, project, flag, ("all", ""))
                .await?
                .unwrap_or(0);
            // Once removed, a member also gets what another group of its own says. Before
            // there is a setting, such a member is already on or held off by that group.
            let others: Vec<String> = match new {
                Some(_) => Vec::new(),
                None => {
                    sqlx::query_scalar(
                        "SELECT value FROM settings
                         WHERE project = $1 AND flag = $2 AND scope = 'group' AND scope_id != $3
                           AND scope_id IN (SELECT group_name FROM group_members
                               WHERE project = $1 AND device_id IN (SELECT device_id
                                   FROM group_members WHERE project = $1 AND group_name = $3))",
                    )
                    .bind(project)
                    .bind(flag)
                    .bind(group)
                    .fetch_all(connection)
                    .await?
                }
            };
            others
                .iter()
                .map(|value| decision_hooks::share(value))
                .fold(all, u8::max)
        }
        _ => 0,
    };
    Ok(match new {
        Some(new) => Change::Set {
            current,
            new: decision_hooks::share(new),
            beneath,
        },
        None => Change::Unset { current, beneath },
    })
}

/// What replacing the limits of `flag` with `new`, already checked, does.
pub(super) async fn limits_change(
    connection: &mut AnyConnection,
    project: &str,
    flag: &str,
    new: &super::Limits,
) -> Result<Change, sqlx::Error> {
    /// Kind, value and the two range ends.
    type Row = (String, Option<String>, Option<String>, Option<String>);
    let stored: Vec<Row> = sqlx::query_as(
        "SELECT kind, value, range_min, range_max FROM flag_limits
         WHERE project = $1 AND flag = $2",
    )
    .bind(project)
    .bind(flag)
    .fetch_all(connection)
    .await?;
    // The API stores only versions as range ends.
    let version = |end: Option<&str>| end.and_then(Version::parse);
    let mut old = decision_hooks::Limits::default();
    for (kind, value, min, max) in stored {
        match kind.as_str() {
            "hardware" => old.hardware.extend(value),
            "firmware_exact" => old.firmware.extend(value.map(Limit::Exact)),
            _ => old.firmware.push(Limit::Range {
                min: version(min.as_deref()),
                max: version(max.as_deref()),
            }),
        }
    }
    let new = decision_hooks::Limits {
        firmware: new
            .firmware
            .iter()
            .map(|limit| match &limit.exact {
                Some(exact) => Limit::Exact(exact.clone()),
                None => Limit::Range {
                    min: version(limit.min.as_deref()),
                    max: version(limit.max.as_deref()),
                },
            })
            .collect(),
        hardware: new.hardware.clone(),
    };
    Ok(Change::Limits { old, new })
}

/// The settings of `device`'s own that removing the device would unmask, turning a flag on.
/// A removed device is in no group, so only the all-devices setting is left for it.
pub(super) async fn unmasked(
    connection: &mut AnyConnection,
    project: &str,
    device: &str,
) -> Result<Vec<Proposed>, sqlx::Error> {
    let own: Vec<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT s.flag, s.value, a.value FROM settings s
         JOIN flags f ON f.project = s.project AND f.name = s.flag AND f.state != 'retired'
         LEFT JOIN settings a ON a.project = s.project AND a.flag = s.flag AND a.scope = 'all'
         WHERE s.project = $1 AND s.scope = 'device' AND s.scope_id = $2 ORDER BY s.flag",
    )
    .bind(project)
    .bind(device)
    .fetch_all(connection)
    .await?;
    Ok(own
        .into_iter()
        .map(|(flag, value, all)| {
            let taken = all.is_some_and(|all| {
                resolve::setting_for(&all, &flag, device) == resolve::Setting::On
            });
            let change = Change::Unset {
                current: Some(decision_hooks::share(&value)),
                beneath: if taken { 100 } else { 0 },
            };
            let detail =
                json!({"flag": flag, "scope": "device", "value": "unset", "device": device});
            Proposed::new(&flag, "set_setting", detail, change)
        })
        .filter(|proposed| proposed.change.can_turn_on())
        .collect())
}

/// What one decision hook said, with how a sentence and the change log name the hook.
struct Heard {
    who: String,
    entry: Value,
    verdict: Verdict,
}

/// The answers of the project's registered hooks.
async fn registered_answers(
    hooks: Vec<decision_hooks::Registered>,
    id: String,
    body: String,
    settings: decision_hooks::Settings,
    clock: Clock,
) -> Vec<Heard> {
    decision_hooks::ask(hooks, id, body, settings, clock)
        .await
        .into_iter()
        .map(|answer| {
            let origin = webhooks::origin(&answer.url);
            Heard {
                who: format!("the decision hook {} ({origin})", answer.id),
                entry: json!({"id": answer.id, "url": origin}),
                verdict: answer.verdict,
            }
        })
        .collect()
}

/// The answers of the plugins that are decision hooks, all asked at once (IOF-206).
async fn plugin_answers(host: Plugins, hooks: Vec<plugins::Hook>, body: String) -> Vec<Heard> {
    let mut asking = JoinSet::new();
    for hook in hooks {
        let (host, body) = (host.clone(), body.clone());
        asking.spawn(async move {
            let (id, name) = (hook.id, hook.name.clone());
            (id, name, host.decide(hook, body).await)
        });
    }
    let mut answers = asking.join_all().await;
    answers.sort_by_key(|(id, ..)| *id);
    answers
        .into_iter()
        .map(|(_, name, verdict)| Heard {
            who: format!("the decision hook of the plugin \"{name}\""),
            entry: json!({"plugin": name}),
            verdict,
        })
        .collect()
}

impl Api {
    /// Asks the project's decision hooks about those of `proposed` that can turn a flag on,
    /// and returns the transaction to make the change in, with the caller as it stands in
    /// it. Call it with nothing yet written in `transaction`, and write as the caller it
    /// returns.
    ///
    /// The database is let go while the hooks decide, so no check-in waits for them. A
    /// denial is recorded and refused (IOF-222). What `needs` of the caller is then checked
    /// again, since the caller may have been revoked or narrowed meanwhile. A flag that
    /// changed meanwhile refuses the change too, so that it can't undo a kill or an off made
    /// after it was asked, and so does the removal of the device it is for.
    pub(super) async fn decided(
        &self,
        mut transaction: Transaction<'static, Any>,
        caller: &Caller,
        needs: Needs<'_>,
        mut proposed: Vec<Proposed>,
    ) -> Result<(Transaction<'static, Any>, Caller), Error> {
        proposed.retain(|proposed| proposed.change.can_turn_on());
        let hooks = decision_hooks::registered(&mut transaction, &caller.project).await?;
        let plugin_hooks = plugins::hooks(&mut transaction, &caller.project).await?;
        if (hooks.is_empty() && plugin_hooks.is_empty()) || proposed.is_empty() {
            return Ok((transaction, caller.clone()));
        }
        let last: i64 = sqlx::query_scalar("SELECT coalesce(max(id), 0) FROM change_log")
            .fetch_one(&mut *transaction)
            .await?;
        drop(transaction);

        // All the questions at once, so the wait is never longer than the longest timeout.
        let mut asking = JoinSet::new();
        for proposed in proposed {
            let (event_type, data) = webhooks::of_change(
                proposed.action,
                &proposed.detail,
                &caller.name,
                caller.holder.as_str(),
            )
            .expect("every change that is asked about is an event");
            let mut random = [0u8; 16];
            getrandom::fill(&mut random)
                .map_err(|error| Error::Internal(format!("cannot make an ID: {error}")))?;
            let id = format!("dec_{}", hex::encode(random));
            let body = format!(
                "{{\"id\":{},\"type\":{},\"created_at\":{},\"project\":{},\"data\":{data}}}",
                json!(id),
                json!(event_type),
                (self.clock)(),
                json!(caller.project),
            );
            let (hooks, settings, clock) = (hooks.clone(), self.hooks, self.clock.clone());
            let (host, plugin_hooks) = (self.plugins.clone(), plugin_hooks.clone());
            asking.spawn(async move {
                let (mut heard, of_plugins) = tokio::join!(
                    registered_answers(hooks, id, body.clone(), settings, clock),
                    plugin_answers(host, plugin_hooks, body),
                );
                heard.extend(of_plugins);
                (proposed, event_type, heard)
            });
        }
        let mut decided = asking.join_all().await;
        decided.sort_by(|(a, ..), (b, ..)| a.flag.cmp(&b.flag));

        let mut flags = Vec::new();
        let mut sentences: Vec<(Option<usize>, String)> = Vec::new();
        let mut denied = Vec::new();
        let mut unanswered = Vec::new();
        for (proposed, event_type, answers) in decided {
            let mut refusals = Vec::new();
            let mut silent = Vec::new();
            for answer in answers {
                let entry = |reason: &str| {
                    let mut entry = answer.entry.clone();
                    entry["reason"] = json!(reason);
                    entry
                };
                let who = &answer.who;
                let sentence = match &answer.verdict {
                    Verdict::Allowed => continue,
                    Verdict::Denied(reason) => {
                        refusals.push(entry(reason));
                        format!("{who} denied the change: {reason}")
                    }
                    Verdict::Unanswered(why, Rule::Deny) => {
                        refusals.push(entry(why));
                        format!("{who} gave no decision ({why}), and its rule for that is to deny")
                    }
                    Verdict::Unanswered(why, Rule::Allow) => {
                        silent.push(entry(why));
                        continue;
                    }
                };
                let sentence = (proposed.line, sentence);
                if !sentences.contains(&sentence) {
                    sentences.push(sentence);
                }
            }
            let mut change = proposed.detail;
            if let Some(change) = change.as_object_mut() {
                change.remove("flag");
                change.insert("type".to_owned(), json!(event_type));
            }
            let record = |hooks: Vec<Value>| json!({"flag": proposed.flag, "change": change, "hooks": hooks});
            if !refusals.is_empty() {
                denied.push(record(refusals));
            }
            if !silent.is_empty() {
                unanswered.push(record(silent));
            }
            flags.push(proposed.flag);
        }

        let mut transaction = self.begin().await?;
        if !denied.is_empty() {
            for record in denied {
                self.log(&mut transaction, caller, "deny_change", record)
                    .await?;
            }
            transaction.commit().await?;
            // A file is refused for the first line that is denied.
            let first = sentences.iter().filter_map(|(line, _)| *line).min();
            sentences.retain(|(line, _)| *line == first);
            let sentences: Vec<String> = sentences
                .into_iter()
                .map(|(_, sentence)| sentence)
                .collect();
            let message = sentences.join("; ");
            return Err(match first {
                Some(line) => Error::Line(StatusCode::FORBIDDEN, Refusal::new(line, message)),
                None => Error::Forbidden(message),
            });
        }
        let caller = self.current(&mut transaction, caller).await?;
        needs.access(&mut transaction, &caller).await?;
        if let Reach::Device(device) = needs.reach {
            let removed: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM change_log
                 WHERE id > $1 AND project = $2 AND action = 'remove_device'
                 AND json_extract(detail, '$.device') = $3",
            )
            .bind(last)
            .bind(&caller.project)
            .bind(device)
            .fetch_one(&mut *transaction)
            .await?;
            if removed > 0 {
                return Err(Error::Conflict(format!(
                    "the device \"{device}\" was removed while its decision hooks were deciding"
                )));
            }
        }
        for flag in &flags {
            let changed: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM change_log
                 WHERE id > $1 AND project = $2 AND (
                     action IN ('create_flag', 'delete_flag',
                         'set_limits', 'set_setting', 'retry', 'kill', 'lift_kill')
                     AND json_extract(detail,
                         CASE action WHEN 'create_flag' THEN '$.name' ELSE '$.flag' END) = $3
                     OR action = 'import' AND EXISTS
                         (SELECT 1 FROM json_each(detail, '$.flags') WHERE value = $3))",
            )
            .bind(last)
            .bind(&caller.project)
            .bind(flag)
            .fetch_one(&mut *transaction)
            .await?;
            if changed > 0 {
                return Err(Error::Conflict(format!(
                    "the flag \"{flag}\" changed while its decision hooks were deciding; try again"
                )));
            }
        }
        if let Some(flag) = needs.flag {
            may_change(&mut transaction, &caller, flag).await?;
        }
        // Rolled back with the change, should the change fail.
        for record in unanswered {
            self.log(&mut transaction, &caller, "hook_unanswered", record)
                .await?;
        }
        Ok((transaction, caller))
    }

    /// The caller as it stands now, or a refusal once its key is revoked or its session is
    /// over.
    async fn current(
        &self,
        connection: &mut AnyConnection,
        caller: &Caller,
    ) -> Result<Caller, Error> {
        let ended = || Error::Unauthorized("the session has ended; sign in again".to_owned());
        match caller.holder {
            Holder::Key => keys::current(connection, caller.id, &caller.project)
                .await
                .map_err(|error| match error {
                    // Revoked, or an install admin key narrowed to one project meanwhile.
                    keys::Error::Refused | keys::Error::OtherProject { .. } => {
                        Error::Unauthorized(error.to_string())
                    }
                    other => Error::Internal(other.to_string()),
                }),
            Holder::Person => {
                let session = self.session.as_deref().ok_or_else(ended)?;
                people::session_in(connection, session, &caller.project, (self.clock)())
                    .await
                    .map_err(|error| Error::Internal(error.to_string()))?
                    .filter(|person| person.id == caller.id)
                    .ok_or_else(ended)
            }
            Holder::Plugin => plugins::caller(connection, caller.id, &caller.project)
                .await?
                .ok_or_else(|| {
                    Error::Unauthorized(
                        "the plugin was turned off or changed while its change was decided"
                            .to_owned(),
                    )
                }),
        }
    }
}

fn hook_error(error: decision_hooks::Error) -> Error {
    use decision_hooks::Error as Hook;
    match error {
        Hook::BadUrl
        | Hook::HttpNotAllowed
        | Hook::Credentials
        | Hook::NoTimeout
        | Hook::TooLong(_) => Error::BadRequest(error.to_string()),
        Hook::Taken(_) => Error::Conflict(error.to_string()),
        Hook::NotFound(_) => Error::NotFound(error.to_string()),
        Hook::Database(message) => Error::Internal(message),
    }
}

fn manages(caller: &Caller) -> Result<(), Error> {
    allowed(roles::admin(caller))?;
    allowed(roles::unlimited(caller))
}

/// The change log's detail of a registration. Every role reads the log, so it holds only
/// the URL's origin.
fn recorded(id: i64, registration: &Registration) -> Value {
    json!({
        "id": id,
        "url": webhooks::origin(&registration.url),
        "timeout_ms": registration.timeout_ms,
        "on_no_answer": registration.on_no_answer,
    })
}

async fn list(State(api): State<Api>, Extension(caller): Extension<Caller>) -> Answer {
    manages(&caller)?;
    let mut connection = api.pool.acquire().await?;
    let listed = decision_hooks::list(&mut connection, &caller.project)
        .await
        .map_err(hook_error)?;
    Ok(Json(json!({"hooks": listed})).into_response())
}

async fn create(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    Body(registration): Body<Registration>,
) -> Answer {
    manages(&caller)?;
    let mut transaction = api.begin().await?;
    let created = decision_hooks::create(
        &mut transaction,
        &caller.project,
        &registration,
        api.hooks,
        (api.clock)(),
    )
    .await
    .map_err(hook_error)?;
    let detail = recorded(created.hook.id, &registration);
    api.log(&mut transaction, &caller, "create_decision_hook", detail)
        .await?;
    transaction.commit().await?;
    Ok((StatusCode::CREATED, Json(created)).into_response())
}

async fn update(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    id: Result<Path<i64>, PathRejection>,
    Body(registration): Body<Registration>,
) -> Answer {
    let Path(id) = id?;
    manages(&caller)?;
    let mut transaction = api.begin().await?;
    decision_hooks::update(
        &mut transaction,
        &caller.project,
        id,
        &registration,
        api.hooks,
    )
    .await
    .map_err(hook_error)?;
    let detail = recorded(id, &registration);
    api.log(&mut transaction, &caller, "set_decision_hook", detail)
        .await?;
    transaction.commit().await?;
    no_content()
}

async fn remove(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    id: Result<Path<i64>, PathRejection>,
) -> Answer {
    let Path(id) = id?;
    manages(&caller)?;
    let mut transaction = api.begin().await?;
    let url = decision_hooks::remove(&mut transaction, &caller.project, id)
        .await
        .map_err(hook_error)?;
    let detail = json!({"id": id, "url": webhooks::origin(&url)});
    api.log(&mut transaction, &caller, "delete_decision_hook", detail)
        .await?;
    transaction.commit().await?;
    no_content()
}
