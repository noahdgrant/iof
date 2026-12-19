//! The routes for decision hooks, and what a flag's change does with their answers. Each
//! route needs the admin role in the project, not limited to groups (IOF-221, IOF-240),
//! and none of them is ever asked about. See `design/decision-hooks.md`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use axum::extract::rejection::PathRejection;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, put};
use axum::{Json, Router};
use serde_json::{Value, json};
use sqlx::{Any, AnyConnection, Transaction};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tokio::time::Instant;

use super::lifecycle::Takes;
use super::{Answer, Api, Body, Clock, Error, allowed, may_change, no_content};
use crate::decision_hooks::{self, Change, Registration, Rule, Verdict};
use crate::keys::{self, Caller, Holder};
use crate::lined::Refusal;
use crate::must_know::{self, Marked};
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
    /// Every one of them.
    pub permissions: &'static [Permission],
    pub reach: Reach<'a>,
    /// The flag the caller must be able to change and the states it takes the change in,
    /// or `None` for a change to something else.
    pub flag: Option<(&'a str, Takes)>,
}

impl<'a> Needs<'a> {
    pub(super) fn of_flag(
        permissions: &'static [Permission],
        reach: Reach<'a>,
        flag: &'a str,
        takes: Takes,
    ) -> Self {
        Self {
            permissions,
            reach,
            flag: Some((flag, takes)),
        }
    }

    /// Refuses a caller without the permission or the reach. The flag is checked apart, by
    /// `may_change`, once it is found.
    pub(super) async fn access(
        &self,
        connection: &mut AnyConnection,
        caller: &Caller,
    ) -> Result<(), Error> {
        for permission in self.permissions {
            allowed(roles::permission(caller, *permission))?;
        }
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
}

/// Whether `project` has a decision hook: one registered, or a plugin that is one.
pub(super) async fn any(connection: &mut AnyConnection, project: &str) -> Result<bool, Error> {
    let registered = decision_hooks::registered(connection, project).await?;
    Ok(!registered.is_empty() || !plugins::hooks(connection, project).await?.is_empty())
}

/// The stored setting of `flag` at one target.
async fn setting_value(
    connection: &mut AnyConnection,
    project: &str,
    flag: &str,
    (scope, scope_id): (&str, &str),
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT value FROM settings
         WHERE project = $1 AND flag = $2 AND scope = $3 AND scope_id = $4",
    )
    .bind(project)
    .bind(flag)
    .bind(scope)
    .bind(scope_id)
    .fetch_optional(connection)
    .await
}

/// 100 when the settings of `device`'s groups, or else of all devices, turn `flag` on for
/// it, and 0 otherwise or where a missing field that must be known keeps it off: what it
/// gets with no setting of its own.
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
    .fetch_optional(&mut *connection)
    .await?;
    let missing = must_know::held(connection, project, device)
        .await?
        .contains(flag);
    Ok(taken(flag, device, missing, &groups, all.as_deref()))
}

/// 100 when the settings `groups` of `device`'s groups, or else the setting for `all`
/// devices, turn `flag` on for it, and 0 otherwise.
pub(super) fn taken(
    flag: &str,
    device: &str,
    missing_field: bool,
    groups: &[String],
    all: Option<&str>,
) -> u8 {
    let of_device = |value: &str| resolve::setting_for(value, flag, device);
    let resolved = resolve::resolve(&resolve::Inputs {
        declared: true,
        missing_field,
        group_settings: groups
            .iter()
            .map(|value| resolve::group_setting_for(value, flag, device))
            .collect(),
        all_devices_setting: all.map(of_device),
        ..resolve::Inputs::default()
    });
    if resolved.is_on() { 100 } else { 0 }
}

