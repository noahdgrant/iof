//! Narrowing the limits of many flags in one change (IOF-371, IOF-372), and counting what it
//! would do before it is made (IOF-320). See "Narrowing limits" in `design/server.md`.
//!
//! It moves devices only toward off, so no decision hook is asked (IOF-224).

use axum::extract::{Extension, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::post;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{Any, Transaction};

use super::listing::Key;
use super::moves::{self, Moves, Regrouped};
use super::{
    Answer, Api, Body, Changing, Error, Limits, flags_asked, needs, project_devices, write_limits,
};
use crate::keys::Caller;
use crate::roles::{self, Permission};
use crate::teams;

/// The change log's action for a narrowing of many flags, whose entry names each flag.
pub(super) const LOGGED: &str = "narrow_limits";

pub(super) fn routes() -> Router<Api> {
    Router::new()
        .route("/v1/flag-limits/narrowing", post(narrow))
        .route("/v1/flag-limits/narrowing/preview", post(preview))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Narrowing {
    flags: Selector,
    /// What every chosen flag's limits are narrowed by.
    limits: Limits,
}

/// The flags a change to many flags chooses: every flag, or those that all the criteria
/// given hold for.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Selector {
    #[serde(default)]
    all: bool,
    /// These flags, each of which must exist.
    #[serde(default)]
    names: Option<Vec<String>>,
    /// A name pattern, in which `*` stands for any text and `?` for any one character.
    #[serde(default)]
    name: Option<String>,
    /// A lifecycle state.
    #[serde(default)]
    state: Option<String>,
    /// The flag template a flag was made from.
    #[serde(default)]
    template: Option<String>,
    /// An owner, as `KIND:ID`.
    #[serde(default)]
    owner: Option<String>,
    /// A flag field's value, as `NAME=VALUE`.
    #[serde(default)]
    field: Option<String>,
}

impl Selector {
    /// The names of the flags of the caller's project it chooses, in order. A caller limited
    /// to its own flags is refused them all when it chooses one it does not own, naming
    /// each such flag (IOF-173).
    pub(super) async fn chosen(
        &self,
        transaction: &mut Transaction<'static, Any>,
        caller: &Caller,
    ) -> Result<Vec<String>, Error> {
        let criteria = [
            self.names.as_ref().map(|_| ""),
            self.name.as_deref(),
            self.state.as_deref(),
            self.template.as_deref(),
            self.owner.as_deref(),
            self.field.as_deref(),
        ];
        if !self.all && criteria.iter().all(Option::is_none) {
            return Err(Error::BadRequest(
                "choose the flags: all of them with \"all\": true, or by names, name, state, \
                 template, owner or field"
                    .to_owned(),
            ));
        }
        let mut given = Vec::new();
        for (parameter, value) in [("state", &self.state), ("owner", &self.owner)] {
            if let Some(value) = value {
                given.push((parameter.to_owned(), value.clone()));
            }
        }
        let mut list = flags_asked(caller, given)?;
        if let Some(template) = &self.template {
            let template = list.bind(template.as_str());
            list.only(format!("t.template = {template}"));
        }
        if let Some(field) = &self.field {
            let (name, value) = field
                .split_once('=')
                .ok_or_else(|| Error::BadRequest("field is NAME=VALUE".to_owned()))?;
            let name = list.bind(name);
            let value = list.bind(value);
            list.only(format!(
                "EXISTS (SELECT 1 FROM flag_fields f WHERE f.project = t.project \
                 AND f.flag = t.name AND f.name = {name} AND f.value = {value})"
            ));
        }
        if let Some(names) = &self.names {
            missing(transaction, &caller.project, names).await?;
            let names = list.bind_all(names);
            list.only(format!("t.name IN {names}"));
        }
        let page = list.page(transaction).await?;
        let mut chosen: Vec<String> = page
            .ids
            .into_iter()
            .filter_map(|id| match id {
                Key::Text(name) => Some(name),
                Key::Number(_) => None,
            })
            .filter(|name| {
                self.name
                    .as_deref()
                    .is_none_or(|pattern| matches(pattern, name))
            })
            .collect();
        chosen.sort();
        if chosen.is_empty() {
            return Err(Error::NotFound("no flag is chosen".to_owned()));
        }
        if caller.own_flags() {
            let owned = teams::owned(transaction, caller).await?;
            let others: Vec<String> = chosen
                .iter()
                .filter(|flag| !owned.contains(flag))
                .cloned()
                .collect();
            if !others.is_empty() {
                let named = quoted(&others);
                let message = format!(
                    "this needs ownership of the flags {named}, and {} is an editor, who changes \
                     only the flags they or their teams own",
                    caller.called()
                );
                return Err(Error::Flags(StatusCode::FORBIDDEN, message, others));
            }
        }
        Ok(chosen)
    }
}

/// The flags named in quotes, one after another.
pub(super) fn quoted(flags: &[String]) -> String {
    let named: Vec<String> = flags.iter().map(|flag| format!("\"{flag}\"")).collect();
    named.join(", ")
}

/// Refuses `names` when a flag of them is not in the project, naming each that is not.
async fn missing(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    names: &[String],
) -> Result<(), Error> {
    let there: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM flags WHERE project = $1
         AND name IN (SELECT value FROM json_each($2))",
    )
    .bind(project)
    .bind(serde_json::to_string(names).expect("names are JSON"))
    .fetch_all(&mut **transaction)
    .await?;
    let gone: Vec<String> = names
        .iter()
        .filter(|name| !there.contains(name))
        .map(|name| format!("\"{name}\""))
        .collect();
    match gone.as_slice() {
        [] => Ok(()),
        [one] => Err(Error::NotFound(format!("no flag is named {one}"))),
        _ => Err(Error::NotFound(format!(
            "no flags are named {}",
            gone.join(", ")
        ))),
    }
}

