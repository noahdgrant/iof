//! Rollout schedules (IOF-209 to IOF-215, IOF-235, IOF-236): the first plugin shipped with
//! `iof-server`. A schedule moves a percentage rollout through ordered steps, each a
//! percentage and a wait. See `design/rollout-schedules.md`.
//!
//! The server makes a new instance for each call, so everything a schedule is lives in the
//! plugin's storage, one key for each schedule, and a call reads it first. The server runs
//! one call of a plugin at a time, so no call reads what another is writing.
//!
//! A schedule template is a named set of steps, share and revert limit that a new schedule can
//! name, kept under a key of its own beside the schedules. A schedule copies what its schedule
//! template held when it is created. See
//! `design/rollout-schedules/decisions/2026-12-18-schedule-template-create-edit.md`.
//!
//! A call can end at any point, when the server stops. So a change to a flag is written
//! down as coming before it is made, and a later call settles whether it was.

use std::collections::{HashMap, HashSet};

use iof_plugin::{
    Access, Action, Attachment, Check, Description, Event, Listed, Plugin, Request, Schema,
    StatusLine, host, line,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

mod reader;
use reader::Reader;

/// The attachment of a flag or a flag template that names the schedule template a create with
/// neither steps nor a schedule template copies (IOF-403).
const ROLLOUT: &str = "rollout";

/// The one timer: when it is due, the schedules that are running are looked at.
const TIMER: &str = "tick";

/// How long to wait before looking again at a schedule whose step has waited its time,
/// and the longest to go without looking at one that is waiting, so that reverts are seen.
const RECHECK_MS: i64 = 30_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Step {
    percent: u8,
    wait_seconds: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum State {
    Running,
    Paused,
    /// By an operator, or by the flag being disabled or deleted. Never runs again.
    Stopped,
    /// Every step has run, waited and been confirmed.
    Done,
}

impl State {
    fn live(self) -> bool {
        matches!(self, State::Running | State::Paused)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Schedule {
    /// The project whose keys hold it, under the name the grant gives it in this call. It is
    /// not stored, so a rename of the project changes nothing of the schedule.
    #[serde(skip)]
    project: String,
    flag: String,
    /// The group the percentage is for, or `None` for all devices.
    group: Option<String>,
    steps: Vec<Step>,
    /// The share of a step's devices that must have confirmed the flag, of 100.
    confirmed_percent: u8,
    /// Pause when more devices than this have reverted the flag.
    revert_limit: Option<u64>,
    /// The step now applied, counting from 0.
    step: usize,
    state: State,
    /// When the current step was applied, or the schedule was resumed. Unix milliseconds.
    since: i64,
    /// Why it is paused, stopped or done.
    reason: String,
    /// Why a running schedule is waiting, as of the last time it was looked at.
    note: String,
    /// Who created it. A schedule kept before it had this name holds none.
    #[serde(default)]
    created_by: String,
    /// The setting this schedule last made, such as `25%`.
    applied: String,
    /// Of the flag's settings, limits and whether it is disabled, as the schedule left them. A flag that is not
    /// as left was changed by someone else.
    fingerprint: u64,
    /// A change a schedule of the flag was about to make, not yet seen to be made.
    #[serde(default)]
    coming: Option<Coming>,
    /// The schedule template the steps were copied from when it was created, if any.
    #[serde(default)]
    schedule_template: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Coming {
    /// Of the flag as the change leaves it.
    fingerprint: u64,
    /// The change is this schedule's next step, and not another schedule's.
    step: bool,
}

impl Schedule {
    fn target(&self) -> String {
        match &self.group {
            Some(group) => format!("{} for group {group}", self.flag),
            None => format!("{} for all devices", self.flag),
        }
    }

    fn advance(&mut self, now: i64) {
        self.step += 1;
        self.since = now;
        self.applied = format!("{}%", self.steps[self.step].percent);
        self.note = String::new();
    }

    fn step_text(&self) -> String {
        format!(
            "step {} of {} ({}%)",
            self.step + 1,
            self.steps.len(),
            self.steps[self.step].percent
        )
    }

    fn shown(&self) -> Value {
        json!({
            "project": self.project,
            "flag": self.flag,
            "group": self.group,
            "state": self.state,
            "step": self.step + 1,
            "steps": self.steps,
            "percent": self.steps[self.step].percent,
            "confirmed_percent": self.confirmed_percent,
            "revert_limit": self.revert_limit,
            "since": self.since,
            "reason": self.reason,
            "waiting": if self.state == State::Running { &self.note } else { "" },
            "created_by": self.created_by,
            "schedule_template": self.schedule_template,
        })
    }
}

/// An event of the plugin's own, for webhooks and other plugins.
struct Told {
    project: String,
    event: &'static str,
    data: Value,
}

fn told(schedule: &Schedule, event: &'static str, by: &str) -> Told {
    Told {
        project: schedule.project.clone(),
        event,
        data: json!({
            "flag": schedule.flag,
            "group": schedule.group,
            "step": schedule.step + 1,
            "steps": schedule.steps.len(),
            "percent": schedule.steps[schedule.step].percent,
            "reason": schedule.reason,
            "by": by,
        }),
    }
}

/// Tells the events. A failure to tell is logged: the change they tell of is made.
fn tell(events: Vec<Told>) {
    for Told {
        project,
        event,
        data,
    } in events
    {
        if let Err(error) = host::emit(&project, event, &data.to_string()) {
            host::log(&format!("cannot tell of {event}: {error:?}"));
        }
    }
}

// Storage.

/// A schedule's key, in its project's keys.
fn key(flag: &str, group: Option<&str>) -> String {
    json!([flag, group]).to_string()
}

fn stored(project: &str, key: &str) -> Result<Option<Schedule>, String> {
    let Some(bytes) =
        host::storage_get(Some(project), key).map_err(|e| format!("cannot read storage: {e:?}"))?
    else {
        return Ok(None);
    };
    let mut schedule: Schedule = serde_json::from_slice(&bytes)
        .map_err(|error| format!("a stored schedule is unreadable: {error}"))?;
    project.clone_into(&mut schedule.project);
    Ok(Some(schedule))
}

fn save(schedule: &Schedule) -> Result<(), String> {
    let key = key(&schedule.flag, schedule.group.as_deref());
    let bytes = serde_json::to_vec(schedule).map_err(|error| error.to_string())?;
    host::storage_set(Some(&schedule.project), &key, &bytes)
        .map_err(|e| format!("cannot keep the schedule: {e:?}"))
}

/// The schedules of every project the plugin is granted.
fn all() -> Result<Vec<Schedule>, String> {
    let mut schedules = Vec::new();
    for project in host::projects() {
        let keys = host::storage_keys(Some(&project))
            .map_err(|e| format!("cannot read storage: {e:?}"))?;
        // A schedule's key is a JSON array; a schedule template's starts with its prefix.
        for name in keys.iter().filter(|name| name.starts_with('[')) {
            schedules.extend(stored(&project, name)?);
        }
    }
    schedules.sort_by(|a, b| (&a.project, &a.flag, &a.group).cmp(&(&b.project, &b.flag, &b.group)));
    Ok(schedules)
}

fn now() -> Result<i64, String> {
    host::now()
        .map(|now| i64::try_from(now).unwrap_or(i64::MAX))
        .map_err(|e| format!("cannot read the clock: {e:?}"))
}

/// Sets the timer for the soonest time a running schedule needs looking at, or cancels it
/// when none is running.
fn rearm(schedules: &[Schedule], now: i64) -> Result<(), String> {
    let soonest = schedules
        .iter()
        .filter(|schedule| schedule.state == State::Running)
        .map(|schedule| {
            let wait = i64::try_from(schedule.steps[schedule.step].wait_seconds)
                .unwrap_or(i64::MAX)
                .saturating_mul(1000);
            let ends = schedule.since.saturating_add(wait);
            if now < ends {
                ends.min(now.saturating_add(RECHECK_MS))
            } else {
                now.saturating_add(RECHECK_MS)
            }
        })
        .min();
    let set = match soonest {
        Some(due) => host::set_timer(TIMER, u64::try_from(due - now).unwrap_or(0)),
        None => host::cancel_timer(TIMER),
    };
    set.map_err(|error| format!("cannot set the timer: {error:?}"))
}

// Moving a schedule.

fn pause(schedule: &mut Schedule, reason: String, events: &mut Vec<Told>) {
    schedule.state = State::Paused;
    schedule.reason = reason;
    schedule.note = String::new();
    events.push(told(schedule, "paused", "rollout-schedules"));
}

fn stop(schedule: &mut Schedule, reason: String, by: &str, events: &mut Vec<Told>) {
    schedule.state = State::Stopped;
    schedule.reason = reason;
    schedule.note = String::new();
    events.push(told(schedule, "stopped", by));
}

/// The text of an API refusal.
fn why(status: u16, body: &Value) -> String {
    let said = body["error"].as_str().unwrap_or("no reason given");
    format!("{status}: {said}")
}

/// Makes `percent` the setting of the target, as an operator's call to the API does, with
/// the plugin's level: the change is checked, put to decision hooks and logged as the plugin's.
fn apply(project: &str, flag: &str, group: Option<&str>, percent: u8) -> Result<(), String> {
    let path = match group {
        Some(group) => format!(
            "/v1/flags/{}/settings/groups/{}",
            reader::segment(flag),
            reader::segment(group)
        ),
        None => format!("/v1/flags/{}/settings/all", reader::segment(flag)),
    };
    let value = json!({"value": format!("{percent}%")});
    let (status, body) = reader::call(project, "PUT", &path, Some(&value))?;
    if (200..300).contains(&status) {
        Ok(())
    } else {
        Err(why(status, &body))
    }
}

/// Makes `percent` the setting of a flag's target as a schedule's own change: the step of
/// `schedules[stepper]`, or without one the first step of a schedule not yet kept. Every
/// running schedule of the flag that is in step with it is told the change is coming
/// before it is made, and that it was made after. So none takes it for someone else's,
/// however the call ends. One already out of step stays so, and pauses. Returns the
/// fingerprint of the flag as the change left it, or why the change was refused.
fn change(
    schedules: &mut [Schedule],
    stepper: Option<usize>,
    project: &str,
    target: &Target,
    percent: u8,
    now: i64,
    reader: &mut Reader,
) -> Result<Result<u64, String>, String> {
    let (flag, group) = (target.flag.as_str(), target.group.as_deref());
    let deleted = || "the flag was deleted".to_owned();
    let mut expected = reader.flag(project, flag)?.ok_or_else(deleted)?;
    let before = reader::fingerprint(&expected);
    let value = json!(format!("{percent}%"));
    match group {
        Some(group) => expected["settings"]["groups"][group] = value,
        None => expected["settings"]["all_devices"] = value,
    }
    let coming = reader::fingerprint(&expected);
    let told_of: Vec<usize> = (0..schedules.len())
        .filter(|&at| {
            let other = &schedules[at];
            other.project == project
                && other.flag == flag
                && other.state == State::Running
                && other.fingerprint == before
        })
        .collect();
    for &at in &told_of {
        schedules[at].coming = Some(Coming {
            fingerprint: coming,
            step: stepper == Some(at),
        });
        save(&schedules[at])?;
    }
    if let Err(refused) = apply(project, flag, group, percent) {
        for &at in &told_of {
            schedules[at].coming = None;
            save(&schedules[at])?;
        }
        return Ok(Err(refused));
    }
    reader.forget_flags();
    let after = reader::fingerprint(&reader.flag(project, flag)?.ok_or_else(deleted)?);
    for &at in &told_of {
        let schedule = &mut schedules[at];
        schedule.fingerprint = after;
        schedule.coming = None;
        if stepper == Some(at) {
            schedule.advance(now);
            // Told before the step is kept: a call that ends between tells of it again,
            // where the other way round would never tell of it.
            tell(vec![told(schedule, "step", "rollout-schedules")]);
        }
        save(schedule)?;
    }
    Ok(Ok(after))
}

/// Settles a change that was coming when a call ended before seeing it made. A flag that
/// now is as the change leaves it had it made, and a flag that isn't did not, or has been
/// changed since, which the next look finds. The flag being disabled since is not such a change: the step
/// before it was still taken.
fn settle(schedule: &mut Schedule, now: i64, reader: &mut Reader) -> Result<(), String> {
    let Some(coming) = schedule.coming else {
        return Ok(());
    };
    if let Some(mut flag) = reader.flag(&schedule.project, &schedule.flag)? {
        flag["disabled"] = Value::Null;
        // A change that leaves the flag as it was is made again, which changes nothing.
        if reader::fingerprint(&flag) == coming.fingerprint
            && coming.fingerprint != schedule.fingerprint
        {
            schedule.fingerprint = coming.fingerprint;
            if coming.step {
                schedule.advance(now);
                tell(vec![told(schedule, "step", "rollout-schedules")]);
            }
        }
    }
    schedule.coming = None;
    save(schedule)
}

/// What the devices of a step show.
struct Devices {
    /// Devices the flag is on for, or that reverted it.
    count: u64,
    confirmed: u64,
    reverted: u64,
}

fn devices(reader: &mut Reader, schedule: &Schedule) -> Result<Devices, String> {
    let members: Option<HashSet<String>> = match &schedule.group {
        Some(group) => Some(reader.group(&schedule.project, group)?),
        None => None,
    };
    let mut seen = Devices {
        count: 0,
        confirmed: 0,
        reverted: 0,
    };
    for device in reader.devices(&schedule.project)? {
        let id = device["id"].as_str().unwrap_or_default();
        if members
            .as_ref()
            .is_some_and(|members| !members.contains(id))
        {
            continue;
        }
        let Some(flag) = device["flags"]
            .as_array()
            .and_then(|flags| flags.iter().find(|flag| flag["name"] == schedule.flag))
        else {
            continue;
        };
        let reverted = flag["resolution"] == "reverted" || flag["state"] == "reverted";
        // A device set on by its own setting is not the rollout's.
        let in_rollout = flag["resolution"] == "on" && flag["level"] != "device";
        if reverted {
            seen.reverted += 1;
        }
        if reverted || in_rollout {
            seen.count += 1;
            if flag["state"] == "confirmed" {
                seen.confirmed += 1;
            }
        }
    }
    Ok(seen)
}

/// Looks at a running schedule, and pauses, stops or ends it as it should. Returns the
/// percentage of its next step when that is due.
fn look(
    schedule: &mut Schedule,
    now: i64,
    reader: &mut Reader,
    events: &mut Vec<Told>,
) -> Result<Option<u8>, String> {
    settle(schedule, now, reader)?;
    let Some(flag) = reader.flag(&schedule.project, &schedule.flag)? else {
        let reason = "the flag was deleted".to_owned();
        stop(schedule, reason, "rollout-schedules", events);
        return Ok(None);
    };
    if let Some(state) = closed(&flag["state"]) {
        let reason = format!("the flag was closed as {state}");
        stop(schedule, reason, "rollout-schedules", events);
        return Ok(None);
    }
    if reader::disabled(&flag)? {
        let reason = "the flag was disabled".to_owned();
        stop(schedule, reason, "rollout-schedules", events);
        return Ok(None);
    }
    if reader::frozen(&flag)? {
        pause(schedule, "the flag was frozen".to_owned(), events);
        return Ok(None);
    }
    if reader::fingerprint(&flag) != schedule.fingerprint {
        let reason = "the flag was changed by something other than the schedule".to_owned();
        pause(schedule, reason, events);
        return Ok(None);
    }
    let step = schedule.steps[schedule.step].clone();
    let seen = devices(reader, schedule)?;
    if let Some(limit) = schedule.revert_limit
        && seen.reverted > limit
    {
        let reason = format!(
            "{} of the step's {} devices reverted the flag, past the limit of {limit}",
            seen.reverted, seen.count
        );
        pause(schedule, reason, events);
        return Ok(None);
    }
    let ends = schedule.since.saturating_add(
        i64::try_from(step.wait_seconds)
            .unwrap_or(i64::MAX)
            .saturating_mul(1000),
    );
    if now < ends {
        schedule.note = format!(
            "waiting out the step's wait of {} s, {} s left",
            step.wait_seconds,
            (ends - now + 999) / 1000
        );
        return Ok(None);
    }
    if seen.count > 0 && seen.confirmed * 100 < u64::from(schedule.confirmed_percent) * seen.count {
        schedule.note = format!(
            "waiting for {}% of the step's {} devices to confirm the flag, and {} have",
            schedule.confirmed_percent, seen.count, seen.confirmed
        );
        return Ok(None);
    }
    if schedule.step + 1 >= schedule.steps.len() {
        schedule.state = State::Done;
        schedule.reason = "every step is done".to_owned();
        schedule.note = String::new();
        events.push(told(schedule, "done", "rollout-schedules"));
        return Ok(None);
    }
    Ok(Some(schedule.steps[schedule.step + 1].percent))
}

/// Looks at the schedule `schedules[at]`, takes its step when due, and keeps it.
fn look_and_step(
    schedules: &mut [Schedule],
    at: usize,
    now: i64,
    reader: &mut Reader,
) -> Result<(), String> {
    let mut events = Vec::new();
    let next = look(&mut schedules[at], now, reader, &mut events)?;
    if let Some(next) = next {
        let project = schedules[at].project.clone();
        let target = Target {
            flag: schedules[at].flag.clone(),
            group: schedules[at].group.clone(),
        };
        match change(schedules, Some(at), &project, &target, next, now, reader)? {
            Ok(_) => return Ok(()),
            Err(refused) => {
                let reason = format!("the step to {next}% was refused: {refused}");
                pause(&mut schedules[at], reason, &mut events);
            }
        }
    }
    // Told before it is kept, as a step is.
    tell(events);
    save(&schedules[at])
}

/// Looks at every schedule that is running, keeps them and re-arms the timer.
fn look_at_all(now: i64) -> Result<(), String> {
    let mut reader = Reader::default();
    let mut schedules = all()?;
    // Every change still coming is settled first, so that a step taken below is told to
    // every schedule that is in step. One that can't be settled now is settled in its look.
    for schedule in &mut schedules {
        if schedule.state == State::Running
            && let Err(trouble) = settle(schedule, now, &mut reader)
        {
            host::log(&format!("cannot settle a change: {trouble}"));
        }
    }
    for at in 0..schedules.len() {
        if schedules[at].state != State::Running {
            continue;
        }
        // A flag that can't be read now is looked at again next time.
        if let Err(trouble) = look_and_step(&mut schedules, at, now, &mut reader) {
            schedules[at].note = format!("cannot look at the flag: {trouble}");
            save(&schedules[at])?;
        }
    }
    rearm(&schedules, now)
}

// What operators ask.

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Target {
    flag: String,
    #[serde(default)]
    group: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    flag: String,
    #[serde(default)]
    group: Option<String>,
    #[serde(default)]
    steps: Option<Vec<Step>>,
    #[serde(default)]
    confirmed_percent: Option<u8>,
    #[serde(default)]
    revert_limit: Option<u64>,
    #[serde(default)]
    schedule_template: Option<String>,
}

/// What an edit asks: the step it was made at, and the plan by hand or a schedule template's.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    flag: String,
    #[serde(default)]
    group: Option<String>,
    /// The step the person saw the schedule at, counting from 1 as `list` shows it.
    step: usize,
    #[serde(default)]
    steps: Option<Vec<Step>>,
    #[serde(default)]
    confirmed_percent: Option<u8>,
    #[serde(default)]
    revert_limit: Option<u64>,
    #[serde(default)]
    schedule_template: Option<String>,
}

/// A named set of steps, share and revert limit, which a new schedule copies.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ScheduleTemplate {
    name: String,
    steps: Vec<Step>,
    confirmed_percent: u8,
    #[serde(default)]
    revert_limit: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Named {
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OfFlag {
    flag: String,
}

/// What a schedule template's key starts with, in its project's keys.
const SCHEDULE_TEMPLATE: &str = "schedule-template:";

fn schedule_template_key(name: &str) -> String {
    format!("{SCHEDULE_TEMPLATE}{name}")
}

fn schedule_template(project: &str, name: &str) -> Result<Option<ScheduleTemplate>, String> {
    let Some(bytes) = host::storage_get(Some(project), &schedule_template_key(name))
        .map_err(|e| format!("cannot read storage: {e:?}"))?
    else {
        return Ok(None);
    };
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|error| format!("a stored schedule template is unreadable: {error}"))
}

fn known_schedule_template(project: &str, name: &str) -> Result<ScheduleTemplate, String> {
    schedule_template(project, name)?
        .ok_or_else(|| format!("no schedule template is named \"{name}\""))
}

/// Refuses steps and a share that make no schedule.
fn checked(steps: &[Step], confirmed_percent: u8) -> Result<(), String> {
    if steps.is_empty() {
        return Err("a schedule needs at least one step".to_owned());
    }
    if let Some(wrong) = steps.iter().find(|step| step.percent > 100) {
        return Err(format!(
            "a step's percent is 0 to 100, not {}",
            wrong.percent
        ));
    }
    if confirmed_percent > 100 {
        return Err("confirmed_percent is 0 to 100".to_owned());
    }
    Ok(())
}

/// What a create asked for, or the schedule template it names, or the one its flag's attachment
/// names.
struct Plan {
    steps: Vec<Step>,
    confirmed_percent: u8,
    revert_limit: Option<u64>,
    schedule_template: Option<String>,
}

fn copied(schedule_template: ScheduleTemplate) -> Plan {
    Plan {
        steps: schedule_template.steps,
        confirmed_percent: schedule_template.confirmed_percent,
        revert_limit: schedule_template.revert_limit,
        schedule_template: Some(schedule_template.name),
    }
}

fn plan(request: &Request, asked: &Create, flag: &Value) -> Result<Plan, String> {
    let project = request.project.as_str();
    if let Some(name) = &asked.schedule_template {
        if asked.steps.is_some()
            || asked.confirmed_percent.is_some()
            || asked.revert_limit.is_some()
        {
            return Err(format!(
                "a create that names a schedule template gives no steps, confirmed_percent or revert_limit: \
                 \"{name}\" gives them all"
            ));
        }
        return Ok(copied(known_schedule_template(project, name)?));
    }
    if let Some(steps) = &asked.steps {
        let confirmed_percent = asked.confirmed_percent.ok_or_else(|| {
            "confirmed_percent is the share of a step's devices that must confirm, and has no \
             default"
                .to_owned()
        })?;
        return Ok(Plan {
            steps: steps.clone(),
            confirmed_percent,
            revert_limit: asked.revert_limit,
            schedule_template: None,
        });
    }
    if asked.confirmed_percent.is_some() || asked.revert_limit.is_some() {
        return Err("give steps with confirmed_percent and revert_limit".to_owned());
    }
    match attached_schedule_template(request, flag)? {
        Ok(schedule_template) => Ok(copied(schedule_template)),
        Err(why) => Err(format!("give steps or a schedule template: {why}")),
    }
}

/// The schedule template the flag's attachment `rollout` names, which a create with neither
/// steps nor a schedule template uses, or why there is none. `create` and
/// `schedule-template-for` both find it here, so they cannot disagree.
fn attached_schedule_template(
    request: &Request,
    flag: &Value,
) -> Result<Result<ScheduleTemplate, String>, String> {
    let attached = flag["attachments"].as_array().and_then(|attachments| {
        attachments.iter().find(|attachment| {
            attachment["plugin"] == request.plugin && attachment["name"] == ROLLOUT
        })
    });
    let Some(name) =
        attached.and_then(|attachment| attachment["value"]["schedule_template"].as_str())
    else {
        return Ok(Err(
            "the flag's rollout names no schedule template".to_owned()
        ));
    };
    Ok(schedule_template(&request.project, name)?.ok_or_else(|| {
        format!("the flag's rollout names \"{name}\", and no schedule template is named \"{name}\"")
    }))
}

/// The schedule template a create of the flag with neither steps nor a schedule template would use, or none and why.
fn schedule_template_for(request: &Request) -> Result<Value, String> {
    let OfFlag { flag } = body(request)?;
    let Some(read) = Reader::default().flag(&request.project, &flag)? else {
        return Err(format!("no flag is named \"{flag}\""));
    };
    Ok(match attached_schedule_template(request, &read)? {
        Ok(schedule_template) => json!({"schedule_template": schedule_template, "reason": null}),
        Err(why) => json!({"schedule_template": null, "reason": why}),
    })
}

/// Refuses a rollout that names a schedule template the project does not have, so that a
/// misspelt name is refused when the flag or the template is saved (IOF-403).
fn rollout_checked(check: &Check) -> Result<(), String> {
    if check.attachment != ROLLOUT {
        return Err(format!("there is no attachment \"{}\"", check.attachment));
    }
    let Some(name) = check.value["schedule_template"].as_str() else {
        return Err("a rollout names a schedule_template".to_owned());
    };
    known_schedule_template(&check.project, name).map(|_| ())
}

fn body<T: for<'a> Deserialize<'a>>(request: &Request) -> Result<T, String> {
    serde_json::from_value(request.body.clone()).map_err(|error| error.to_string())
}

fn existing(request: &Request, target: &Target) -> Result<Schedule, String> {
    let mut schedule = stored(
        &request.project,
        &key(&target.flag, target.group.as_deref()),
    )?
    .ok_or_else(|| {
        format!(
            "there is no schedule for {}",
            match &target.group {
                Some(group) => format!("{} for group {group}", target.flag),
                None => format!("{} for all devices", target.flag),
            }
        )
    })?;
    settle(&mut schedule, now()?, &mut Reader::default())?;
    Ok(schedule)
}

fn create(request: &Request) -> Result<Value, String> {
    let asked: Create = body(request)?;
    if let (Some(steps), Some(confirmed_percent)) = (&asked.steps, asked.confirmed_percent) {
        checked(steps, confirmed_percent)?;
    }
    if let Some(held) = stored(&request.project, &key(&asked.flag, asked.group.as_deref()))?
        && held.state.live()
    {
        return Err(format!(
            "{} already has a schedule, which is {}: stop it first",
            held.target(),
            serde_json::to_value(held.state)
                .unwrap_or_default()
                .as_str()
                .unwrap_or_default()
        ));
    }
    let mut reader = Reader::default();
    let Some(flag) = reader.flag(&request.project, &asked.flag)? else {
        return Err(format!("no flag is named \"{}\"", asked.flag));
    };
    if let Some(state) = closed(&flag["state"]) {
        return Err(format!("the flag is closed as {state}"));
    }
    if reader::disabled(&flag)? {
        return Err("the flag is disabled".to_owned());
    }
    if reader::frozen(&flag)? {
        return Err("the flag is frozen: unfreeze it first".to_owned());
    }
    let plan = plan(request, &asked, &flag)?;
    checked(&plan.steps, plan.confirmed_percent)?;
    let first = plan.steps[0].percent;
    let now = now()?;
    let mut schedules = all()?;
    for held in &mut schedules {
        if held.state == State::Running
            && (&held.project, &held.flag) == (&request.project, &asked.flag)
        {
            settle(held, now, &mut reader)?;
        }
    }
    let target = Target {
        flag: asked.flag.clone(),
        group: asked.group.clone(),
    };
    let after = change(
        &mut schedules,
        None,
        &request.project,
        &target,
        first,
        now,
        &mut reader,
    )?
    .map_err(|refused| format!("the first step, {first}%, was refused: {refused}"))?;
    let schedule = Schedule {
        project: request.project.clone(),
        flag: asked.flag,
        group: asked.group,
        steps: plan.steps,
        confirmed_percent: plan.confirmed_percent,
        revert_limit: plan.revert_limit,
        step: 0,
        state: State::Running,
        since: now,
        reason: String::new(),
        note: "the first step is applied".to_owned(),
        created_by: request.by.clone(),
        applied: format!("{first}%"),
        fingerprint: after,
        coming: None,
        schedule_template: plan.schedule_template,
    };
    save(&schedule)?;
    rearm(&all()?, now)?;
    tell(vec![told(&schedule, "created", &request.by)]);
    Ok(schedule.shown())
}

fn pause_by(request: &Request) -> Result<Value, String> {
    let mut schedule = existing(request, &body(request)?)?;
    match schedule.state {
        State::Running => {
            let mut events = Vec::new();
            let reason = format!("paused by {}", request.by);
            pause(&mut schedule, reason, &mut events);
            if let Some(event) = events.first_mut() {
                event.data["by"] = json!(request.by);
            }
            save(&schedule)?;
            rearm(&all()?, now()?)?;
            tell(events);
        }
        State::Paused => {}
        State::Stopped | State::Done => {
            return Err(format!("the schedule is over: {}", schedule.reason));
        }
    }
    Ok(schedule.shown())
}

fn resume(request: &Request) -> Result<Value, String> {
    let mut schedule = existing(request, &body(request)?)?;
    match schedule.state {
        State::Paused => {}
        State::Running => return Ok(schedule.shown()),
        State::Stopped | State::Done => {
            return Err(format!("the schedule is over: {}", schedule.reason));
        }
    }
    let mut reader = Reader::default();
    let Some(flag) = reader.flag(&schedule.project, &schedule.flag)? else {
        return Err("the flag was deleted".to_owned());
    };
    if let Some(state) = closed(&flag["state"]) {
        return Err(format!("the flag is closed as {state}"));
    }
    if reader::disabled(&flag)? {
        return Err("the flag is disabled".to_owned());
    }
    if reader::frozen(&flag)? {
        return Err("the flag is frozen: unfreeze it first".to_owned());
    }
    // Resuming accepts the flag as it is now, and waits the step's time again from now. It
    // sets nothing, so a change someone made, a rollback included, stays.
    let now = now()?;
    schedule.fingerprint = reader::fingerprint(&flag);
    schedule.state = State::Running;
    schedule.reason = String::new();
    schedule.since = now;
    schedule.note = format!("resumed by {}", request.by);
    save(&schedule)?;
    rearm(&all()?, now)?;
    tell(vec![told(&schedule, "resumed", &request.by)]);
    Ok(schedule.shown())
}

fn stop_by(request: &Request) -> Result<Value, String> {
    let mut schedule = existing(request, &body(request)?)?;
    if !schedule.state.live() {
        return Err(format!("the schedule is over: {}", schedule.reason));
    }
    let mut events = Vec::new();
    let reason = format!("stopped by {}", request.by);
    stop(&mut schedule, reason, &request.by, &mut events);
    save(&schedule)?;
    rearm(&all()?, now()?)?;
    tell(events);
    Ok(schedule.shown())
}

/// The plan of a schedule, as an edit's event tells it.
fn plan_shown(schedule: &Schedule) -> Value {
    json!({
        "steps": schedule.steps,
        "confirmed_percent": schedule.confirmed_percent,
        "revert_limit": schedule.revert_limit,
        "schedule_template": schedule.schedule_template,
    })
}

/// The plan an edit asks for at the schedule's current step: its own, or the schedule
/// template's steps above the current step's percent after the steps there are now.
fn edited_plan(request: &Request, asked: Edit, schedule: &Schedule) -> Result<Plan, String> {
    let current = schedule.steps[schedule.step].percent;
    let Some(name) = asked.schedule_template else {
        let steps = asked.steps.ok_or_else(|| {
            "an edit gives steps, confirmed_percent and an optional revert_limit, or a schedule \
             template"
                .to_owned()
        })?;
        let confirmed_percent = asked.confirmed_percent.ok_or_else(|| {
            "confirmed_percent is the share of a step's devices that must confirm, and has no \
             default"
                .to_owned()
        })?;
        return Ok(Plan {
            steps,
            confirmed_percent,
            revert_limit: asked.revert_limit,
            schedule_template: None,
        });
    };
    if asked.steps.is_some() || asked.confirmed_percent.is_some() || asked.revert_limit.is_some() {
        return Err(format!(
            "an edit that names a schedule template gives no steps, confirmed_percent or \
             revert_limit: \"{name}\" gives them all"
        ));
    }
    let copied = known_schedule_template(&request.project, &name)?;
    let above: Vec<Step> = copied
        .steps
        .into_iter()
        .filter(|step| step.percent > current)
        .collect();
    if above.is_empty() {
        return Err(format!(
            "the schedule template \"{name}\" has no step above the current step's {current}%"
        ));
    }
    let mut steps = schedule.steps[..=schedule.step].to_vec();
    steps.extend(above);
    Ok(Plan {
        steps,
        confirmed_percent: copied.confirmed_percent,
        revert_limit: copied.revert_limit,
        schedule_template: Some(name),
    })
}

/// Refuses steps that change what the schedule has done: the steps taken, and the current
/// step's percent. The current step's wait may change.
fn keeps_what_is_done(schedule: &Schedule, steps: &[Step]) -> Result<(), String> {
    let at = schedule.step;
    if steps.len() <= at {
        return Err(format!(
            "the schedule is at step {} and an edit keeps the steps up to it, so it gives at \
             least {} steps, not {}",
            at + 1,
            at + 1,
            steps.len()
        ));
    }
    for (number, (was, is)) in schedule.steps[..at].iter().zip(steps).enumerate() {
        if was != is {
            return Err(format!(
                "step {} was taken already, as {}% then {} s, and an edit keeps it",
                number + 1,
                was.percent,
                was.wait_seconds
            ));
        }
    }
    let current = schedule.steps[at].percent;
    if steps[at].percent != current {
        return Err(format!(
            "the current step, step {}, sets {current}%, and an edit keeps that: it changes only \
             the step's wait",
            at + 1
        ));
    }
    Ok(())
}

/// Changes the plan of a running or paused schedule from its current step on (IOF-410). It
/// sets nothing and keeps the state, and the time the step has waited counts toward its new
/// wait.
fn edit(request: &Request) -> Result<Value, String> {
    let asked: Edit = body(request)?;
    let target = Target {
        flag: asked.flag.clone(),
        group: asked.group.clone(),
    };
    let mut schedule = existing(request, &target)?;
    if !schedule.state.live() {
        return Err(format!("the schedule is over: {}", schedule.reason));
    }
    // Made at a step the schedule has left, the edit was made on what is no longer there.
    if asked.step != schedule.step + 1 {
        return Err(format!(
            "the edit was made at step {}, and the schedule is at {}: look at it again",
            asked.step,
            schedule.step_text()
        ));
    }
    let plan = edited_plan(request, asked, &schedule)?;
    checked(&plan.steps, plan.confirmed_percent)?;
    keeps_what_is_done(&schedule, &plan.steps)?;
    let old = plan_shown(&schedule);
    schedule.steps = plan.steps;
    schedule.confirmed_percent = plan.confirmed_percent;
    schedule.revert_limit = plan.revert_limit;
    schedule.schedule_template = plan.schedule_template;
    if schedule.state == State::Running {
        schedule.note = format!("edited by {}", request.by);
    }
    save(&schedule)?;
    rearm(&all()?, now()?)?;
    let mut event = told(&schedule, "edited", &request.by);
    event.data["old"] = old;
    event.data["new"] = plan_shown(&schedule);
    tell(vec![event]);
    Ok(schedule.shown())
}

fn list(request: &Request) -> Result<Value, String> {
    let schedules: Vec<Value> = all()?
        .iter()
        .filter(|schedule| schedule.project == request.project)
        .map(Schedule::shown)
        .collect();
    Ok(json!({"schedules": schedules}))
}

fn schedule_template_written(request: &Request, new: bool) -> Result<Value, String> {
    let asked: ScheduleTemplate = body(request)?;
    if !valid_name(&asked.name) {
        return Err(
            "a schedule template's name is one or more ASCII letters, digits, '-' and '_'"
                .to_owned(),
        );
    }
    checked(&asked.steps, asked.confirmed_percent)?;
    let held = schedule_template(&request.project, &asked.name)?;
    match (new, held.is_some()) {
        (true, true) => {
            return Err(format!(
                "there is already a schedule template named \"{}\": edit it with schedule-template-edit",
                asked.name
            ));
        }
        (false, false) => return Err(format!("no schedule template is named \"{}\"", asked.name)),
        _ => {}
    }
    let bytes = serde_json::to_vec(&asked).map_err(|error| error.to_string())?;
    host::storage_set(
        Some(&request.project),
        &schedule_template_key(&asked.name),
        &bytes,
    )
    .map_err(|e| format!("cannot keep the schedule template: {e:?}"))?;
    serde_json::to_value(&asked).map_err(|error| error.to_string())
}

fn schedule_template_deleted(request: &Request) -> Result<Value, String> {
    let Named { name } = body(request)?;
    known_schedule_template(&request.project, &name)?;
    host::storage_delete(Some(&request.project), &schedule_template_key(&name))
        .map_err(|e| format!("cannot remove the schedule template: {e:?}"))?;
    Ok(json!({"name": name}))
}

fn schedule_templates(request: &Request) -> Result<Value, String> {
    let keys = host::storage_keys(Some(&request.project))
        .map_err(|e| format!("cannot read storage: {e:?}"))?;
    let mut listed = Vec::new();
    for name in keys.iter().filter(|key| key.starts_with(SCHEDULE_TEMPLATE)) {
        if let Some(bytes) = host::storage_get(Some(&request.project), name)
            .map_err(|e| format!("cannot read storage: {e:?}"))?
        {
            let schedule_template: ScheduleTemplate = serde_json::from_slice(&bytes)
                .map_err(|error| format!("a stored schedule template is unreadable: {error}"))?;
            listed.push(schedule_template);
        }
    }
    listed.sort_by(|a, b| a.name.cmp(&b.name));
    let mut choosing = choosing(request)?;
    let listed: Vec<Value> = listed
        .into_iter()
        .map(|schedule_template| {
            let chosen_in = choosing.remove(&schedule_template.name).unwrap_or_default();
            let mut shown = json!(schedule_template);
            shown["chosen_in"] = json!(chosen_in);
            shown
        })
        .collect();
    // A rollout whose schedule template has been deleted since names one no longer listed.
    let mut answer = json!({"schedule_templates": listed});
    if !choosing.is_empty() {
        let mut missing: Vec<Value> = choosing
            .into_iter()
            .map(|(name, chosen_in)| json!({"name": name, "chosen_in": chosen_in}))
            .collect();
        missing.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
        answer["missing"] = json!(missing);
    }
    Ok(answer)
}

/// The flag templates whose rollout names each schedule template, by name. Only the plugin
/// knows its own attachment, under whatever name it is installed, so it answers this and
/// no one else reads the attachment (IOF-404).
fn choosing(request: &Request) -> Result<HashMap<String, Vec<String>>, String> {
    let (status, body) = reader::call(&request.project, "GET", "/v1/flag-templates", None)?;
    if status != 200 {
        return Err(format!("/v1/flag-templates answered {status}"));
    }
    let mut choosing: HashMap<String, Vec<String>> = HashMap::new();
    for template in body["templates"].as_array().into_iter().flatten() {
        let rollout = template["attachments"].as_array().and_then(|attachments| {
            attachments.iter().find(|attachment| {
                attachment["plugin"] == request.plugin && attachment["name"] == ROLLOUT
            })
        });
        let named =
            rollout.and_then(|attachment| attachment["value"]["schedule_template"].as_str());
        if let (Some(named), Some(name)) = (named, template["name"].as_str()) {
            choosing
                .entry(named.to_owned())
                .or_default()
                .push(name.to_owned());
        }
    }
    for names in choosing.values_mut() {
        names.sort();
    }
    Ok(choosing)
}

/// A name that reads the same in a URL, a shell and a form.
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// How a flag in the lifecycle state `state` is closed, or `None` for an active one.
fn closed(state: &Value) -> Option<&str> {
    state.as_str().filter(|state| *state != "active")
}

/// What an event of a flag does to the flag's schedules (IOF-214, IOF-235, IOF-272). The schedule
/// is not told of its own changes, so anything it hears of is someone else's.
fn heard(event: &Event) -> Result<(), String> {
    let Some(flag) = event.data["flag"].as_str() else {
        return Ok(());
    };
    let by = event.data["by"].as_str().unwrap_or("someone");
    let mut events = Vec::new();
    let mut schedules = all()?;
    for schedule in &mut schedules {
        if schedule.project != event.project || schedule.flag != flag || !schedule.state.live() {
            continue;
        }
        // The event is acted on whether or not the change can be settled now.
        if let Err(trouble) = settle(schedule, now()?, &mut Reader::default()) {
            host::log(&format!("cannot settle a change: {trouble}"));
        }
        match event.event_type.as_str() {
            "flag.disabled" => {
                let reason = format!("the flag was disabled by {by}");
                stop(schedule, reason, by, &mut events);
            }
            "flag.state_set" => {
                // Reopening a flag creates no schedule again.
                let Some(state) = closed(&event.data["state"]) else {
                    continue;
                };
                let reason = format!("the flag was closed as {state} by {by}");
                stop(schedule, reason, by, &mut events);
            }
            "flag.deleted" => {
                let reason = format!("the flag was deleted by {by}");
                stop(schedule, reason, by, &mut events);
            }
            "flag.frozen" if schedule.state == State::Running => {
                let reason = format!("the flag was frozen by {by}");
                pause(schedule, reason, &mut events);
                if let Some(event) = events.last_mut() {
                    event.data["by"] = json!(by);
                }
            }
            "flag.setting_set" | "flag.limits_set" | "flag.enabled"
                if schedule.state == State::Running =>
            {
                let reason = format!("{by} changed the flag ({})", event.event_type);
                pause(schedule, reason, &mut events);
                if let Some(event) = events.last_mut() {
                    event.data["by"] = json!(by);
                }
            }
            _ => continue,
        }
        save(schedule)?;
    }
    rearm(&schedules, now()?)?;
    tell(events);
    Ok(())
}

struct Schedules;

impl Plugin for Schedules {
    fn describe() -> Description {
        let steps = Schema::array(
            Schema::object()
                .required("percent", Schema::integer().title("Percent"))
                .required("wait_seconds", Schema::integer().title("Wait (seconds)")),
        )
        .title("Steps")
        .description("Each a percentage of devices and how long to wait at it");
        let confirmed = Schema::integer()
            .title("Confirmed percent")
            .description("The share of a step's devices that must confirm before the next");
        let revert_limit = Schema::integer()
            .title("Revert limit")
            .description("How many devices may revert before the schedule pauses");
        let schedule = Schema::object()
            .property("flag", Schema::flag().title("Flag"))
            .property("group", Schema::group().title("Group"))
            .property(
                "state",
                Schema::one_of(["running", "paused", "stopped", "done"]).title("State"),
            )
            .property("step", Schema::integer().title("Step"))
            .property("steps", steps.clone())
            .property("percent", Schema::integer().title("Percent"))
            .property("confirmed_percent", confirmed.clone())
            .property("revert_limit", revert_limit.clone())
            .property(
                "since",
                Schema::integer()
                    .title("Since")
                    .description("When the step was applied, in Unix milliseconds"),
            )
            .property("reason", Schema::text().title("Reason"))
            .property("waiting", Schema::text().title("Waiting for"))
            .property("created_by", Schema::text().title("Created by"))
            .property(
                "schedule_template",
                Schema::text().title("Schedule template"),
            );
        let schedule_template = |name: Schema| {
            Schema::object()
                .required("name", name)
                .required("steps", steps.clone())
                .required("confirmed_percent", confirmed.clone())
                .property("revert_limit", revert_limit.clone())
        };
        let made = schedule_template(Schema::text().title("Name").into());
        // A name of a schedule template that is there takes its choices from
        // `schedule-template-list`; the plugin still refuses one it does not hold.
        let known = |title: &str| {
            Schema::text().title(title).choices_from(Listed {
                action: "schedule-template-list",
                list: "schedule_templates",
                value: "name",
                label: "name",
            })
        };
        let of_flag = || {
            Schema::object()
                .required("flag", Schema::flag().title("Flag"))
                .property(
                    "group",
                    Schema::group()
                        .title("Group")
                        .description("The group the schedule is for. Left out, all devices"),
                )
        };
        Description {
            summary: "Moves a percentage rollout through steps, each a percentage and a wait, \
                      and pauses it when devices revert"
                .to_owned(),
            settings: Vec::new(),
            actions: vec![
                Action::new(
                    "create",
                    "Starts a schedule for a flag's percentage rollout. Give its steps, \
                     confirmed_percent and an optional revert_limit, or a schedule template to \
                     copy them from; with neither, it uses the schedule template the flag's \
                     rollout names",
                    Access::SettingAFlag,
                    of_flag()
                        .property("steps", steps.clone())
                        .property("confirmed_percent", confirmed.clone())
                        .property("revert_limit", revert_limit.clone())
                        .property(
                            "schedule_template",
                            known("Schedule template")
                                .description("A schedule template to copy, in place of steps"),
                        ),
                )
                .on_a_flag()
                .answers(schedule.clone()),
                Action::new(
                    "edit",
                    "Edits a running or paused schedule: the steps not yet taken, the current \
                     step's wait, confirmed_percent and revert_limit, or a schedule template's steps \
                     above the current step's percent with its share and revert limit. The steps \
                     taken and the current step's percent stay, so it sets nothing, and the time \
                     the step has waited counts toward its wait",
                    Access::SettingAFlag,
                    of_flag()
                        .required(
                            "step",
                            Schema::integer().title("At step").description(
                                "The step the schedule was at when the edit was made, as list \
                                 shows it. The edit is refused once it has moved on",
                            ),
                        )
                        .property(
                            "steps",
                            steps.clone().description(
                                "Every step, those taken and the current one as they are",
                            ),
                        )
                        .property("confirmed_percent", confirmed.clone())
                        .property("revert_limit", revert_limit.clone())
                        .property(
                            "schedule_template",
                            known("Schedule template").description(
                                "A schedule template whose steps above the current one replace \
                                 the later steps, in place of steps",
                            ),
                        ),
                )
                .on_a_flag()
                .answers(schedule.clone()),
                Action::new(
                    "pause",
                    "Pauses a flag's schedule, which holds the flag's share at its current step",
                    Access::SettingAFlag,
                    of_flag(),
                )
                .on_a_flag()
                .answers(schedule.clone()),
                Action::new(
                    "resume",
                    "Resumes a flag's paused schedule from the flag's settings as they are now, \
                     waiting the step's time again",
                    Access::SettingAFlag,
                    of_flag(),
                )
                .on_a_flag()
                .answers(schedule.clone()),
                Action::new(
                    "stop",
                    "Stops a flag's schedule for good: it can't be resumed, and a new one can be \
                     created",
                    Access::SettingAFlag,
                    of_flag(),
                )
                .on_a_flag()
                .answers(schedule.clone()),
                Action::new(
                    "list",
                    "Lists the project's schedules, with each one's current step and what it is \
                     waiting for",
                    Access::Reading,
                    Schema::object(),
                )
                .answers(
                    Schema::object()
                        .required("schedules", Schema::array(schedule).title("Schedules")),
                )
                .changes_nothing(),
                Action::new(
                    "schedule-template-create",
                    "Creates a schedule template that schedules can copy their steps from. It \
                     names no flag, so it needs permission to set any flag for all devices",
                    Access::SettingAFlag,
                    made.clone(),
                )
                .answers(made.clone()),
                Action::new(
                    "schedule-template-edit",
                    "Edits a schedule template. Schedules already created from it don't change",
                    Access::SettingAFlag,
                    schedule_template(known("Name").into()),
                )
                .answers(made.clone()),
                Action::new(
                    "schedule-template-delete",
                    "Deletes a schedule template. Schedules already created from it go on as they \
                     were",
                    Access::SettingAFlag,
                    Schema::object().required("name", known("Name")),
                )
                .answers(Schema::object().required("name", Schema::text().title("Name"))),
                Action::new(
                    "schedule-template-list",
                    "Lists the project's schedule templates, with the flag templates whose \
                     rollout names each, and under missing any name a rollout gives that is no \
                     longer there",
                    Access::Reading,
                    Schema::object(),
                )
                .answers(
                    Schema::object()
                        .required(
                            "schedule_templates",
                            Schema::array(
                                made.clone().required(
                                    "chosen_in",
                                    Schema::array(Schema::text())
                                        .title("Chosen in")
                                        .description("The flag templates whose rollout names it"),
                                ),
                            )
                            .title("Schedule templates"),
                        )
                        .property(
                            "missing",
                            Schema::array(
                                Schema::object()
                                    .required("name", Schema::text().title("Name"))
                                    .required(
                                        "chosen_in",
                                        Schema::array(Schema::text()).title("Chosen in"),
                                    ),
                            )
                            .title("Missing")
                            .description(
                                "The schedule templates a rollout names that are gone, each with \
                                 the flag templates whose rollout names it",
                            ),
                        ),
                )
                .changes_nothing(),
                Action::new(
                    "schedule-template-for",
                    "Shows the schedule template a new schedule for the flag would copy when \
                     given no steps and no template: the one the flag's rollout names. If there \
                     is none, it says why",
                    Access::Reading,
                    Schema::object().required("flag", Schema::flag().title("Flag")),
                )
                .on_a_flag()
                .answers(
                    Schema::object()
                        .property("schedule_template", made)
                        .property("reason", Schema::text().title("Why none")),
                )
                .changes_nothing(),
            ],
            guide: None,
            attachments: vec![Attachment::new(
                ROLLOUT,
                "Rollout",
                Schema::object().required(
                    "schedule_template",
                    known("Schedule template").description(
                        "The schedule template a create with neither steps nor a schedule \
                         template copies",
                    ),
                ),
            )],
        }
    }

    fn check_attachment(check: Check) -> Result<(), String> {
        rollout_checked(&check)
    }

    /// Arms the timer again: turning the plugin off, or changing its grant, drops it.
    fn start() -> Result<(), String> {
        let now = now()?;
        rearm(&all()?, now)?;
        look_at_all(now)
    }

    fn on_event(event: Event) -> Result<(), String> {
        heard(&event)
    }

    fn on_timer(_name: String) -> Result<(), String> {
        look_at_all(now()?)
    }

    fn act(request: Request) -> Result<String, String> {
        let answer = match request.action.as_str() {
            "create" => create(&request)?,
            "edit" => edit(&request)?,
            "pause" => pause_by(&request)?,
            "resume" => resume(&request)?,
            "stop" => stop_by(&request)?,
            "list" => list(&request)?,
            "schedule-template-create" => schedule_template_written(&request, true)?,
            "schedule-template-edit" => schedule_template_written(&request, false)?,
            "schedule-template-delete" => schedule_template_deleted(&request)?,
            "schedule-template-list" => schedule_templates(&request)?,
            "schedule-template-for" => schedule_template_for(&request)?,
            other => return Err(format!("there is no action \"{other}\"")),
        };
        Ok(answer.to_string())
    }

    fn status() -> Vec<StatusLine> {
        let Ok(schedules) = all() else {
            return vec![line("schedules", "unreadable")];
        };
        if schedules.is_empty() {
            return vec![line("schedules", "none")];
        }
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for schedule in &schedules {
            let name = match schedule.state {
                State::Running => "running",
                State::Paused => "paused",
                State::Stopped => "stopped",
                State::Done => "done",
            };
            *counts.entry(name).or_default() += 1;
        }
        let mut status = vec![line(
            "schedules",
            format!(
                "{} running, {} paused, {} stopped, {} done",
                counts.get("running").unwrap_or(&0),
                counts.get("paused").unwrap_or(&0),
                counts.get("stopped").unwrap_or(&0),
                counts.get("done").unwrap_or(&0),
            ),
        )];
        for schedule in &schedules {
            let what = format!("{}: {}", schedule.project, schedule.target());
            let value = match schedule.state {
                State::Running => format!(
                    "running, {}, {}",
                    schedule.step_text(),
                    if schedule.note.is_empty() {
                        "looking"
                    } else {
                        &schedule.note
                    }
                ),
                State::Paused => format!("paused at {}: {}", schedule.step_text(), schedule.reason),
                State::Stopped => {
                    format!("stopped at {}: {}", schedule.step_text(), schedule.reason)
                }
                State::Done => format!("done: {}", schedule.reason),
            };
            status.push(line(&what, value));
        }
        status
    }
}

iof_plugin::export!(
    Schedules,
    name = "rollout-schedules",
    memory_bytes = 33554432,
    call_timeout_ms = 5000
);