/// What setting `flag` to `new` at `target`, or with `None` removing the setting there, does.
pub(super) async fn setting_change(
    connection: &mut AnyConnection,
    project: &str,
    flag: &str,
    target: (&str, &str),
    new: Option<&str>,
) -> Result<Change, sqlx::Error> {
    // A standing exclusion keeps the device off whatever its own setting (IOF-400).
    if let ("device", device) = target
        && crate::standing::holding(connection, project, device)
            .await?
            .is_some()
    {
        return Ok(Change::Unset {
            current: None,
            beneath: 0,
        });
    }
    // So does it on every device of a group it holds whole.
    if let ("group", group) = target {
        let (members, held): (i64, i64) = sqlx::query_as(
            "SELECT count(*), coalesce(sum(CASE WHEN EXISTS (
                 SELECT 1 FROM standing_exclusions s
                 JOIN group_members h ON h.project = s.project AND h.group_name = s.group_name
                 WHERE s.project = m.project AND h.device_id = m.device_id
             ) THEN 1 ELSE 0 END), 0)
             FROM group_members m WHERE m.project = $1 AND m.group_name = $2",
        )
        .bind(project)
        .bind(group)
        .fetch_one(&mut *connection)
        .await?;
        if members > 0 && held == members {
            return Ok(Change::Unset {
                current: None,
                beneath: 0,
            });
        }
    }
    let stored = setting_value(connection, project, flag, target).await?;
    let all = setting_value(connection, project, flag, ("all", "")).await?;
    if let (("group", group), Some(new)) = (target, new) {
        let others = members_other_groups(connection, project, flag, group).await?;
        let change = decision_hooks::group_set(stored.as_deref(), new, all.as_deref(), &others);
        return Ok(change);
    }
    let mut current = stored.as_deref().map(decision_hooks::share);
    let beneath = match target {
        ("device", device) => beneath_device(connection, project, flag, device).await?,
        ("group", group) => {
            let all = all.as_deref().map_or(0, decision_hooks::share);
            // Once removed, a member also gets what another group of its own says. A group
            // of a field that must be known also holds off devices with no value that are in
            // no known group of its own, so any other group may turn one on.
            let holds = current.is_some_and(|current| current < 100)
                && Marked::read(connection, project).await?.used_by(group);
            if holds {
                current = Some(0);
            }
            let others: Vec<String> = if holds {
                sqlx::query_scalar(
                    "SELECT value FROM settings
                     WHERE project = $1 AND flag = $2 AND scope = 'group' AND scope_id != $3",
                )
                .bind(project)
                .bind(flag)
                .bind(group)
                .fetch_all(connection)
                .await?
            } else {
                members_other_groups(connection, project, flag, group).await?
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

/// The settings of `flag` of the other groups of `group`'s members.
async fn members_other_groups(
    connection: &mut AnyConnection,
    project: &str,
    flag: &str,
    group: &str,
) -> Result<Vec<String>, sqlx::Error> {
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
    .await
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
    let mut old = super::Limits::default();
    for (kind, exact, min, max) in stored {
        if kind == "hardware" {
            old.hardware.extend(exact);
        } else {
            old.firmware.push(super::FirmwareLimit { exact, min, max });
        }
    }
    Ok(limits_replaced(&old, new))
}

/// What replacing the limits `old` with `new` does.
pub(super) fn limits_replaced(old: &super::Limits, new: &super::Limits) -> Change {
    // The API takes only versions as range ends.
    let version = |end: &Option<String>| end.as_deref().and_then(Version::parse);
    let read = |limits: &super::Limits| decision_hooks::Limits {
        firmware: limits
            .firmware
            .iter()
            .map(|limit| match &limit.exact {
                Some(exact) => Limit::Exact(exact.clone()),
                None => Limit::Range {
                    min: version(&limit.min),
                    max: version(&limit.max),
                },
            })
            .collect(),
        hardware: limits.hardware.clone(),
    };
    let (old, new) = (read(old), read(new));
    Change::Limits { old, new }
}

/// The settings of `device`'s own that removing the device would unmask, turning a flag on.
/// A removed device is in no group, so only the all-devices setting is left for it. A closed
/// flag's settings are unused, and reopening one closed as kept turns nothing on. So are a
/// frozen one's, and unfreezing it is asked about itself.
pub(super) async fn unmasked(
    connection: &mut AnyConnection,
    project: &str,
    device: &str,
) -> Result<Vec<Proposed>, sqlx::Error> {
    let own: Vec<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT s.flag, s.value, a.value FROM settings s
         JOIN flags f ON f.project = s.project AND f.name = s.flag AND f.state = 'active'
         LEFT JOIN settings a ON a.project = s.project AND a.flag = s.flag AND a.scope = 'all'
         WHERE s.project = $1 AND s.scope = 'device' AND s.scope_id = $2
             AND NOT EXISTS (SELECT 1 FROM frozen_flags z
                 WHERE z.project = s.project AND z.flag = s.flag)
         ORDER BY s.flag",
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
    questions: Arc<Semaphore>,
) -> Vec<Heard> {
    decision_hooks::ask(hooks, id, body, settings, clock, questions)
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

/// The first of `flags` by name that was changed, as far as it matters to a hook, in a
/// change log entry after `last`.
async fn changed_since(
    connection: &mut AnyConnection,
    project: &str,
    last: i64,
    flags: &BTreeSet<String>,
) -> Result<Option<String>, sqlx::Error> {
    let entries: Vec<(String, String)> = sqlx::query_as(
        "SELECT action, detail FROM change_log WHERE id > $1 AND project = $2 AND action IN
             ('create_flag', 'delete_flag', 'set_limits', 'set_setting', 'retry', 'disable_flag',
              'enable_flag', 'freeze_flag', 'unfreeze_flag', 'set_state', 'import',
              'narrow_limits', 'set_settings')",
    )
    .bind(last)
    .bind(project)
    .fetch_all(connection)
    .await?;
    let mut changed = BTreeSet::new();
    for (action, detail) in entries {
        let detail: Value = serde_json::from_str(&detail).unwrap_or_default();
        let named = match action.as_str() {
            "import" | "narrow_limits" | "set_settings" => {
                detail["flags"].as_array().cloned().unwrap_or_default()
            }
            "create_flag" => vec![detail["name"].clone()],
            _ => vec![detail["flag"].clone()],
        };
        changed.extend(
            named
                .iter()
                .filter_map(Value::as_str)
                .filter_map(|flag| flags.get(flag).cloned()),
        );
    }
    Ok(changed.pop_first())
}

/// The type and data of the question a hook is asked about a change: its event's, or for
/// the removal of a standing exclusion or a change that lets devices out of its group, which
/// are no events, a type of their own (IOF-400).
fn asked_as(action: &str, detail: &Value, by: &str, by_kind: &str) -> (&'static str, Value) {
    if action == super::standing::REMOVED {
        let mut data = detail.clone();
        data["by"] = json!(by);
        data["by_kind"] = json!(by_kind);
        return (super::standing::QUESTION, data);
    }
    if action == super::standing::LEFT {
        let mut data = detail.clone();
        data["by"] = json!(by);
        data["by_kind"] = json!(by_kind);
        return (super::standing::LEFT_QUESTION, data);
    }
    webhooks::of_change(action, detail, by, by_kind)
        .expect("every other change that is asked about is an event")
}

/// A change that has been decided, with its event and what each hook said.
type Decided = (Proposed, &'static str, Vec<Heard>);

/// A project's decision hooks, to be asked by `caller`.
struct Deciders<'a> {
    api: &'a Api,
    caller: &'a Caller,
    registered: Vec<decision_hooks::Registered>,
    plugins: Vec<plugins::Hook>,
    /// The flag template each flag was made from, by the flag's name.
    templates: BTreeMap<String, String>,
    /// What plugins attach to each flag that has any, by the flag's name (IOF-403).
    attachments: BTreeMap<String, Vec<super::attachments::Attachment>>,
}

impl Deciders<'_> {
    /// The question about one change, put to every hook at once when it is awaited, so a
    /// hook's timeout starts when it is asked.
    fn question(
        &self,
        proposed: Proposed,
    ) -> Result<impl Future<Output = Decided> + Send + 'static, Error> {
        let (event_type, mut data) = asked_as(
            proposed.action,
            &proposed.detail,
            &self.caller.name,
            self.caller.holder.as_str(),
        );
        if let Some(template) = self.templates.get(&proposed.flag) {
            data["template"] = json!(template);
        }
        // A flag that a template makes is asked about with the template's.
        if let Some(attachments) = self.attachments.get(&proposed.flag)
            && data.get("attachments").is_none()
        {
            data["attachments"] = json!(attachments);
        }
        let mut random = [0u8; 16];
        getrandom::fill(&mut random)
            .map_err(|error| Error::Internal(format!("cannot make an ID: {error}")))?;
        let id = format!("dec_{}", hex::encode(random));
        let body = format!(
            "{{\"id\":{},\"type\":{},\"created_at\":{},\"project\":{},\"data\":{data}}}",
            json!(id),
            json!(event_type),
            (self.api.clock)(),
            json!(self.caller.project),
        );
        let (hooks, settings) = (self.registered.clone(), self.api.hooks);
        let clock = self.api.clock.clone();
        let (host, plugin_hooks) = (self.api.plugins.clone(), self.plugins.clone());
        Ok(async move {
            let (mut heard, of_plugins) = tokio::join!(
                registered_answers(hooks, id, body.clone(), settings, clock, host.questions()),
                plugin_answers(host.clone(), plugin_hooks, body),
            );
            heard.extend(of_plugins);
            (proposed, event_type, heard)
        })
    }

    /// Asks about `proposed` in its order, a few at a time, until all are decided or one is
    /// denied: no later one then matters. Those already asked are heard out, so every change
    /// before a denied one is decided.
    ///
    /// With `until`, the changes are refused when they are not all decided by then. One
    /// that was never asked about is not one without an answer, whatever a hook's rule.
    async fn decide(
        &self,
        proposed: Vec<Proposed>,
        until: Option<Instant>,
    ) -> Result<Vec<Decided>, Error> {
        let changes = proposed.len();
        let hooks = self.registered.len() + self.plugins.len();
        let at_once = (decision_hooks::AT_ONCE / hooks).max(1);
        let mut decided = Vec::new();
        let mut denied = false;
        let asking = async {
            let mut waiting = proposed.into_iter();
            let mut asked = JoinSet::new();
            loop {
                while !denied && asked.len() < at_once {
                    let Some(next) = waiting.next() else { break };
                    asked.spawn(self.question(next)?);
                }
                let Some(answered) = asked.join_next().await else {
                    return Ok::<(), Error>(());
                };
                let answered: Decided =
                    answered.map_err(|error| Error::Internal(format!("asking a hook: {error}")))?;
                denied |= answered.2.iter().any(|heard| heard.verdict.denies());
                decided.push(answered);
            }
        };
        let in_time = match until {
            Some(until) => tokio::time::timeout_at(until, asking).await,
            None => Ok(asking.await),
        };
        match in_time {
            Ok(asked) => asked?,
            Err(_) if denied => {}
            Err(_) => {
                return Err(Error::OutOfTime(format!(
                    "the decision hooks decided {} of {changes} changes in the time the server \
                     gives a request; nothing was changed: split the file, or raise \
                     request_timeout_seconds",
                    decided.len()
                )));
            }
        }
        decided.sort_by(|(a, ..), (b, ..)| (a.line, &a.flag).cmp(&(b.line, &b.flag)));
        Ok(decided)
    }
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
    /// changed meanwhile refuses the change too, so that it can't undo a disable or an off made
    /// after it was asked, and so does the removal of the device it is for.
    pub(super) async fn decided(
        &self,
        transaction: Transaction<'static, Any>,
        caller: &Caller,
        needs: Needs<'_>,
        proposed: Vec<Proposed>,
    ) -> Result<(Transaction<'static, Any>, Caller), Error> {
        self.decided_by(transaction, caller, needs, proposed, None)
            .await
    }

    /// As `decided`, for changes that can be too many to ask about in one request: they are
    /// refused when the hooks have not decided them `until` then.
    pub(super) async fn decided_by(
        &self,
        mut transaction: Transaction<'static, Any>,
        caller: &Caller,
        needs: Needs<'_>,
        mut proposed: Vec<Proposed>,
        until: Option<Instant>,
    ) -> Result<(Transaction<'static, Any>, Caller), Error> {
        proposed.retain(|proposed| proposed.change.can_turn_on());
        let registered = decision_hooks::registered(&mut transaction, &caller.project).await?;
        let plugins = plugins::hooks(&mut transaction, &caller.project).await?;
        if (registered.is_empty() && plugins.is_empty()) || proposed.is_empty() {
            return Ok((transaction, caller.clone()));
        }
        let last: i64 = sqlx::query_scalar("SELECT coalesce(max(id), 0) FROM change_log")
            .fetch_one(&mut *transaction)
            .await?;
        let flags: BTreeSet<String> = proposed.iter().map(|one| one.flag.clone()).collect();
        let named: Vec<&String> = flags.iter().collect();
        let mut templates: Vec<(String, String)> = Vec::new();
        for chunk in named.chunks(500) {
            let marks: Vec<String> = (0..chunk.len()).map(|at| format!("${}", at + 2)).collect();
            let sql = format!(
                "SELECT name, template FROM flags WHERE project = $1 AND template IS NOT NULL \
                 AND name IN ({})",
                marks.join(", ")
            );
            let mut query = sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(&caller.project);
            for name in chunk {
                query = query.bind(name.as_str());
            }
            templates.extend(query.fetch_all(&mut *transaction).await?);
        }
        let asked: Vec<&str> = flags.iter().map(String::as_str).collect();
        let attachments =
            super::attachments::of_named(&mut transaction, &caller.project, &asked).await?;
        drop(transaction);

        // A file is refused for its first line that is denied.
        proposed.sort_by(|a, b| (a.line, &a.flag).cmp(&(b.line, &b.flag)));
        let deciders = Deciders {
            api: self,
            caller,
            registered,
            plugins,
            templates: templates.into_iter().collect(),
            attachments,
        };
        let decided = deciders.decide(proposed, until).await?;

        let mut sentences: Vec<(Option<usize>, String)> = Vec::new();
        let mut denied = Vec::new();
        let mut unanswered = Vec::new();
        let mut unasked = None;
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
                    Verdict::Unasked(why) => {
                        unasked.get_or_insert_with(|| format!("{who} could not be asked ({why})"));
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
        if let Some(unasked) = unasked {
            return Err(Error::Unable(format!(
                "{unasked}; nothing was changed: try again"
            )));
        }
        let caller = self.current(&mut transaction, caller).await?;
        needs.access(&mut transaction, &caller).await?;
        if let Reach::Device(device) = needs.reach {
            let removed: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM change_log
                 WHERE id > $1 AND project = $2 AND action = 'delete_device'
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
        if let Some(flag) = changed_since(&mut transaction, &caller.project, last, &flags).await? {
            return Err(Error::Conflict(format!(
                "the flag \"{flag}\" changed while its decision hooks were deciding; try again"
            )));
        }
        if let Some((flag, takes)) = needs.flag {
            may_change(&mut transaction, &caller, flag, takes).await?;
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
    pub(super) async fn current(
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
                        "the plugin was turned off or changed, or its project renamed, while \
                         its change was decided"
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
    // The plugins asked beside them, so the project's admins see every one that is asked.
    let plugins: Vec<Value> = plugins::hooks(&mut connection, &caller.project)
        .await?
        .into_iter()
        .map(|hook| {
            json!({
                "plugin": hook.name,
                "timeout_ms": hook.timeout_ms,
                "on_no_answer": hook.on_no_answer,
            })
        })
        .collect();
    Ok(Json(json!({"hooks": listed, "plugins": plugins})).into_response())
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
    api.log(&mut transaction, &caller, "edit_decision_hook", detail)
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
