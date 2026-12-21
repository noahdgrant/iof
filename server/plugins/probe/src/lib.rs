//! The plugin the server's tests drive. Its setting `on_start`, `on_event`, `on_timer`,
//! `on_decide`, `on_act` or `on_supply` holds the commands run at that call, one a line, with
//! words split by spaces and the last taking the rest of the line. The results are the status
//! line `ran`, and are stored under that name to be shown again; an action's are in its answer.
//! It also fails on demand: `panic`, `loop`, `get-forever`, `memory`, `error` and `sleep`. Its actions take a
//! field of each kind and have each placement, and `places` lists the choices of `tune`'s
//! `place` (IOF-393). It attaches a `note` to flags and templates, whose check refuses the
//! text `refuse`, tries to write for `write` and panics for `panic` (IOF-403).

use std::cell::RefCell;

use iof_plugin::{
    Access, Action, Attachment, Check, Chosen, Decision, Description, Event, Listed, Object,
    Plugin, Question, Request, Schema, Setting, SettingKind, StatusLine, Supplied, host, line,
    setting,
};
use serde_json::json;

struct Probe;

/// Its guide, which the tests find by the word `quasarbloom`. It has a picture and a link on
/// another host, which a page that shows it must not load, and control characters, an
/// escape that would set a terminal's clipboard among them, which IoF takes out but for
/// the tab.
const GUIDE: &str = "# The probe plugin\n\n\
    The probe runs the commands its settings hold, and its marker is quasarbloom. \
    [How plugins work](plugins.md#write-your-own).\n\n\
    ![The probe](https://example.com/probe.png) [Its home](https://example.com/probe)\n\n\
    Before\x1b]52;c;cHJvYmU=\x07\tafter\r\n";

/// What each action answers: the request echoed, with what the commands of `on_act` said.
fn answer() -> Object {
    Schema::object()
        .required("action", Schema::text().title("Action"))
        .required("project", Schema::text().title("Project"))
        .required("by", Schema::text().title("By"))
        .required("by_kind", Schema::text().title("By kind"))
        .required("body", Schema::object().title("Body"))
        .property("ran", Schema::array(Schema::text()).title("Ran"))
}

/// A place, whose choices `places` lists.
fn place() -> Chosen {
    Schema::text().title("Place").choices_from(Listed {
        action: "places",
        list: "places",
        value: "id",
        label: "name",
    })
}