/// Whether `name` matches `pattern`, in which `*` stands for any text, even none, and `?`
/// for any one character.
fn matches(pattern: &str, name: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let name: Vec<char> = name.chars().collect();
    // The pattern's place to go back to after its last `*`, and the name's place then.
    let (mut at, mut of) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while of < name.len() {
        match pattern.get(at) {
            Some('*') => {
                star = Some((at + 1, of));
                at += 1;
            }
            Some(&one) if one == '?' || one == name[of] => {
                at += 1;
                of += 1;
            }
            _ => match star {
                Some((after, from)) => {
                    at = after;
                    of = from + 1;
                    star = Some((after, from + 1));
                }
                None => return false,
            },
        }
    }
    pattern[at..].iter().all(|one| *one == '*')
}

/// One chosen flag, as it is and as the narrowing leaves it.
struct Narrowed {
    flag: String,
    before: moves::Flag,
    after: Limits,
}

impl Narrowed {
    fn shown(&self) -> Value {
        json!({"flag": self.flag, "before": self.before.limits, "after": self.after})
    }
}

/// Refuses what the narrowing would be refused for, and answers each flag it chooses with
/// its limits narrowed.
async fn planned(
    transaction: &mut Transaction<'static, Any>,
    caller: &Caller,
    narrowing: &Narrowing,
) -> Result<Vec<Narrowed>, Error> {
    needs(caller, Permission::FlagsLimits)?;
    let by = &narrowing.limits;
    if by.firmware.is_empty() && by.hardware.is_empty() {
        return Err(Error::BadRequest(
            "narrowing needs a firmware or a hardware limit".to_owned(),
        ));
    }
    by.rows()?;
    let chosen = narrowing.flags.chosen(transaction, caller).await?;
    let mut narrowed = Vec::with_capacity(chosen.len());
    let mut refusals = Vec::new();
    let mut emptied = Vec::new();
    for flag in chosen {
        let before = moves::stored(transaction, &caller.project, &flag).await?;
        match before.limits.narrowed_existing(by) {
            Ok(after) => narrowed.push(Narrowed {
                flag,
                before,
                after,
            }),
            Err(empty) => {
                refusals.push(empty.refusal(&flag));
                emptied.push(flag);
            }
        }
    }
    if !emptied.is_empty() {
        let message = format!("nothing was narrowed: {}", refusals.join("; "));
        return Err(Error::Flags(StatusCode::CONFLICT, message, emptied));
    }
    Ok(narrowed)
}

