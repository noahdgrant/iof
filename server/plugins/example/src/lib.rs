//! The example plugin of the plugin guide (`docs/plugins.md`). It counts the events it
//! receives in its storage, and with the setting `group` it asks each device of that group
//! for a full report whenever a flag is disabled. As a decision hook it denies every change
//! while the setting `freeze` is `true`.

use iof_plugin::{
    Decision, Description, Event, Plugin, Setting, SettingKind, StatusLine, host, line, setting,
};

struct Example;

fn stored(key: &str) -> Option<String> {
    let value = host::storage_get(None, key).ok().flatten()?;
    String::from_utf8(value).ok()
}

fn count() -> u64 {
    stored("events")
        .and_then(|text| text.parse().ok())
        .unwrap_or(0)
}

/// `text` as one segment of a path, so no device's ID reaches another route.
fn segment(text: &str) -> String {
    text.bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || b"-_~".contains(&byte) {
                (byte as char).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

/// Asks every device of `group` in `project` for a full report, and returns how many it
/// asked. A refusal is logged: the plugin goes on.
fn ask_for_reports(project: &str, group: &str) -> Result<usize, String> {
    let listed = match host::call(project, "GET", "/v1/groups", None) {
        Ok(answer) => answer,
        Err(error) => {
            host::log(&format!("cannot list the groups: {error:?}"));
            return Ok(0);
        }
    };
    let groups: serde_json::Value =
        serde_json::from_str(&listed.body).map_err(|error| error.to_string())?;
    let devices = groups["groups"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|listed| listed["name"] == group)
        .flat_map(|listed| listed["devices"].as_array().into_iter().flatten())
        .filter_map(|device| device.as_str());
    let mut asked = 0;
    for device in devices {
        let path = format!("/v1/devices/{}/report-requests", segment(device));
        match host::call(project, "POST", &path, None) {
            Ok(answer) if answer.status == 202 => asked += 1,
            Ok(answer) => host::log(&format!("{path}: {}", answer.body)),
            Err(error) => host::log(&format!("{path}: {error:?}")),
        }
    }
    Ok(asked)
}

impl Plugin for Example {
    fn describe() -> Description {
        Description {
            summary:
                "Counts events, asks a group for reports when a flag is disabled, and can freeze \
                      changes"
                    .to_owned(),
            settings: vec![
                Setting {
                    name: "group".to_owned(),
                    description: "The group asked for a report when a flag was disabled".to_owned(),
                    kind: SettingKind::Text,
                },
                Setting {
                    name: "freeze".to_owned(),
                    description: "Deny every change it is asked about".to_owned(),
                    kind: SettingKind::Boolean,
                },
            ],
            actions: Vec::new(),
            guide: None,
            attachments: Vec::new(),
        }
    }

    fn on_event(event: Event) -> Result<(), String> {
        // Without storage the count stays at nothing, and the rest still works.
        let _ = host::storage_set(None, "events", (count() + 1).to_string().as_bytes());
        let _ = host::storage_set(None, "last", event.event_type.as_bytes());
        if event.event_type == "flag.disabled"
            && let Some(group) = setting("group")
        {
            let asked = ask_for_reports(&event.project, &group)?;
            host::log(&format!("asked {asked} devices of {group} for a report"));
        }
        Ok(())
    }

    fn decide(_question: Event) -> Result<Decision, String> {
        Ok(if setting("freeze").as_deref() == Some("true") {
            Decision::Deny("changes are frozen".to_owned())
        } else {
            Decision::Allow
        })
    }

    fn status() -> Vec<StatusLine> {
        let mut status = vec![line("events", count())];
        if let Some(last) = stored("last") {
            status.push(line("last event", last));
        }
        status
    }
}

iof_plugin::export!(
    Example,
    name = "example",
    memory_bytes = 67108864,
    call_timeout_ms = 500
);