thread_local! {
    /// What this call's commands answered, which needs no storage to be shown.
    static RAN: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn shown(result: Result<String, host::Error>) -> String {
    match result {
        Ok(value) if value.is_empty() => "ok".to_owned(),
        Ok(value) => format!("ok {value}"),
        Err(host::Error::NotGranted(why)) => format!("not granted: {why}"),
        Err(host::Error::Failed(why)) => format!("failed: {why}"),
    }
}

fn got(result: Result<Option<Vec<u8>>, host::Error>) -> String {
    shown(result.map(|value| {
        value.map_or("none".to_owned(), |value| {
            String::from_utf8_lossy(&value).into_owned()
        })
    }))
}

fn run(command: &str) -> Result<String, String> {
    let mut words = command.splitn(2, ' ');
    let verb = words.next().unwrap_or_default();
    let rest = words.next().unwrap_or_default();
    let split = |count: usize| -> Vec<&str> { rest.splitn(count, ' ').collect() };
    Ok(match verb {
        // call <project> <method> <path> [<body>]
        "call" => {
            let words = split(4);
            let body = words.get(3).copied();
            match host::call(words[0], words[1], words[2], body) {
                Ok(answer) => format!("{} {}", answer.status, answer.body),
                Err(error) => shown(Err(error)),
            }
        }
        // emit <project> <event> <data>
        "emit" => {
            let words = split(3);
            shown(host::emit(words[0], words[1], words[2]).map(|()| String::new()))
        }
        "projects" => host::projects().join(","),
        // The install's keys.
        "set" => {
            let words = split(2);
            shown(host::storage_set(None, words[0], words[1].as_bytes()).map(|()| String::new()))
        }
        "get" => got(host::storage_get(None, rest)),
        "delete" => shown(host::storage_delete(None, rest).map(|()| String::new())),
        "keys" => shown(host::storage_keys(None).map(|keys| keys.join(","))),
        // A project's keys: pset <project> <key> <value>, pget <project> <key>, and so on.
        "pset" => {
            let words = split(3);
            let value = words[2].as_bytes();
            shown(host::storage_set(Some(words[0]), words[1], value).map(|()| String::new()))
        }
        "pget" => {
            let words = split(2);
            got(host::storage_get(Some(words[0]), words[1]))
        }
        "pdelete" => {
            let words = split(2);
            shown(host::storage_delete(Some(words[0]), words[1]).map(|()| String::new()))
        }
        "pkeys" => shown(host::storage_keys(Some(rest)).map(|keys| keys.join(","))),
        "now" => shown(host::now().map(|now| now.to_string())),
        "wall" => format!(
            "{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_secs())
        ),
        // timer <name> <after-ms>
        "timer" => {
            let words = split(2);
            let after = words[1].parse().map_err(|_| "not a number")?;
            shown(host::set_timer(words[0], after).map(|()| String::new()))
        }
        "cancel" => shown(host::cancel_timer(rest).map(|()| String::new())),
        // fetch <method> <url> [<body>], or within <ms> fetch ...
        "fetch" | "within" => {
            let (timeout_ms, rest) = match verb {
                "within" => {
                    let (ms, rest) = rest.split_once(" fetch ").ok_or("within <ms> fetch")?;
                    (Some(ms.parse().map_err(|_| "not a number")?), rest)
                }
                _ => (None, rest),
            };
            let words: Vec<&str> = rest.splitn(3, ' ').collect();
            let request = host::HttpRequest {
                method: words[0].to_owned(),
                url: words[1].to_owned(),
                headers: vec![
                    ("x-probe".to_owned(), "1".to_owned()),
                    ("host".to_owned(), "elsewhere.example".to_owned()),
                ],
                body: words.get(2).map(|body| body.as_bytes().to_vec()),
                timeout_ms,
            };
            shown(host::fetch(&request).map(|answer| {
                format!(
                    "{} {}",
                    answer.status,
                    String::from_utf8_lossy(&answer.body)
                )
            }))
        }
        // What of the machine a component can reach without the host's functions.
        "file" => format!("{:?}", std::fs::read_to_string(rest).map_err(|e| e.kind())),
        "env" => format!("{}", std::env::vars().count()),
        "connect" => format!(
            "{:?}",
            std::net::TcpStream::connect(rest)
                .map(|_| ())
                .map_err(|error| error.kind())
        ),
        "log" => {
            host::log(rest);
            "logged".to_owned()
        }
        "panic" => panic!("{rest}"),
        "error" => return Err(rest.to_owned()),
        "loop" => loop {
            std::hint::black_box(0);
        },
        // Reads its storage without end, so that its time is spent waiting on the server.
        "get-forever" => loop {
            std::hint::black_box(host::storage_get(None, rest).ok());
        },
        "sleep" => {
            std::thread::sleep(std::time::Duration::from_secs(3600));
            "woke".to_owned()
        }
        "memory" => {
            let mut held = Vec::new();
            loop {
                held.push(vec![1u8; 1 << 20]);
                std::hint::black_box(&held);
            }
        }
        other => format!("unknown command {other}"),
    })
}

/// The `<name>=<value>` pairs of `text`, split by spaces, in order, repeats kept.
fn pairs(text: &str) -> Vec<(String, String)> {
    text.split(' ')
        .filter_map(|pair| pair.split_once('='))
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

/// Runs the commands of the setting `name` and returns each result.
fn commands(name: &str) -> Result<Vec<String>, String> {
    setting(name).unwrap_or_default().lines().map(run).collect()
}

fn record(name: &str) -> Result<(), String> {
    let ran = commands(name)?;
    if !ran.is_empty() {
        let lines = ran.join("\n");
        // Without storage they are shown only until the next call.
        let _ = host::storage_set(None, "ran", lines.as_bytes());
        RAN.set(Some(lines));
    }
    Ok(())
}

impl Plugin for Probe {
    fn describe() -> Description {
        let text = |name: &str, kind| Setting {
            name: name.to_owned(),
            description: format!("Commands for {name}"),
            kind,
        };
        Description {
            summary: "Does what its settings say".to_owned(),
            settings: vec![
                text("on_start", SettingKind::Text),
                text("on_event", SettingKind::Text),
                text("on_timer", SettingKind::Text),
                text("on_decide", SettingKind::Text),
                text("on_act", SettingKind::Text),
                text("on_supply", SettingKind::Text),
                text("count", SettingKind::Number),
                text("flag", SettingKind::Boolean),
            ],
            actions: vec![
                Action::new(
                    "look",
                    "Says who asked and what, for an operator who reads",
                    Access::Reading,
                    Schema::object(),
                )
                .answers(answer())
                .changes_nothing(),
                Action::new(
                    "change",
                    "Says who asked and what, for one who may set the flag",
                    Access::SettingAFlag,
                    Schema::object()
                        .property("flag", Schema::flag().title("Flag"))
                        .property("group", Schema::group().title("Group")),
                )
                .answers(answer()),
                Action::new(
                    "tune",
                    "Takes a field of each kind, on a flag's page",
                    Access::SettingAFlag,
                    Schema::object()
                        .required("flag", Schema::flag().title("Flag"))
                        .required("count", Schema::integer().title("Count").default(3))
                        .property("group", Schema::group().title("Group"))
                        .property(
                            "note",
                            Schema::text()
                                .title("Note")
                                .description("Any words")
                                .default("hello"),
                        )
                        .property("share", Schema::number().title("Share"))
                        .property("loud", Schema::boolean().title("Loud").default(false))
                        .property(
                            "speed",
                            Schema::one_of(["slow", "fast"])
                                .title("Speed")
                                .default("slow"),
                        )
                        .property("place", place())
                        .property("other", Schema::flag().title("Other flag"))
                        .property("tags", Schema::array(Schema::text()).title("Tags"))
                        .property(
                            "steps",
                            Schema::array(
                                Schema::object()
                                    .required("percent", Schema::integer().title("Percent"))
                                    .property("wait_seconds", Schema::integer().title("Wait")),
                            )
                            .title("Steps"),
                        ),
                )
                .on_a_flag()
                .answers(answer()),
                Action::new(
                    "places",
                    "Lists the places tune takes",
                    Access::Reading,
                    Schema::object(),
                )
                .answers(
                    Schema::object().required(
                        "places",
                        Schema::array(
                            Schema::object()
                                .property("id", Schema::text().title("ID"))
                                .property("name", Schema::text().title("Name")),
                        )
                        .title("Places"),
                    ),
                )
                .changes_nothing(),
                Action::new(
                    "regroup",
                    "Says who asked and what, for one who manages groups",
                    Access::ManagingGroups,
                    Schema::object(),
                )
                .answers(answer()),
            ],
            guide: Some(GUIDE.to_owned()),
            attachments: vec![Attachment::new(
                "note",
                "Probe note",
                Schema::object()
                    .required("text", Schema::text().title("Text"))
                    .property("place", place()),
            )],
        }
    }

    /// Runs the commands of the setting `on_act`, and echoes the request with what they
    /// said as `ran`, unless the body has `refuse`, which it refuses with, `crash`, or
    /// `not_json`, which it answers with text that is not JSON.
    fn act(request: Request) -> Result<String, String> {
        if let Some(why) = request.body.get("refuse").and_then(|why| why.as_str()) {
            return Err(why.to_owned());
        }
        if request.body.get("crash").is_some() {
            panic!("asked to crash");
        }
        if request.body.get("not_json").is_some() {
            return Ok("this is not JSON".to_owned());
        }
        if request.action == "places" {
            let places = [json!({"id": "everywhere", "name": "Everywhere"})];
            return Ok(json!({ "places": places }).to_string());
        }
        // What they said goes in the answer and not storage, which an action that changes
        // nothing may not write.
        let ran = commands("on_act")?;
        let mut answer = json!({
            "action": request.action,
            "project": request.project,
            "by": request.by,
            "by_kind": request.by_kind,
            "body": request.body,
        });
        if !ran.is_empty() {
            answer["ran"] = json!(ran);
        }
        Ok(answer.to_string())
    }

    fn start() -> Result<(), String> {
        record("on_start")
    }

    fn on_event(event: Event) -> Result<(), String> {
        let seen = format!("{} {} {}", event.event_type, event.project, event.data);
        let before = host::storage_get(None, "events")
            .ok()
            .flatten()
            .unwrap_or_default();
        let all = format!("{}{seen}\n", String::from_utf8_lossy(&before));
        let _ = host::storage_set(None, "events", all.as_bytes());
        record("on_event")
    }

    fn on_timer(name: String) -> Result<(), String> {
        let _ = host::storage_set(None, "timer", name.as_bytes());
        record("on_timer")
    }

    /// Allows, unless a command is `deny <reason>`. The results of the other commands are
    /// the reason of that denial, joined, so a test can read them.
    fn decide(_question: Event) -> Result<Decision, String> {
        let mut ran = Vec::new();
        for command in setting("on_decide").unwrap_or_default().lines() {
            if let Some(reason) = command.strip_prefix("deny ") {
                ran.push(reason.to_owned());
                return Ok(Decision::Deny(ran.join("; ")));
            }
            ran.push(run(command)?);
        }
        Ok(Decision::Allow)
    }

    /// Runs the commands of `on_supply`, keeping their results and the question in its
    /// install-wide keys `supplied` and `question` when it has storage. A command `values
    /// <name>=<value> ...` answers those values, `values from <command>` the pairs the body
    /// of that command's answer holds, such as a fetch's, or `unchanged` where the body is
    /// that word, `none` answers no values, and without any of them it answers `unchanged`.
    fn supply(question: Question) -> Result<Supplied, String> {
        let asked = serde_json::json!({
            "project": question.project,
            "device": question.device,
            "firmware_version": question.firmware_version,
            "hardware_revision": question.hardware_revision,
            "fields": question.fields,
            "supplied_at": question.supplied_at,
        });
        let _ = host::storage_set(None, "question", asked.to_string().as_bytes());
        let mut ran = Vec::new();
        let mut answer = Supplied::Unchanged;
        for command in setting("on_supply").unwrap_or_default().lines() {
            if let Some(asked) = command.strip_prefix("values from ") {
                // A fetch says `ok <status> <body>`.
                let said = run(asked)?;
                answer = match said.splitn(3, ' ').nth(2).unwrap_or_default() {
                    "unchanged" => Supplied::Unchanged,
                    body => Supplied::Values(pairs(body)),
                };
            } else if let Some(values) = command.strip_prefix("values ") {
                answer = Supplied::Values(pairs(values));
            } else if command == "none" {
                answer = Supplied::Values(Vec::new());
            } else {
                ran.push(run(command)?);
            }
        }
        let _ = host::storage_set(None, "supplied", ran.join("\n").as_bytes());
        Ok(answer)
    }

    fn check_attachment(check: Check) -> Result<(), String> {
        match check.value["text"].as_str() {
            Some("refuse") => Err(format!(
                "the probe refuses the note of {}",
                check.flag.or(check.template).unwrap_or_default()
            )),
            Some("write") => {
                host::storage_set(None, "checked", b"yes").map_err(|e| format!("{e:?}"))
            }
            Some("panic") => panic!("the probe panics at a note"),
            _ => Ok(()),
        }
    }

    fn status() -> Vec<StatusLine> {
        let stored = |key: &str| {
            let value = host::storage_get(None, key).ok().flatten()?;
            Some(String::from_utf8_lossy(&value).into_owned())
        };
        let ran = RAN.take().or_else(|| stored("ran"));
        [
            ("ran", ran),
            ("events", stored("events")),
            ("timer", stored("timer")),
        ]
        .into_iter()
        .filter_map(|(label, value)| Some(line(label, value?)))
        .collect()
    }
}

iof_plugin::export!(
    Probe,
    name = "probe",
    memory_bytes = 33554432,
    call_timeout_ms = 5000
);