/// Narrows the limits of every chosen flag in one transaction, and answers each flag with
/// its limits before and after.
async fn narrow(
    api: Changing,
    Extension(caller): Extension<Caller>,
    Body(narrowing): Body<Narrowing>,
) -> Answer {
    let mut transaction = api.begin().await?;
    let narrowed = planned(&mut transaction, &caller, &narrowing).await?;
    for one in &narrowed {
        write_limits(&mut transaction, &caller.project, &one.flag, &one.after).await?;
        // Each flag's limits are set, as a change to that flag alone would tell.
        let told = json!({"flag": one.flag, "firmware": one.after.firmware,
            "hardware": one.after.hardware});
        api.tell(&mut transaction, &caller, "set_limits", &told)
            .await?;
    }
    let changes: Vec<Value> = narrowed.iter().map(Narrowed::shown).collect();
    let flags: Vec<&str> = narrowed.iter().map(|one| one.flag.as_str()).collect();
    let detail = json!({"flags": flags, "limits": narrowing.limits, "changes": changes});
    api.log(&mut transaction, &caller, LOGGED, detail).await?;
    transaction.commit().await?;
    Ok(Json(json!({"flags": changes})).into_response())
}

/// Refuses what narrowing would refuse, and counts what it would do to devices, flag by
/// flag, as the preview of one flag's limits does. It changes and logs nothing.
async fn preview(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    Body(narrowing): Body<Narrowing>,
) -> Answer {
    let answer = api
        .plugins
        .snapshots()
        .read(async move |transaction| {
            let narrowed = planned(transaction, &caller, &narrowing).await?;
            let mut flags: Vec<Value> = narrowed.iter().map(Narrowed::shown).collect();
            if !roles::has(&caller, Permission::DevicesRead) {
                return Ok::<_, Error>(json!({"flags": flags}));
            }
            let afters: Vec<moves::Flag> = narrowed
                .iter()
                .map(|one| moves::Flag {
                    limits: one.after.clone(),
                    ..one.before.clone()
                })
                .collect();
            let sides: Vec<(&str, Option<&moves::Flag>, Option<&moves::Flag>)> = narrowed
                .iter()
                .zip(&afters)
                .map(|(one, after)| (one.flag.as_str(), Some(&one.before), Some(after)))
                .collect();
            let mut moves = Moves::of(&caller.project, &sides, Regrouped::default());
            while moves.slice(transaction).await? {}
            for ((_, effect, _), shown) in moves.found().zip(&mut flags) {
                shown["effect"] = json!(effect);
            }
            let devices = project_devices(transaction, &caller).await?.len();
            Ok(json!({"devices": devices, "flags": flags}))
        })
        .await?;
    Ok(Json(answer).into_response())
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn a_pattern_matches_any_text_for_a_star_and_one_character_for_a_question_mark() {
        for (pattern, name) in [
            ("radio-*", "radio-"),
            ("radio-*", "radio-new"),
            ("*-radio", "new-radio"),
            ("*e*", "screen"),
            ("r?dio", "radio"),
            ("*", ""),
            ("a*b*c", "aXbYbZc"),
            ("exact", "exact"),
        ] {
            assert!(matches(pattern, name), "{pattern} {name}");
        }
        for (pattern, name) in [
            ("radio-*", "radio"),
            ("r?dio", "rdio"),
            ("a*b*c", "aXbYbZ"),
            ("exact", "exactly"),
            ("", "a"),
        ] {
            assert!(!matches(pattern, name), "{pattern} {name}");
        }
    }
}
